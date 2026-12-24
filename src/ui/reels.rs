use crate::db::queries;
use crate::media::open_external;
use crate::media::player::MediaPlayer;
use crate::models::*;
use crate::ui::AppState;
use crate::ui::overlays::format_duration;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

pub struct ReelsView {
    pub root: gtk4::Box,
    state: Rc<RefCell<AppState>>,
    videos: Rc<RefCell<Vec<MediaItem>>>,
    idx: Rc<Cell<usize>>,
    source_filter: Rc<RefCell<String>>,
    picture: gtk4::Picture,
    title_lbl: gtk4::Label,
    meta_lbl: gtk4::Label,
    cap_lbl: gtk4::Label,
    count_lbl: gtk4::Label,
    play_btn: gtk4::Button,
    mute_btn: gtk4::Button,
    bm_btn: gtk4::Button,
    scale: gtk4::Scale,
    time_lbl: gtk4::Label,
    seeking_guard: Rc<Cell<bool>>,
    on_jump_day: Rc<dyn Fn(i32)>,
}

impl ReelsView {
    pub fn new(state: Rc<RefCell<AppState>>, on_jump_day: Rc<dyn Fn(i32)>) -> Rc<Self> {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        root.set_margin_start(16);
        root.set_margin_end(16);
        root.set_margin_top(12);
        root.set_margin_bottom(12);

        // Source filter chips
        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        chips_box.set_hexpand(true);
        let count_lbl = gtk4::Label::new(Some("0 videos"));
        count_lbl.add_css_class("ig-pill");
        top.append(&chips_box);
        top.append(&count_lbl);
        root.append(&top);

        // Main stage: centered vertical 9:16 Reels frame + side controls
        let center = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
        center.set_halign(gtk4::Align::Center);
        center.set_vexpand(true);
        root.append(&center);

        let stage = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        stage.add_css_class("reels-stage");
        stage.set_width_request(420);
        stage.set_vexpand(true);
        stage.set_margin_top(4);
        stage.set_margin_bottom(4);

        let picture = gtk4::Picture::new();
        picture.set_can_shrink(true);
        picture.set_hexpand(true);
        picture.set_vexpand(true);
        picture.set_content_fit(gtk4::ContentFit::Contain);
        stage.append(&picture);

        let prog_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        prog_row.set_margin_start(10);
        prog_row.set_margin_end(10);
        prog_row.set_margin_bottom(8);
        let scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.0, 100.0, 0.2);
        scale.set_hexpand(true);
        scale.set_draw_value(false);
        let time_lbl = gtk4::Label::new(Some("0:00 / 0:00"));
        time_lbl.add_css_class("ig-muted");
        prog_row.append(&scale);
        prog_row.append(&time_lbl);
        stage.append(&prog_row);
        center.append(&stage);

        // Right metadata & actions rail
        let rail = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        rail.set_width_request(290);
        rail.set_valign(gtk4::Align::Center);
        rail.add_css_class("ig-card");

        let title_lbl = gtk4::Label::new(Some("Reels Viewer"));
        title_lbl.add_css_class("heading");
        title_lbl.set_xalign(0.0);
        title_lbl.set_wrap(true);
        title_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        title_lbl.set_lines(2);

        let meta_lbl = gtk4::Label::new(Some(""));
        meta_lbl.add_css_class("ig-subtitle");
        meta_lbl.set_xalign(0.0);
        meta_lbl.set_wrap(true);

        let cap_lbl = gtk4::Label::new(Some(""));
        cap_lbl.set_xalign(0.0);
        cap_lbl.set_wrap(true);
        cap_lbl.set_lines(6);
        cap_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        cap_lbl.set_selectable(true);

        let nav_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let prev_btn = gtk4::Button::with_label("↑ Prev");
        prev_btn.add_css_class("ig-secondary-btn");
        prev_btn.set_hexpand(true);
        let next_btn = gtk4::Button::with_label("↓ Next");
        next_btn.add_css_class("ig-primary-btn");
        next_btn.set_hexpand(true);
        nav_row.append(&prev_btn);
        nav_row.append(&next_btn);

        let play_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let play_btn = gtk4::Button::with_label("▶ Play");
        play_btn.add_css_class("ig-secondary-btn");
        play_btn.set_hexpand(true);
        let mute_btn = gtk4::Button::with_label("🔊 Sound");
        mute_btn.add_css_class("ig-secondary-btn");
        play_row.append(&play_btn);
        play_row.append(&mute_btn);

        let bm_btn = gtk4::Button::with_label("☆ Bookmark");
        bm_btn.add_css_class("ig-secondary-btn");
        let tm_btn = gtk4::Button::with_label("🕰 Jump to This Day");
        tm_btn.add_css_class("ig-secondary-btn");
        let ext_btn = gtk4::Button::with_label("Open in mpv");
        ext_btn.add_css_class("ig-secondary-btn");

        let hint = gtk4::Label::new(Some("Tip: Use ↑/↓ or buttons. Turbo Mode shows poster frame until you hit Play."));
        hint.add_css_class("ig-muted");
        hint.set_xalign(0.0);
        hint.set_wrap(true);

        rail.append(&title_lbl);
        rail.append(&meta_lbl);
        rail.append(&cap_lbl);
        rail.append(&nav_row);
        rail.append(&play_row);
        rail.append(&bm_btn);
        rail.append(&tm_btn);
        rail.append(&ext_btn);
        rail.append(&hint);
        center.append(&rail);

        let view = Rc::new(Self {
            root,
            state,
            videos: Rc::new(RefCell::new(Vec::new())),
            idx: Rc::new(Cell::new(0)),
            source_filter: Rc::new(RefCell::new("stories".to_string())),
            picture,
            title_lbl,
            meta_lbl,
            cap_lbl,
            count_lbl,
            play_btn,
            mute_btn,
            bm_btn,
            scale,
            time_lbl,
            seeking_guard: Rc::new(Cell::new(false)),
            on_jump_day,
        });

        // Chips
        let chip_refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (key, lbl) in [
            ("stories", "Stories Videos"),
            ("posts", "Posts & Archived"),
            ("dm", "DM Videos"),
            ("all", "All Videos"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if key == "stories" {
                b.add_css_class("chip-active");
            }
            let vc = view.clone();
            let k = key.to_string();
            let cr = chip_refs.clone();
            b.connect_clicked(move |_| {
                *vc.source_filter.borrow_mut() = k.clone();
                for (ck, cb) in cr.borrow().iter() {
                    if ck == &k {
                        cb.add_css_class("chip-active");
                    } else {
                        cb.remove_css_class("chip-active");
                    }
                }
                vc.refresh();
            });
            chips_box.append(&b);
            chip_refs.borrow_mut().push((key.to_string(), b));
        }

        let vp = view.clone();
        prev_btn.connect_clicked(move |_| vp.step(-1));
        let vn = view.clone();
        next_btn.connect_clicked(move |_| vn.step(1));

        let vpl = view.clone();
        view.play_btn.connect_clicked(move |_| vpl.toggle_play_current());

        let vm = view.clone();
        view.mute_btn.connect_clicked(move |_| {
            let pr = vm.state.borrow().player.clone();
            let mut p = pr.borrow_mut();
            let next = !p.is_muted();
            p.set_muted(next);
            vm.mute_btn.set_label(if next { "🔇 Muted" } else { "🔊 Sound" });
        });

        let vbm = view.clone();
        view.bm_btn.connect_clicked(move |_| {
            let id_opt = vbm.videos.borrow().get(vbm.idx.get()).map(|m| m.id);
            if let Some(mid) = id_opt
                && let Some(ref conn) = vbm.state.borrow().reader
                && let Ok(on) = queries::toggle_bookmark(conn, "media", mid, "")
            {
                vbm.bm_btn.set_label(if on { "★ Bookmarked" } else { "☆ Bookmark" });
                if let Some(m) = vbm.videos.borrow_mut().get_mut(vbm.idx.get()) {
                    m.is_bookmarked = on;
                }
            }
        });

        let vtm = view.clone();
        tm_btn.connect_clicked(move |_| {
            let d = vtm.videos.borrow().get(vtm.idx.get()).map(|m| m.day_int).unwrap_or(0);
            if d > 0 {
                (vtm.on_jump_day)(d);
            }
        });

        let vex = view.clone();
        ext_btn.connect_clicked(move |_| {
            if let Some(m) = vex.videos.borrow().get(vex.idx.get()) {
                open_external(&m.abs_path);
            }
        });

        let vs = view.clone();
        view.scale.connect_value_changed(move |sc| {
            if !vs.seeking_guard.get() {
                vs.state.borrow().player.borrow().seek_seconds(sc.value());
            }
        });

        view
    }

    pub fn stop_playback(&self) {
        self.state.borrow().player.borrow_mut().stop();
        self.play_btn.set_label("▶ Play");
    }

    pub fn refresh(&self) {
        self.stop_playback();
        let src = self.source_filter.borrow().clone();
        let list = {
            let st = self.state.borrow();
            let root_s = st.archive_root.to_string_lossy().to_string();
            st.reader
                .as_ref()
                .map(|c| queries::load_reels_videos_scoped(c, &root_s, &src, st.date_scope, 500))
                .unwrap_or_default()
        };
        self.videos.replace(list);
        self.idx.set(0);
        self.show_current(false);
    }

    fn step(&self, delta: isize) {
        let len = self.videos.borrow().len();
        if len == 0 {
            return;
        }
        let next = (self.idx.get() as isize + delta).clamp(0, len as isize - 1) as usize;
        self.idx.set(next);
        let auto = !self.state.borrow().turbo_mode;
        self.show_current(auto);
    }

    fn show_current(&self, autoplay: bool) {
        self.stop_playback();
        let m_opt = self.videos.borrow().get(self.idx.get()).cloned();
        let len = self.videos.borrow().len();
        let Some(m) = m_opt else {
            self.count_lbl.set_text("0 videos");
            self.title_lbl.set_text("No videos match this filter / day");
            self.meta_lbl.set_text("");
            self.cap_lbl.set_text("");
            self.picture.set_paintable(gtk4::gdk::Paintable::NONE);
            return;
        };
        self.count_lbl.set_text(&format!("{} / {}", self.idx.get() + 1, len));
        self.title_lbl.set_text(if !m.title.is_empty() { &m.title } else { &m.basename });
        self.meta_lbl.set_text(&format!(
            "{} · {} · {}{}",
            format_ts(m.ts_sec),
            m.source_cat,
            format_bytes(m.size_bytes),
            if m.reactions_count > 0 {
                format!(" · ❤️ {}", m.reactions_count)
            } else {
                String::new()
            }
        ));
        self.cap_lbl.set_text(&m.caption);
        self.bm_btn.set_label(if m.is_bookmarked { "★ Bookmarked" } else { "☆ Bookmark" });
        self.time_lbl.set_text("0:00 / 0:00");
        self.picture.set_paintable(gtk4::gdk::Paintable::NONE);

        if let Some(tc) = self.state.borrow().thumbs.clone() {
            let pic_c = self.picture.clone();
            tc.request(&m.abs_path, true, 540, move |tex| {
                if let Some(t) = tex {
                    pic_c.set_paintable(Some(&t));
                }
            });
        }
        if autoplay {
            self.toggle_play_current();
        }
    }

    fn toggle_play_current(&self) {
        let m_opt = self.videos.borrow().get(self.idx.get()).cloned();
        let Some(m) = m_opt else { return };
        let player_rc = self.state.borrow().player.clone();
        if player_rc.borrow().current_uri() == m.abs_path {
            let playing = player_rc.borrow_mut().toggle_pause();
            self.play_btn.set_label(if playing { "⏸ Pause" } else { "▶ Play" });
            return;
        }
        if !Path::new(&m.abs_path).is_file() {
            return;
        }
        let sg = self.seeking_guard.clone();
        let sc = self.scale.clone();
        let tl = self.time_lbl.clone();
        let pb = self.play_btn.clone();
        let cb: Rc<dyn Fn(f64, f64, bool)> = Rc::new(move |pos, dur, ended| {
            if dur > 0.0 && !sg.get() {
                sg.set(true);
                sc.set_range(0.0, dur.max(0.5));
                sc.set_value(pos.clamp(0.0, dur));
                sg.set(false);
            }
            tl.set_text(&format!("{} / {}", format_duration(pos), format_duration(dur)));
            if ended {
                pb.set_label("▶ Replay");
            }
        });
        MediaPlayer::play_media(
            &player_rc,
            &m.abs_path,
            Some(self.picture.clone()),
            false,
            true,
            Some(cb),
        );
        self.play_btn.set_label("⏸ Pause");
    }
}
