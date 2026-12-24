use crate::config::{clear_thumb_cache, dir_size_bytes, thumb_dir_for};
use crate::db::queries;
use crate::media::{export::export_day_digest_markdown, open_external, open_url, reveal_in_file_manager};
use crate::models::*;
use crate::ui::AppState;
use crate::ui::theme::make_avatar_monogram;
use chrono::{Datelike, NaiveDate};
use gtk4::glib;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

#[derive(Clone, Default)]
pub struct LightboxItem {
    pub abs_path: String,
    pub media_kind: String, // "image", "video", "gif", "audio", "pdf"
    pub title: String,
    pub subtitle: String,
    pub caption: String,
    pub meta_lines: Vec<(String, String)>,
    pub day_int: i32,
    pub entity_type: String,
    pub entity_id: i64,
    pub is_bookmarked: bool,
    pub external_url: String,
}

pub fn format_duration(sec: f64) -> String {
    let s = sec.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Fullscreen-style Lightbox Inspector with inline GStreamer video/audio playback,
/// EXIF/metadata sidebar, bookmark toggle, Jump to Day in Time Machine, Reveal & Open in mpv.
pub fn show_lightbox(
    parent: &gtk4::Window,
    state: Rc<RefCell<AppState>>,
    item: LightboxItem,
    on_jump_day: Rc<dyn Fn(i32)>,
) {
    let win = gtk4::Window::builder()
        .title(if item.title.is_empty() { "Media Inspector" } else { &item.title })
        .transient_for(parent)
        .modal(true)
        .default_width(1060)
        .default_height(720)
        .build();
    win.add_css_class("lightbox-bg");
    if state.borrow().config.dark_theme {
        win.add_css_class("ig-dark");
    } else {
        win.add_css_class("ig-light");
    }

    let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    win.set_child(Some(&root));

    // Left stage (photo / video / audio)
    let stage = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    stage.set_hexpand(true);
    stage.set_vexpand(true);
    stage.set_margin_start(14);
    stage.set_margin_end(14);
    stage.set_margin_top(14);
    stage.set_margin_bottom(14);
    stage.set_valign(gtk4::Align::Fill);
    root.append(&stage);

    let picture = gtk4::Picture::new();
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_content_fit(gtk4::ContentFit::Contain);

    let is_video = item.media_kind == "video";
    let is_audio = item.media_kind == "audio";
    let player_rc = state.borrow().player.clone();

    if is_audio {
        let abox = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        abox.set_halign(gtk4::Align::Center);
        abox.set_valign(gtk4::Align::Center);
        abox.set_vexpand(true);
        let ico = gtk4::Label::new(Some("🎙"));
        ico.add_css_class("title-1");
        let lbl = gtk4::Label::new(Some("Voice Message / Audio"));
        lbl.add_css_class("title-3");
        let fn_lbl = gtk4::Label::new(Some(
            Path::new(&item.abs_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(""),
        ));
        fn_lbl.add_css_class("ig-muted");
        abox.append(&ico);
        abox.append(&lbl);
        abox.append(&fn_lbl);
        stage.append(&abox);
    } else if !item.abs_path.is_empty() && Path::new(&item.abs_path).is_file() {
        if !is_video {
            let file = gtk4::gio::File::for_path(&item.abs_path);
            if let Ok(tex) = gtk4::gdk::Texture::from_file(&file) {
                picture.set_paintable(Some(&tex));
            } else if let Some(thumbs) = state.borrow().thumbs.clone() {
                let pic_c = picture.clone();
                thumbs.request(&item.abs_path, false, 1200, move |t| {
                    if let Some(tx) = t {
                        pic_c.set_paintable(Some(&tx));
                    }
                });
            }
        }
        stage.append(&picture);
    } else {
        let empty = gtk4::Label::new(Some("Media file not found on disk"));
        empty.add_css_class("ig-muted");
        empty.set_vexpand(true);
        stage.append(&empty);
    }

    // Inline playback controls for video & audio
    if (is_video || is_audio) && Path::new(&item.abs_path).is_file() {
        let ctrl = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        ctrl.add_css_class("ig-card");
        let play_btn = gtk4::Button::with_label("⏸ Pause");
        play_btn.add_css_class("ig-secondary-btn");
        let mute_btn = gtk4::Button::with_label(if player_rc.borrow().is_muted() { "🔇 Muted" } else { "🔊 Sound" });
        mute_btn.add_css_class("ig-secondary-btn");
        let speed_btn = gtk4::Button::with_label("1.0x");
        speed_btn.add_css_class("ig-secondary-btn");
        let scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.0, 100.0, 0.2);
        scale.set_hexpand(true);
        scale.set_draw_value(false);
        let time_lbl = gtk4::Label::new(Some("0:00 / 0:00"));
        time_lbl.add_css_class("ig-muted");
        time_lbl.set_width_chars(12);

        ctrl.append(&play_btn);
        ctrl.append(&scale);
        ctrl.append(&time_lbl);
        ctrl.append(&mute_btn);
        ctrl.append(&speed_btn);
        stage.append(&ctrl);

        let seeking_guard = Rc::new(Cell::new(false));
        let duration_cell = Rc::new(Cell::new(0.0f64));
        let rate_idx = Rc::new(Cell::new(0usize));

        let sg_cb = seeking_guard.clone();
        let dc_cb = duration_cell.clone();
        let sc_cb = scale.clone();
        let tl_cb = time_lbl.clone();
        let pb_cb = play_btn.clone();
        let cb: Rc<dyn Fn(f64, f64, bool)> = Rc::new(move |pos, dur, ended| {
            if dur > 0.0 {
                dc_cb.set(dur);
                if !sg_cb.get() {
                    sg_cb.set(true);
                    sc_cb.set_range(0.0, dur.max(0.5));
                    sc_cb.set_value(pos.clamp(0.0, dur));
                    sg_cb.set(false);
                }
            }
            tl_cb.set_text(&format!("{} / {}", format_duration(pos), format_duration(dur)));
            if ended {
                pb_cb.set_label("▶ Replay");
            }
        });

        let pic_arg = if is_video { Some(picture.clone()) } else { None };
        crate::media::player::MediaPlayer::play_media(
            &player_rc,
            &item.abs_path,
            pic_arg,
            is_audio,
            true,
            Some(cb),
        );

        let pr_play = player_rc.clone();
        let pb_c = play_btn.clone();
        play_btn.connect_clicked(move |_| {
            let now_playing = pr_play.borrow_mut().toggle_pause();
            pb_c.set_label(if now_playing { "⏸ Pause" } else { "▶ Play" });
        });

        let pr_mute = player_rc.clone();
        let mb_c = mute_btn.clone();
        mute_btn.connect_clicked(move |_| {
            let mut p = pr_mute.borrow_mut();
            let next = !p.is_muted();
            p.set_muted(next);
            mb_c.set_label(if next { "🔇 Muted" } else { "🔊 Sound" });
        });

        let pr_spd = player_rc.clone();
        let sb_c = speed_btn.clone();
        speed_btn.connect_clicked(move |_| {
            const RATES: [f64; 4] = [1.0, 1.25, 1.5, 2.0];
            let next = (rate_idx.get() + 1) % RATES.len();
            rate_idx.set(next);
            let r = RATES[next];
            pr_spd.borrow_mut().set_rate(r);
            sb_c.set_label(&format!("{r}x"));
        });

        let pr_seek = player_rc.clone();
        let sg_s = seeking_guard.clone();
        scale.connect_value_changed(move |sc| {
            if !sg_s.get() {
                pr_seek.borrow().seek_seconds(sc.value());
            }
        });
    }

    // Right Inspector Sidebar
    let side = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    side.set_width_request(310);
    side.set_margin_start(10);
    side.set_margin_end(16);
    side.set_margin_top(16);
    side.set_margin_bottom(16);
    side.add_css_class("ig-card");
    root.append(&side);

    let top_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title_lbl = gtk4::Label::new(Some(if item.title.is_empty() { "Media" } else { &item.title }));
    title_lbl.add_css_class("ig-view-title");
    title_lbl.set_xalign(0.0);
    title_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    title_lbl.set_hexpand(true);
    let close_btn = gtk4::Button::with_label("✕");
    close_btn.add_css_class("ig-secondary-btn");
    top_row.append(&title_lbl);
    top_row.append(&close_btn);
    side.append(&top_row);

    if !item.subtitle.is_empty() {
        let sub = gtk4::Label::new(Some(&item.subtitle));
        sub.add_css_class("ig-subtitle");
        sub.set_xalign(0.0);
        sub.set_wrap(true);
        side.append(&sub);
    }

    if !item.caption.is_empty() {
        let cap_scroll = gtk4::ScrolledWindow::builder()
            .max_content_height(160)
            .propagate_natural_height(true)
            .build();
        let cap = gtk4::Label::new(Some(&item.caption));
        cap.set_xalign(0.0);
        cap.set_wrap(true);
        cap.set_selectable(true);
        cap_scroll.set_child(Some(&cap));
        side.append(&cap_scroll);
    }

    let meta_scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
    let meta_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    for (k, v) in &item.meta_lines {
        if v.is_empty() {
            continue;
        }
        let r = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
        let kl = gtk4::Label::new(Some(k));
        kl.add_css_class("ig-muted");
        kl.set_xalign(0.0);
        let vl = gtk4::Label::new(Some(v));
        vl.set_xalign(0.0);
        vl.set_wrap(true);
        vl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        vl.set_selectable(true);
        r.append(&kl);
        r.append(&vl);
        meta_box.append(&r);
    }
    meta_scroll.set_child(Some(&meta_box));
    side.append(&meta_scroll);

    // Actions
    let actions = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    if item.day_int > 0 {
        let tm_btn = gtk4::Button::with_label(&format!("🕰 Jump to {}", day_int_to_pretty(item.day_int)));
        tm_btn.add_css_class("ig-primary-btn");
        let w_c = win.clone();
        let jd = on_jump_day.clone();
        let d = item.day_int;
        tm_btn.connect_clicked(move |_| {
            w_c.close();
            jd(d);
        });
        actions.append(&tm_btn);
    }

    if item.entity_id > 0 && !item.entity_type.is_empty() {
        let bm_btn = gtk4::Button::with_label(if item.is_bookmarked { "★ Bookmarked" } else { "☆ Bookmark" });
        bm_btn.add_css_class("ig-secondary-btn");
        let st_c = state.clone();
        let et = item.entity_type.clone();
        let eid = item.entity_id;
        let bmb_c = bm_btn.clone();
        bm_btn.connect_clicked(move |_| {
            if let Some(ref conn) = st_c.borrow().reader
                && let Ok(now_bm) = queries::toggle_bookmark(conn, &et, eid, "")
            {
                bmb_c.set_label(if now_bm { "★ Bookmarked" } else { "☆ Bookmark" });
            }
        });
        actions.append(&bm_btn);
    }

    if !item.abs_path.is_empty() {
        let row2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let open_btn = gtk4::Button::with_label("Open Player");
        open_btn.add_css_class("ig-secondary-btn");
        open_btn.set_hexpand(true);
        let p1 = item.abs_path.clone();
        open_btn.connect_clicked(move |_| open_external(&p1));

        let rev_btn = gtk4::Button::with_label("Folder");
        rev_btn.add_css_class("ig-secondary-btn");
        rev_btn.set_hexpand(true);
        let p2 = item.abs_path.clone();
        rev_btn.connect_clicked(move |_| reveal_in_file_manager(&p2));

        row2.append(&open_btn);
        row2.append(&rev_btn);
        actions.append(&row2);
    }
    if !item.external_url.is_empty() {
        let url_btn = gtk4::Button::with_label("↗ Open on Instagram");
        url_btn.add_css_class("ig-secondary-btn");
        let u = item.external_url.clone();
        url_btn.connect_clicked(move |_| open_url(&u));
        actions.append(&url_btn);
    }
    side.append(&actions);

    let win_c = win.clone();
    close_btn.connect_clicked(move |_| win_c.close());

    let pr_close = player_rc.clone();
    win.connect_close_request(move |_| {
        pr_close.borrow_mut().stop();
        glib::Propagation::Proceed
    });

    // Esc key closes lightbox
    let key_ctrl = gtk4::EventControllerKey::new();
    let win_k = win.clone();
    let pr_k = player_rc.clone();
    key_ctrl.connect_key_pressed(move |_, key, _, _| {
        match key {
            gtk4::gdk::Key::Escape => {
                win_k.close();
                glib::Propagation::Stop
            }
            gtk4::gdk::Key::space => {
                pr_k.borrow_mut().toggle_pause();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    win.add_controller(key_ctrl);

    win.present();
}

/// Lightbox with keyboard ← / → Prev/Next browsing across Explore/Profile galleries!
pub fn show_lightbox_gallery(
    parent: &gtk4::Window,
    state: Rc<RefCell<AppState>>,
    items: Vec<LightboxItem>,
    start_idx: usize,
    on_jump_day: Rc<dyn Fn(i32)>,
) {
    if items.is_empty() {
        return;
    }
    let idx = Rc::new(Cell::new(start_idx.min(items.len() - 1)));
    let items = Rc::new(items);
    let win = gtk4::Window::builder()
        .title("Media Inspector")
        .transient_for(parent)
        .modal(true)
        .default_width(1100)
        .default_height(740)
        .build();
    win.add_css_class("lightbox-bg");
    win.add_css_class(if state.borrow().config.dark_theme { "ig-dark" } else { "ig-light" });

    let outer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    win.set_child(Some(&outer));

    let stage = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    stage.set_hexpand(true);
    stage.set_vexpand(true);
    stage.set_margin_start(14);
    stage.set_margin_end(14);
    stage.set_margin_top(14);
    stage.set_margin_bottom(14);
    let pic = gtk4::Picture::new();
    pic.set_can_shrink(true);
    pic.set_hexpand(true);
    pic.set_vexpand(true);
    pic.set_content_fit(gtk4::ContentFit::Contain);
    stage.append(&pic);

    let nav = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let prev_b = gtk4::Button::from_icon_name("go-previous-symbolic");
    prev_b.add_css_class("ig-secondary-btn");
    let count_l = gtk4::Label::new(None);
    count_l.add_css_class("ig-pill");
    let next_b = gtk4::Button::from_icon_name("go-next-symbolic");
    next_b.add_css_class("ig-secondary-btn");
    let pause_b = gtk4::Button::from_icon_name("media-playback-pause-symbolic");
    pause_b.add_css_class("ig-secondary-btn");
    let sp = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    let time_l = gtk4::Label::new(Some(""));
    time_l.add_css_class("ig-muted");
    nav.append(&prev_b);
    nav.append(&count_l);
    nav.append(&next_b);
    nav.append(&sp);
    nav.append(&pause_b);
    nav.append(&time_l);
    stage.append(&nav);
    outer.append(&stage);

    let side = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    side.set_width_request(300);
    side.set_margin_start(8);
    side.set_margin_end(16);
    side.set_margin_top(16);
    side.set_margin_bottom(16);
    side.add_css_class("ig-card");
    let title_l = gtk4::Label::new(None);
    title_l.add_css_class("ig-view-title");
    title_l.set_xalign(0.0);
    title_l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let sub_l = gtk4::Label::new(None);
    sub_l.add_css_class("ig-subtitle");
    sub_l.set_xalign(0.0);
    sub_l.set_wrap(true);
    let meta_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let meta_sc = gtk4::ScrolledWindow::builder().vexpand(true).build();
    meta_sc.set_child(Some(&meta_box));
    let tm_b = gtk4::Button::with_label("Jump to Day");
    tm_b.add_css_class("ig-primary-btn");
    let bm_b = gtk4::Button::with_label("Bookmark");
    bm_b.add_css_class("ig-secondary-btn");
    let ext_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let open_b = gtk4::Button::with_label("Open Player");
    open_b.add_css_class("ig-secondary-btn");
    open_b.set_hexpand(true);
    let rev_b = gtk4::Button::with_label("Folder");
    rev_b.add_css_class("ig-secondary-btn");
    rev_b.set_hexpand(true);
    ext_row.append(&open_b);
    ext_row.append(&rev_b);
    side.append(&title_l);
    side.append(&sub_l);
    side.append(&meta_sc);
    side.append(&tm_b);
    side.append(&bm_b);
    side.append(&ext_row);
    outer.append(&side);

    let player_rc = state.borrow().player.clone();
    let render: Rc<dyn Fn()> = {
        let idx = idx.clone();
        let items = items.clone();
        let pic = pic.clone();
        let count_l = count_l.clone();
        let title_l = title_l.clone();
        let sub_l = sub_l.clone();
        let meta_box = meta_box.clone();
        let tm_b = tm_b.clone();
        let bm_b = bm_b.clone();
        let pause_b = pause_b.clone();
        let time_l = time_l.clone();
        let player_rc = player_rc.clone();
        let st_c = state.clone();
        Rc::new(move || {
            let cur = idx.get();
            let it = &items[cur];
            count_l.set_text(&format!("{} / {}", cur + 1, items.len()));
            title_l.set_text(&it.title);
            sub_l.set_text(&it.subtitle);
            tm_b.set_label(&format!("Jump to {}", day_int_to_pretty(it.day_int)));
            tm_b.set_visible(it.day_int > 0);
            bm_b.set_label(if it.is_bookmarked { "★ Bookmarked" } else { "☆ Bookmark" });
            while let Some(c) = meta_box.first_child() { meta_box.remove(&c); }
            if !it.caption.is_empty() {
                let cap = gtk4::Label::new(Some(&it.caption));
                cap.set_xalign(0.0);
                cap.set_wrap(true);
                cap.set_selectable(true);
                meta_box.append(&cap);
            }
            for (k, v) in &it.meta_lines {
                if v.is_empty() { continue; }
                let kl = gtk4::Label::new(Some(k));
                kl.add_css_class("ig-muted");
                kl.set_xalign(0.0);
                let vl = gtk4::Label::new(Some(v));
                vl.set_xalign(0.0);
                vl.set_wrap(true);
                vl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                vl.set_selectable(true);
                meta_box.append(&kl);
                meta_box.append(&vl);
            }

            player_rc.borrow_mut().stop();
            pic.set_paintable(gtk4::gdk::Paintable::NONE);
            let is_vid = it.media_kind == "video";
            let is_aud = it.media_kind == "audio";
            pause_b.set_visible(is_vid || is_aud);
            time_l.set_visible(is_vid || is_aud);
            if (is_vid || is_aud) && Path::new(&it.abs_path).is_file() {
                let tl_c = time_l.clone();
                let cb: Rc<dyn Fn(f64, f64, bool)> = Rc::new(move |pos, dur, _| {
                    tl_c.set_text(&format!("{} / {}", format_duration(pos), format_duration(dur)));
                });
                crate::media::player::MediaPlayer::play_media(
                    &player_rc,
                    &it.abs_path,
                    if is_vid { Some(pic.clone()) } else { None },
                    is_aud,
                    true,
                    Some(cb),
                );
            } else if Path::new(&it.abs_path).is_file() {
                if let Ok(t) = gtk4::gdk::Texture::from_file(&gtk4::gio::File::for_path(&it.abs_path)) {
                    pic.set_paintable(Some(&t));
                } else if let Some(tc) = st_c.borrow().thumbs.clone() {
                    let pc = pic.clone();
                    tc.request(&it.abs_path, false, 1200, move |tx| {
                        if let Some(tex) = tx { pc.set_paintable(Some(&tex)); }
                    });
                }
            }
        })
    };
    render();

    let len = items.len();
    let (ip, rp) = (idx.clone(), render.clone());
    prev_b.connect_clicked(move |_| { if ip.get() > 0 { ip.set(ip.get() - 1); rp(); } });
    let (in_, rn) = (idx.clone(), render.clone());
    next_b.connect_clicked(move |_| { if in_.get() + 1 < len { in_.set(in_.get() + 1); rn(); } });

    let pr_pa = player_rc.clone();
    pause_b.connect_clicked(move |b| {
        let playing = pr_pa.borrow_mut().toggle_pause();
        b.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
    });

    let (itm_t, idx_t, w_t) = (items.clone(), idx.clone(), win.clone());
    tm_b.connect_clicked(move |_| {
        let d = itm_t[idx_t.get()].day_int;
        if d > 0 { w_t.close(); on_jump_day(d); }
    });
    let (st_bm, itm_bm, idx_bm) = (state.clone(), items.clone(), idx.clone());
    bm_b.connect_clicked(move |b| {
        let it = &itm_bm[idx_bm.get()];
        if let Some(ref conn) = st_bm.borrow().reader
            && let Ok(on) = queries::toggle_bookmark(conn, &it.entity_type, it.entity_id, "")
        {
            b.set_label(if on { "★ Bookmarked" } else { "☆ Bookmark" });
        }
    });
    let (itm_o, idx_o) = (items.clone(), idx.clone());
    open_b.connect_clicked(move |_| open_external(&itm_o[idx_o.get()].abs_path));
    let (itm_r, idx_r) = (items.clone(), idx.clone());
    rev_b.connect_clicked(move |_| reveal_in_file_manager(&itm_r[idx_r.get()].abs_path));

    let pr_cl = player_rc.clone();
    win.connect_close_request(move |_| {
        pr_cl.borrow_mut().stop();
        glib::Propagation::Proceed
    });

    let key = gtk4::EventControllerKey::new();
    let (wk, ik, rk, prk) = (win.clone(), idx.clone(), render.clone(), player_rc.clone());
    key.connect_key_pressed(move |_, k, _, _| match k {
        gtk4::gdk::Key::Escape => { wk.close(); glib::Propagation::Stop }
        gtk4::gdk::Key::Left => { if ik.get() > 0 { ik.set(ik.get() - 1); rk(); } glib::Propagation::Stop }
        gtk4::gdk::Key::Right => { if ik.get() + 1 < len { ik.set(ik.get() + 1); rk(); } glib::Propagation::Stop }
        gtk4::gdk::Key::space => { prk.borrow_mut().toggle_pause(); glib::Propagation::Stop }
        _ => glib::Propagation::Proceed,
    });
    win.add_controller(key);
    win.present();
}

/// "On This Day" Memories popover (top-bar bell icon, mirrors Instagram Memories!).
pub fn build_on_this_day_popover(
    state: Rc<RefCell<AppState>>,
    on_jump_day: Rc<dyn Fn(i32)>,
) -> gtk4::Popover {
    use chrono::{Datelike, Utc};
    let pop = gtk4::Popover::new();
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    root.set_margin_start(12);
    root.set_margin_end(12);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_width_request(330);
    pop.set_child(Some(&root));

    let now = Utc::now();
    let (month, day) = {
        let st = state.borrow();
        if let Some(d) = st.date_scope.primary_day() {
            (((d / 100) % 100) as u32, (d % 100) as u32)
        } else {
            (now.month(), now.day())
        }
    };

    let hdr = gtk4::Label::new(Some(&format!("On This Day ({month:02}/{day:02})")));
    hdr.add_css_class("heading");
    hdr.set_xalign(0.0);
    root.append(&hdr);

    let (stats, _stories) = {
        let st = state.borrow();
        let rs = st.archive_root.to_string_lossy().to_string();
        st.reader
            .as_ref()
            .map(|c| queries::load_on_this_day_all_years(c, &rs, month, day))
            .unwrap_or_default()
    };

    if stats.is_empty() {
        let e = gtk4::Label::new(Some("No recorded Instagram memories on this calendar date."));
        e.add_css_class("ig-muted");
        e.set_wrap(true);
        e.set_xalign(0.0);
        root.append(&e);
    } else {
        for ds in stats.into_iter().take(8) {
            let b = gtk4::Button::new();
            b.add_css_class("ig-secondary-btn");
            let r = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let yl = gtk4::Label::new(Some(&day_int_to_pretty(ds.day_int)));
            yl.set_xalign(0.0);
            yl.set_hexpand(true);
            yl.add_css_class("heading");
            let ml = gtk4::Label::new(Some(&format!(
                "{} msgs · {}s · {}p",
                ds.msgs_sent + ds.msgs_recv,
                ds.stories,
                ds.posts + ds.archived_posts
            )));
            ml.add_css_class("ig-muted");
            ml.add_css_class("tabular");
            r.append(&yl);
            r.append(&ml);
            b.set_child(Some(&r));

            let pc = pop.clone();
            let jd = on_jump_day.clone();
            let target = ds.day_int;
            b.connect_clicked(move |_| {
                pc.popdown();
                jd(target);
            });
            root.append(&b);
        }
    }
    pop
}

/// Authentic 9:16 Instagram Story Viewer with segmented progress bars,
/// live video playback, insights reaction count, and keyboard navigation.
pub fn show_story_viewer(
    parent: &gtk4::Window,
    state: Rc<RefCell<AppState>>,
    stories: Vec<StoryItem>,
    start_idx: usize,
    on_jump_day: Rc<dyn Fn(i32)>,
) {
    if stories.is_empty() {
        return;
    }
    let idx = Rc::new(Cell::new(start_idx.min(stories.len() - 1)));
    let stories = Rc::new(stories);

    let win = gtk4::Window::builder()
        .title("Story Viewer")
        .transient_for(parent)
        .modal(true)
        .default_width(540)
        .default_height(840)
        .build();
    win.add_css_class("lightbox-bg");
    if state.borrow().config.dark_theme {
        win.add_css_class("ig-dark");
    }

    let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    outer.set_margin_start(18);
    outer.set_margin_end(18);
    outer.set_margin_top(14);
    outer.set_margin_bottom(14);
    win.set_child(Some(&outer));

    // Segmented progress bar strip
    let seg_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    seg_box.set_homogeneous(true);
    let max_segs = stories.len().min(20);
    let mut seg_bars = Vec::new();
    for _ in 0..max_segs {
        let pb = gtk4::ProgressBar::new();
        pb.set_valign(gtk4::Align::Center);
        seg_box.append(&pb);
        seg_bars.push(pb);
    }
    let seg_bars = Rc::new(seg_bars);
    outer.append(&seg_box);

    // Header
    let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let meta = state.borrow().meta.clone();
    let av = make_avatar_monogram(&meta.owner_username, 34);
    let htxt = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
    htxt.set_hexpand(true);
    let user_lbl = gtk4::Label::new(Some(&format!("@{}", meta.owner_username)));
    user_lbl.set_xalign(0.0);
    let ts_lbl = gtk4::Label::new(None);
    ts_lbl.add_css_class("ig-muted");
    ts_lbl.set_xalign(0.0);
    htxt.append(&user_lbl);
    htxt.append(&ts_lbl);
    let rx_badge = gtk4::Label::new(None);
    rx_badge.add_css_class("badge-story");
    let count_lbl = gtk4::Label::new(None);
    count_lbl.add_css_class("ig-pill");
    let close_btn = gtk4::Button::with_label("✕");
    close_btn.add_css_class("ig-secondary-btn");
    hdr.append(&av);
    hdr.append(&htxt);
    hdr.append(&rx_badge);
    hdr.append(&count_lbl);
    hdr.append(&close_btn);
    outer.append(&hdr);

    // Media canvas
    let picture = gtk4::Picture::new();
    picture.set_can_shrink(true);
    picture.set_vexpand(true);
    picture.set_hexpand(true);
    picture.set_content_fit(gtk4::ContentFit::Contain);
    outer.append(&picture);

    // Caption + metadata footer
    let cap_lbl = gtk4::Label::new(None);
    cap_lbl.set_wrap(true);
    cap_lbl.set_xalign(0.5);
    cap_lbl.set_selectable(true);
    outer.append(&cap_lbl);

    let nav = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let prev_btn = gtk4::Button::with_label("‹ Prev");
    prev_btn.add_css_class("ig-secondary-btn");
    let pause_btn = gtk4::Button::with_label("⏸");
    pause_btn.add_css_class("ig-secondary-btn");
    let mute_btn = gtk4::Button::with_label("🔊");
    mute_btn.add_css_class("ig-secondary-btn");
    let tm_btn = gtk4::Button::with_label("🕰 Time Machine");
    tm_btn.add_css_class("ig-primary-btn");
    tm_btn.set_hexpand(true);
    let ext_btn = gtk4::Button::with_label("mpv");
    ext_btn.add_css_class("ig-secondary-btn");
    let next_btn = gtk4::Button::with_label("Next ›");
    next_btn.add_css_class("ig-secondary-btn");
    nav.append(&prev_btn);
    nav.append(&pause_btn);
    nav.append(&mute_btn);
    nav.append(&tm_btn);
    nav.append(&ext_btn);
    nav.append(&next_btn);
    outer.append(&nav);

    let player_rc = state.borrow().player.clone();
    let render_story: Rc<dyn Fn()> = {
        let idx = idx.clone();
        let stories = stories.clone();
        let seg_bars = seg_bars.clone();
        let ts_lbl = ts_lbl.clone();
        let rx_badge = rx_badge.clone();
        let count_lbl = count_lbl.clone();
        let cap_lbl = cap_lbl.clone();
        let picture = picture.clone();
        let player_rc = player_rc.clone();
        let st_c = state.clone();
        Rc::new(move || {
            let cur = idx.get();
            let s = &stories[cur];
            let mapped = if stories.len() <= max_segs {
                cur
            } else {
                (cur * max_segs) / stories.len()
            };
            for (i, pb) in seg_bars.iter().enumerate() {
                pb.set_fraction(if i < mapped {
                    1.0
                } else if i == mapped {
                    0.5
                } else {
                    0.0
                });
            }
            ts_lbl.set_text(&format!("{} · {}", format_ts(s.ts_sec), s.camera_pos));
            rx_badge.set_text(&format!("❤️ {}", s.reactions_count));
            count_lbl.set_text(&format!("{} / {}", cur + 1, stories.len()));
            cap_lbl.set_text(&if !s.title.is_empty() {
                s.title.clone()
            } else if !s.music_genre.is_empty() {
                format!("♫ {}", s.music_genre)
            } else {
                String::new()
            });

            player_rc.borrow_mut().stop();
            picture.set_paintable(gtk4::gdk::Paintable::NONE);
            if s.media_kind == "video" && Path::new(&s.abs_path).is_file() {
                let seg_active = seg_bars.get(mapped).cloned();
                let cb: Rc<dyn Fn(f64, f64, bool)> = Rc::new(move |pos, dur, _| {
                    if let Some(ref pb) = seg_active
                        && dur > 0.0
                    {
                        pb.set_fraction((pos / dur).clamp(0.0, 1.0));
                    }
                });
                crate::media::player::MediaPlayer::play_media(
                    &player_rc,
                    &s.abs_path,
                    Some(picture.clone()),
                    false,
                    true,
                    Some(cb),
                );
            } else if Path::new(&s.abs_path).is_file() {
                if let Ok(tex) = gtk4::gdk::Texture::from_file(&gtk4::gio::File::for_path(&s.abs_path)) {
                    picture.set_paintable(Some(&tex));
                } else if let Some(thumbs) = st_c.borrow().thumbs.clone() {
                    let pc = picture.clone();
                    thumbs.request(&s.abs_path, false, 900, move |t| {
                        if let Some(tx) = t {
                            pc.set_paintable(Some(&tx));
                        }
                    });
                }
            }
        })
    };

    render_story();

    let rs_p = render_story.clone();
    let idx_p = idx.clone();
    prev_btn.connect_clicked(move |_| {
        let c = idx_p.get();
        if c > 0 {
            idx_p.set(c - 1);
            rs_p();
        }
    });
    let rs_n = render_story.clone();
    let idx_n = idx.clone();
    let len = stories.len();
    next_btn.connect_clicked(move |_| {
        let c = idx_n.get();
        if c + 1 < len {
            idx_n.set(c + 1);
            rs_n();
        }
    });

    let pr_pa = player_rc.clone();
    let pa_c = pause_btn.clone();
    pause_btn.connect_clicked(move |_| {
        let playing = pr_pa.borrow_mut().toggle_pause();
        pa_c.set_label(if playing { "⏸" } else { "▶" });
    });

    let pr_m = player_rc.clone();
    let mb_c = mute_btn.clone();
    mute_btn.connect_clicked(move |_| {
        let mut p = pr_m.borrow_mut();
        let next = !p.is_muted();
        p.set_muted(next);
        mb_c.set_label(if next { "🔇" } else { "🔊" });
    });

    let st_e = stories.clone();
    let idx_e = idx.clone();
    ext_btn.connect_clicked(move |_| open_external(&st_e[idx_e.get()].abs_path));

    let st_tm = stories.clone();
    let idx_tm = idx.clone();
    let w_tm = win.clone();
    tm_btn.connect_clicked(move |_| {
        let day = st_tm[idx_tm.get()].day_int;
        if day > 0 {
            w_tm.close();
            on_jump_day(day);
        }
    });

    let wc = win.clone();
    close_btn.connect_clicked(move |_| wc.close());

    let pr_cl = player_rc.clone();
    win.connect_close_request(move |_| {
        pr_cl.borrow_mut().stop();
        glib::Propagation::Proceed
    });

    let key = gtk4::EventControllerKey::new();
    let wk = win.clone();
    let rs_k = render_story.clone();
    let idx_k = idx.clone();
    let pr_k = player_rc.clone();
    key.connect_key_pressed(move |_, k, _, _| match k {
        gtk4::gdk::Key::Escape => {
            wk.close();
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Left => {
            let c = idx_k.get();
            if c > 0 {
                idx_k.set(c - 1);
                rs_k();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Right => {
            let c = idx_k.get();
            if c + 1 < len {
                idx_k.set(c + 1);
                rs_k();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::space => {
            pr_k.borrow_mut().toggle_pause();
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    win.add_controller(key);

    win.present();
}

/// Interactive Time Machine Calendar Popover with activity density highlighting!
pub fn build_calendar_popover(
    state: Rc<RefCell<AppState>>,
    on_pick: Rc<dyn Fn(i32)>,
) -> gtk4::Popover {
    let pop = gtk4::Popover::new();
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    root.set_margin_start(10);
    root.set_margin_end(10);
    root.set_margin_top(10);
    root.set_margin_bottom(10);
    pop.set_child(Some(&root));

    let cur_day = state.borrow().date_scope.primary_day().unwrap_or(state.borrow().tm_day);
    let init_y = if cur_day > 20100000 { cur_day / 10000 } else { 2025 };
    let init_m = if cur_day > 20100000 {
        ((cur_day / 100) % 100).clamp(1, 12) as u32
    } else {
        1
    };

    let year_cell = Rc::new(Cell::new(init_y));
    let month_cell = Rc::new(Cell::new(init_m));

    // Pre-index daily event totals in a HashMap for O(1) coloring
    let stats_map: Rc<HashMap<i32, i64>> = Rc::new(
        state
            .borrow()
            .daily_stats
            .iter()
            .map(|d| (d.day_int, d.total_events))
            .collect(),
    );

    let nav = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    let prev_y = gtk4::Button::with_label("«");
    prev_y.add_css_class("tm-step-btn");
    let prev_m = gtk4::Button::with_label("‹");
    prev_m.add_css_class("tm-step-btn");
    let title = gtk4::Label::new(None);
    title.set_hexpand(true);
    title.add_css_class("heading");
    let next_m = gtk4::Button::with_label("›");
    next_m.add_css_class("tm-step-btn");
    let next_y = gtk4::Button::with_label("»");
    next_y.add_css_class("tm-step-btn");
    nav.append(&prev_y);
    nav.append(&prev_m);
    nav.append(&title);
    nav.append(&next_m);
    nav.append(&next_y);
    root.append(&nav);

    let grid = gtk4::Grid::new();
    grid.set_row_spacing(3);
    grid.set_column_spacing(3);
    for (i, d) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].iter().enumerate() {
        let l = gtk4::Label::new(Some(d));
        l.add_css_class("ig-muted");
        grid.attach(&l, i as i32, 0, 1, 1);
    }
    root.append(&grid);

    let foot = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let peak_btn = gtk4::Button::with_label("🔥 Peak Day");
    peak_btn.add_css_class("ig-secondary-btn");
    peak_btn.set_hexpand(true);
    let latest_btn = gtk4::Button::with_label("Latest");
    latest_btn.add_css_class("ig-secondary-btn");
    foot.append(&peak_btn);
    foot.append(&latest_btn);
    root.append(&foot);

    let render_month: Rc<dyn Fn()> = {
        let grid = grid.clone();
        let title = title.clone();
        let yc = year_cell.clone();
        let mc = month_cell.clone();
        let smap = stats_map.clone();
        let pop_c = pop.clone();
        let st_c = state.clone();
        let op = on_pick.clone();
        Rc::new(move || {
            // Clear rows 1..=6
            for row in 1..=6 {
                for col in 0..7 {
                    if let Some(ch) = grid.child_at(col, row) {
                        grid.remove(&ch);
                    }
                }
            }
            let y = yc.get();
            let m = mc.get();
            const MN: [&str; 12] = [
                "January", "February", "March", "April", "May", "June",
                "July", "August", "September", "October", "November", "December",
            ];
            title.set_text(&format!("{} {y}", MN[(m - 1) as usize]));
            let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else {
                return;
            };
            let lead = first.weekday().num_days_from_monday() as i32;
            let days_in_m = (1..=31)
                .rev()
                .find(|&d| NaiveDate::from_ymd_opt(y, m, d).is_some())
                .unwrap_or(30);
            let sel_day = st_c.borrow().tm_day;

            for d in 1..=days_in_m {
                let idx = lead + (d as i32 - 1);
                let row = 1 + idx / 7;
                let col = idx % 7;
                let day_int = y * 10000 + m as i32 * 100 + d as i32;
                let ev = smap.get(&day_int).copied().unwrap_or(0);
                let btn = gtk4::Button::with_label(&d.to_string());
                btn.add_css_class("calendar-day-btn");
                if day_int == sel_day {
                    btn.add_css_class("calendar-day-selected");
                } else if ev >= 150 {
                    btn.add_css_class("calendar-day-heavy");
                } else if ev > 0 {
                    btn.add_css_class("calendar-day-active");
                }
                if ev > 0 {
                    btn.set_tooltip_text(Some(&format!("{} — {} events", day_int_to_pretty(day_int), ev)));
                }
                let pc = pop_c.clone();
                let op_c = op.clone();
                btn.connect_clicked(move |_| {
                    pc.popdown();
                    op_c(day_int);
                });
                grid.attach(&btn, col, row, 1, 1);
            }
        })
    };

    render_month();

    let rm1 = render_month.clone();
    let yc1 = year_cell.clone();
    prev_y.connect_clicked(move |_| {
        yc1.set(yc1.get() - 1);
        rm1();
    });
    let rm2 = render_month.clone();
    let yc2 = year_cell.clone();
    next_y.connect_clicked(move |_| {
        yc2.set(yc2.get() + 1);
        rm2();
    });
    let rm3 = render_month.clone();
    let mc3 = month_cell.clone();
    let yc3 = year_cell.clone();
    prev_m.connect_clicked(move |_| {
        let m = mc3.get();
        if m == 1 {
            mc3.set(12);
            yc3.set(yc3.get() - 1);
        } else {
            mc3.set(m - 1);
        }
        rm3();
    });
    let rm4 = render_month.clone();
    let mc4 = month_cell.clone();
    let yc4 = year_cell.clone();
    next_m.connect_clicked(move |_| {
        let m = mc4.get();
        if m == 12 {
            mc4.set(1);
            yc4.set(yc4.get() + 1);
        } else {
            mc4.set(m + 1);
        }
        rm4();
    });

    let st_pk = state.clone();
    let p_pk = pop.clone();
    let op_pk = on_pick.clone();
    peak_btn.connect_clicked(move |_| {
        let best = st_pk
            .borrow()
            .daily_stats
            .iter()
            .max_by_key(|d| d.total_events)
            .map(|d| d.day_int)
            .unwrap_or(0);
        if best > 0 {
            p_pk.popdown();
            op_pk(best);
        }
    });

    let st_lt = state.clone();
    let p_lt = pop.clone();
    let op_lt = on_pick.clone();
    latest_btn.connect_clicked(move |_| {
        let last = st_lt.borrow().meta.last_day_int;
        if last > 0 {
            p_lt.popdown();
            op_lt(last);
        }
    });

    pop
}

/// Archive Manager & Export Digest dialog.
pub fn show_archive_manager(
    parent: &gtk4::Window,
    state: Rc<RefCell<AppState>>,
    on_open_folder: Rc<dyn Fn()>,
    on_rebuild: Rc<dyn Fn()>,
    on_switch_archive: Rc<dyn Fn(String)>,
    on_scale_change: Rc<dyn Fn(f64)>,
) {
    let init_scale = state.borrow().ui_scale;
    let win = gtk4::Window::builder()
        .title("Archive Manager & Display")
        .transient_for(parent)
        .modal(true)
        .default_width(crate::ui::theme::px(680, init_scale))
        .default_height(crate::ui::theme::px(650, init_scale))
        .build();
    {
        let st = state.borrow();
        crate::ui::theme::apply_window_classes(&win, st.config.dark_theme, st.turbo_mode, st.time_machine());
        if st.reduced_motion {
            win.add_css_class("mode-reduced");
        }
    }
    win.add_css_class("chronogram-root");

    let scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    scroll.set_child(Some(&body));
    win.set_child(Some(&scroll));

    let hdr = gtk4::Label::new(Some("Archive Manager"));
    hdr.add_css_class("title-2");
    hdr.set_xalign(0.0);
    body.append(&hdr);

    // Current archive card
    let (root_str, db_sz, thumb_sz, parse_ms, fmt, files_summary, gpu_desc) = {
        let st = state.borrow();
        let db_sz = std::fs::metadata(&st.db_path).map(|m| m.len() as i64).unwrap_or(0);
        let td = thumb_dir_for(&st.archive_root);
        let th_sz = dir_size_bytes(&td) as i64;
        let fs = st
            .reader
            .as_ref()
            .map(queries::load_indexed_file_summary)
            .unwrap_or_default();
        (
            st.archive_root.to_string_lossy().to_string(),
            db_sz,
            th_sz,
            st.meta.total_parse_ms,
            st.meta.export_format.clone(),
            fs,
            crate::ui::gpu::gpu_badge_label(&st.gpu, st.turbo_mode),
        )
    };

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("ig-card");
    let p_lbl = gtk4::Label::new(Some(&format!("Folder: {root_str} (read-only)")));
    p_lbl.set_xalign(0.0);
    p_lbl.set_wrap(true);
    p_lbl.set_selectable(true);
    let stats_lbl = gtk4::Label::new(Some(&format!(
        "{gpu_desc} · {} · DB: {} · Cache: {} · Indexed in {:.2}s",
        fmt.to_uppercase(),
        format_bytes(db_sz),
        format_bytes(thumb_sz),
        parse_ms as f64 / 1000.0
    )));
    stats_lbl.add_css_class("ig-subtitle");
    stats_lbl.set_xalign(0.0);
    card.append(&p_lbl);
    card.append(&stats_lbl);

    let btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let open_btn = gtk4::Button::with_label("Open Another Folder...");
    open_btn.add_css_class("ig-primary-btn");
    let rebuild_btn = gtk4::Button::with_label("↻ Rebuild Index");
    rebuild_btn.add_css_class("ig-secondary-btn");
    let clear_btn = gtk4::Button::with_label("Clear Thumb Cache");
    clear_btn.add_css_class("ig-secondary-btn");
    let export_btn = gtk4::Button::with_label("Export Day Digest (.md)");
    export_btn.add_css_class("ig-secondary-btn");
    btn_row.append(&open_btn);
    btn_row.append(&rebuild_btn);
    btn_row.append(&clear_btn);
    btn_row.append(&export_btn);
    card.append(&btn_row);
    body.append(&card);

    let feedback = gtk4::Label::new(None);
    feedback.add_css_class("ig-subtitle");
    feedback.set_xalign(0.0);
    body.append(&feedback);

    let w1 = win.clone();
    open_btn.connect_clicked(move |_| {
        w1.close();
        on_open_folder();
    });
    let w2 = win.clone();
    rebuild_btn.connect_clicked(move |_| {
        w2.close();
        on_rebuild();
    });
    let st_cl = state.clone();
    let fb_cl = feedback.clone();
    clear_btn.connect_clicked(move |_| {
        let freed = clear_thumb_cache(&st_cl.borrow().archive_root);
        fb_cl.set_text(&format!("Cleared thumbnail cache ({} freed).", format_bytes(freed as i64)));
    });
    let st_ex = state.clone();
    let fb_ex = feedback.clone();
    export_btn.connect_clicked(move |_| {
        let st = st_ex.borrow();
        let scope = st.date_scope;
        if let Some(ref conn) = st.reader {
            let root_s = st.archive_root.to_string_lossy().to_string();
            let out_dir = crate::config::data_dir().join("exports");
            let _ = std::fs::create_dir_all(&out_dir);
            match scope {
                DateScope::SingleDay(day) | DateScope::AsOf(day) => {
                    let digest = queries::load_day_digest(conn, &root_s, day);
                    let out_file = out_dir.join(format!("day-{}.md", day_int_to_string(day)));
                    match export_day_digest_markdown(&digest, &out_file) {
                        Ok(()) => fb_ex.set_text(&format!("Saved digest to {}", out_file.display())),
                        Err(e) => fb_ex.set_text(&format!("Export failed: {e}")),
                    }
                }
                _ => {
                    let stats = queries::load_scope_summary(conn, scope);
                    let stories = queries::load_stories_scoped(conn, &root_s, scope, None, 100, 0);
                    let posts = queries::load_posts_scoped(conn, &root_s, &["post","archived_post","other_content","repost"], scope, 100, 0);
                    let out_file = out_dir.join(format!("report-{}.md", chrono::Utc::now().timestamp()));
                    match crate::media::export::export_interval_digest_markdown(scope, &stats, &stories, &posts, &out_file) {
                        Ok(()) => fb_ex.set_text(&format!("Saved interval report to {}", out_file.display())),
                        Err(e) => fb_ex.set_text(&format!("Export failed: {e}")),
                    }
                }
            }
        }
    });

    // Display & DPI Scale card
    let dpi_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    dpi_card.add_css_class("ig-card");
    let dpi_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let dpi_title = gtk4::Label::new(Some("Display Scale / App DPI"));
    dpi_title.add_css_class("heading");
    dpi_title.set_xalign(0.0);
    dpi_title.set_hexpand(true);
    let dpi_val = gtk4::Label::new(Some(&format!(
        "{:.0}% · {:.0} DPI",
        init_scale * 100.0,
        init_scale * 96.0
    )));
    dpi_val.add_css_class("ig-pill");
    dpi_hdr.append(&dpi_title);
    dpi_hdr.append(&dpi_val);
    dpi_card.append(&dpi_hdr);

    let dpi_ctrl = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let d_minus = gtk4::Button::with_label("−");
    d_minus.add_css_class("ig-secondary-btn");
    let d_slider = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 75.0, 175.0, 5.0);
    d_slider.set_hexpand(true);
    d_slider.set_draw_value(false);
    d_slider.set_value((init_scale * 100.0).round());
    let d_plus = gtk4::Button::with_label("+");
    d_plus.add_css_class("ig-secondary-btn");
    let d_reset = gtk4::Button::with_label("Reset 100%");
    d_reset.add_css_class("ig-secondary-btn");
    dpi_ctrl.append(&d_minus);
    dpi_ctrl.append(&d_slider);
    dpi_ctrl.append(&d_plus);
    dpi_ctrl.append(&d_reset);
    dpi_card.append(&dpi_ctrl);

    let dpi_guard = std::rc::Rc::new(std::cell::Cell::new(false));
    let sync_dpi = {
        let on_sc = on_scale_change.clone();
        let dv = dpi_val.clone();
        let ds = d_slider.clone();
        let dg = dpi_guard.clone();
        std::rc::Rc::new(move |scale: f64| {
            let s = crate::config::clamp_ui_scale(scale);
            dg.set(true);
            ds.set_value((s * 100.0).round());
            dg.set(false);
            dv.set_text(&format!("{:.0}% · {:.0} DPI", s * 100.0, s * 96.0));
            on_sc(s);
        })
    };
    {
        let sd = sync_dpi.clone();
        let dg = dpi_guard.clone();
        d_slider.connect_value_changed(move |sc| {
            if !dg.get() {
                sd(sc.value() / 100.0);
            }
        });
    }
    {
        let sd = sync_dpi.clone();
        let st_c = state.clone();
        d_minus.connect_clicked(move |_| sd(st_c.borrow().ui_scale - 0.10));
    }
    {
        let sd = sync_dpi.clone();
        let st_c = state.clone();
        d_plus.connect_clicked(move |_| sd(st_c.borrow().ui_scale + 0.10));
    }
    {
        let sd = sync_dpi.clone();
        d_reset.connect_clicked(move |_| sd(1.0));
    }
    let dpi_presets = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    for pct in [85, 100, 115, 125, 140, 160] {
        let b = gtk4::Button::with_label(&format!("{pct}%"));
        b.add_css_class("chip-btn");
        let sd = sync_dpi.clone();
        b.connect_clicked(move |_| sd(pct as f64 / 100.0));
        dpi_presets.append(&b);
    }
    dpi_card.append(&dpi_presets);
    body.append(&dpi_card);

    // Recent archives
    let recents = state.borrow().config.recent_archives.clone();
    if recents.len() > 1 {
        let rl = gtk4::Label::new(Some("Recent Archives"));
        rl.add_css_class("heading");
        rl.set_xalign(0.0);
        body.append(&rl);
        let rbox = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        for rec in recents {
            let b = gtk4::Button::with_label(&rec);
            b.add_css_class("ig-secondary-btn");
            b.set_halign(gtk4::Align::Fill);
            let wc = win.clone();
            let sw = on_switch_archive.clone();
            b.connect_clicked(move |_| {
                wc.close();
                sw(rec.clone());
            });
            rbox.append(&b);
        }
        body.append(&rbox);
    }

    // Coverage table
    let cov_lbl = gtk4::Label::new(Some("Indexed File Coverage"));
    cov_lbl.add_css_class("heading");
    cov_lbl.set_xalign(0.0);
    body.append(&cov_lbl);

    let cov_card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    cov_card.add_css_class("ig-card");
    for (cat, files, recs) in files_summary {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let c = gtk4::Label::new(Some(&cat));
        c.set_hexpand(true);
        c.set_xalign(0.0);
        let f = gtk4::Label::new(Some(&format!("{files} files")));
        f.add_css_class("ig-muted");
        let r = gtk4::Label::new(Some(&format!("{} records", format_compact(recs))));
        r.add_css_class("ig-pill");
        row.append(&c);
        row.append(&f);
        row.append(&r);
        cov_card.append(&row);
    }
    body.append(&cov_card);

    win.present();
}

/// Bookmarks viewer dialog.
pub fn show_bookmarks_dialog(
    parent: &gtk4::Window,
    state: Rc<RefCell<AppState>>,
    on_jump_day: Rc<dyn Fn(i32)>,
    on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
) {
    let win = gtk4::Window::builder()
        .title("Saved Bookmarks")
        .transient_for(parent)
        .modal(true)
        .default_width(640)
        .default_height(560)
        .build();
    if state.borrow().config.dark_theme {
        win.add_css_class("ig-dark");
    }
    win.add_css_class("chronogram-root");

    let scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    list.set_margin_start(16);
    list.set_margin_end(16);
    list.set_margin_top(16);
    list.set_margin_bottom(16);
    scroll.set_child(Some(&list));
    win.set_child(Some(&scroll));

    let hdr = gtk4::Label::new(Some("★ Local Bookmarks"));
    hdr.add_css_class("title-2");
    hdr.set_xalign(0.0);
    list.append(&hdr);

    let items = {
        let st = state.borrow();
        let root_s = st.archive_root.to_string_lossy().to_string();
        st.reader
            .as_ref()
            .map(|c| queries::load_bookmarks(c, &root_s))
            .unwrap_or_default()
    };

    if items.is_empty() {
        let e = gtk4::Label::new(Some("No bookmarks yet. Star any post, story, message, or vault media!"));
        e.add_css_class("ig-muted");
        e.set_xalign(0.0);
        list.append(&e);
    } else {
        for bm in items {
            let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            card.add_css_class("ig-card");
            let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            info.set_hexpand(true);
            let t = gtk4::Label::new(Some(&format!("[{}] {}", bm.entity_type, bm.title)));
            t.set_xalign(0.0);
            t.add_css_class("heading");
            let p = gtk4::Label::new(Some(&bm.preview));
            p.set_xalign(0.0);
            p.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            p.add_css_class("ig-subtitle");
            info.append(&t);
            info.append(&p);
            card.append(&info);

            if bm.thread_id > 0 {
                let b = gtk4::Button::with_label("Open Chat");
                b.add_css_class("ig-secondary-btn");
                let ot = on_open_thread.clone();
                let tid = bm.thread_id;
                let d = bm.day_int;
                let wc = win.clone();
                b.connect_clicked(move |_| {
                    wc.close();
                    ot(tid, if d > 0 { Some(d) } else { None });
                });
                card.append(&b);
            }
            if bm.day_int > 0 {
                let jd_b = gtk4::Button::with_label(&day_int_to_string(bm.day_int));
                jd_b.add_css_class("ig-primary-btn");
                let jd = on_jump_day.clone();
                let d = bm.day_int;
                let wc = win.clone();
                jd_b.connect_clicked(move |_| {
                    wc.close();
                    jd(d);
                });
                card.append(&jd_b);
            }
            list.append(&card);
        }
    }

    win.present();
}
