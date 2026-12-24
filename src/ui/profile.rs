use crate::db::queries;
use crate::models::*;
use crate::ui::AppState;
use crate::ui::overlays::{LightboxItem, show_lightbox, show_story_viewer};
use crate::ui::theme::make_avatar_monogram;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub struct ProfileView {
    pub root: gtk4::ScrolledWindow,
    clamp: libadwaita::Clamp,
    content: gtk4::Box,
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    active_tab: Rc<RefCell<String>>,
    on_jump_day: Rc<dyn Fn(i32)>,
    on_apply_scope: Rc<dyn Fn(DateScope)>,
}

impl ProfileView {
    pub fn new(
        parent: gtk4::Window,
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
        on_apply_scope: Rc<dyn Fn(DateScope)>,
    ) -> Rc<Self> {
        let sc = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
        content.set_margin_start(24);
        content.set_margin_end(24);
        content.set_margin_top(20);
        content.set_margin_bottom(28);
        let clamp = libadwaita::Clamp::builder()
            .maximum_size(crate::ui::theme::px(880, state.borrow().ui_scale))
            .tightening_threshold(560)
            .child(&content)
            .build();
        sc.set_child(Some(&clamp));
        Rc::new(Self {
            root: sc,
            clamp,
            content,
            parent,
            state,
            active_tab: Rc::new(RefCell::new("posts".into())),
            on_jump_day,
            on_apply_scope,
        })
    }

    pub fn apply_scale(&self, scale: f64) {
        self.clamp.set_maximum_size(crate::ui::theme::px(880, scale));
    }

    pub fn refresh(self: &Rc<Self>) {
        while let Some(c) = self.content.first_child() {
            self.content.remove(&c);
        }
        let (prof, years, thumbs, root_s, scope) = {
            let st = self.state.borrow();
            let Some(ref conn) = st.reader else { return };
            let as_of = st.date_scope.primary_day();
            (
                queries::reconstruct_profile(conn, as_of),
                queries::load_story_years(conn),
                st.thumbs.clone(),
                st.archive_root.to_string_lossy().to_string(),
                st.date_scope,
            )
        };
        let tm = !scope.is_all();
        let tm_day = scope.primary_day().unwrap_or(0);

        // Authentic IG Profile Header
        let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 28);
        hdr.add_css_class("ig-card");
        if tm {
            hdr.add_css_class("ig-card-tm");
        }
        if let Some(ref photo) = prof.profile_photo_abs {
            let pic = gtk4::Picture::new();
            pic.set_width_request(112);
            pic.set_height_request(112);
            pic.set_content_fit(gtk4::ContentFit::Cover);
            pic.set_can_shrink(true);
            pic.add_css_class("story-avatar-round");
            pic.set_overflow(gtk4::Overflow::Hidden);
            if let Some(ref tc) = thumbs {
                let pc = pic.clone();
                tc.request(photo, false, 240, move |tex| {
                    if let Some(t) = tex {
                        pc.set_paintable(Some(&t));
                    }
                });
            }
            hdr.append(&pic);
        } else {
            hdr.append(&make_avatar_monogram(&prof.username, 112));
        }

        let info = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        info.set_hexpand(true);
        let top_line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let handle = gtk4::Label::new(Some(&format!("@{}", prof.username)));
        handle.add_css_class("profile-handle");
        top_line.append(&handle);
        if prof.is_private {
            let priv_b = gtk4::Label::new(Some("🔒 Private"));
            priv_b.add_css_class("ig-pill");
            top_line.append(&priv_b);
        }
        if tm {
            let tm_b = gtk4::Label::new(Some(&format!("🕰 Snapshot: {}", day_int_to_pretty(tm_day))));
            tm_b.add_css_class("badge-amber");
            top_line.append(&tm_b);
        }
        info.append(&top_line);

        let stats_line = gtk4::Box::new(gtk4::Orientation::Horizontal, 22);
        for (n, lbl) in [
            (prof.posts_count, "posts"),
            (prof.archived_count, "archived"),
            (prof.followers_count, "followers"),
            (prof.following_count, "following"),
            (prof.stories_count, "stories"),
        ] {
            let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
            let nl = gtk4::Label::new(Some(&format_compact(n)));
            nl.add_css_class("profile-stat-num");
            let ll = gtk4::Label::new(Some(lbl));
            ll.add_css_class("ig-dim");
            b.append(&nl);
            b.append(&ll);
            stats_line.append(&b);
        }
        info.append(&stats_line);

        if !prof.name.is_empty() {
            let nm = gtk4::Label::new(Some(&prof.name));
            nm.set_xalign(0.0);
            nm.add_css_class("heading");
            info.append(&nm);
        }
        if !prof.bio.is_empty() {
            let bio = gtk4::Label::new(Some(&prof.bio));
            bio.set_xalign(0.0);
            bio.set_wrap(true);
            bio.set_selectable(true);
            info.append(&bio);
        }
        if !prof.bio_link.is_empty() {
            let lk = gtk4::Label::new(Some(&prof.bio_link));
            lk.set_xalign(0.0);
            lk.add_css_class("ig-subtitle");
            info.append(&lk);
        }
        hdr.append(&info);
        self.content.append(&hdr);

        // Year Highlight Rings!
        if !years.is_empty() {
            let hl_sc = gtk4::ScrolledWindow::builder()
                .vscrollbar_policy(gtk4::PolicyType::Never)
                .build();
            let hl_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
            hl_sc.set_child(Some(&hl_row));
            for (yr, cnt) in years {
                let b = gtk4::Button::new();
                b.add_css_class("story-ring-btn");
                let v = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                let ro = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                ro.add_css_class("story-ring-outer");
                let ri = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                ri.add_css_class("story-ring-inner");
                let yr_short = format!("'{}", &yr.to_string()[2..]);
                let yr_badge = gtk4::Label::new(Some(&yr_short));
                yr_badge.set_width_request(56);
                yr_badge.set_height_request(56);
                yr_badge.set_halign(gtk4::Align::Center);
                yr_badge.set_valign(gtk4::Align::Center);
                yr_badge.add_css_class("avatar-circle");
                yr_badge.add_css_class(&format!("av-c{}", crate::ui::theme::avatar_color_index(&yr_short)));
                yr_badge.add_css_class("av-sz-md");
                ri.append(&yr_badge);
                ro.append(&ri);
                let lbl = gtk4::Label::new(Some(&format!("{yr} ({cnt})")));
                lbl.add_css_class("story-ring-label");
                v.append(&ro);
                v.append(&lbl);
                b.set_child(Some(&v));

                let st_c = self.state.clone();
                let par = self.parent.clone();
                let jd = self.on_jump_day.clone();
                let rs = root_s.clone();
                b.connect_clicked(move |_| {
                    let yr_stories = st_c
                        .borrow()
                        .reader
                        .as_ref()
                        .map(|c| queries::load_stories(c, &rs, None, None, Some(yr), 200, 0))
                        .unwrap_or_default();
                    show_story_viewer(&par, st_c.clone(), yr_stories, 0, jd.clone());
                });
                hl_row.append(&b);
            }
            self.content.append(&hl_sc);
        }

        // IG Profile Tabs
        let tabs = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        tabs.set_halign(gtk4::Align::Center);
        let cur_tab = self.active_tab.borrow().clone();
        for (k, lbl) in [
            ("posts", "Posts"),
            ("archived", "Archived"),
            ("calendar", "Archive Calendar"),
            ("saved", "Saved"),
            ("other", "Other / Drafts"),
            ("reposts", "Reposts"),
            ("stories", "Stories Grid"),
            ("history", "Profile History"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if cur_tab == k {
                b.add_css_class("chip-active");
            }
            let sc = self.clone();
            let ks = k.to_string();
            b.connect_clicked(move |_| {
                *sc.active_tab.borrow_mut() = ks.clone();
                sc.refresh();
            });
            tabs.append(&b);
        }
        self.content.append(&tabs);

        match cur_tab.as_str() {
            "calendar" => {
                let cal = crate::ui::archive_calendar::build_archive_calendar_widget(
                    self.state.clone(),
                    self.on_apply_scope.clone(),
                    false,
                );
                self.content.append(&cal);
            }
            "saved" => {
                let (saved, _) = self
                    .state
                    .borrow()
                    .reader
                    .as_ref()
                    .map(|c| {
                        queries::load_activity_scoped(
                            c,
                            &root_s,
                            &["saved_post", "saved_collection", "saved_music"],
                            "",
                            scope,
                            None,
                            100,
                            0,
                        )
                    })
                    .unwrap_or_default();
                for s in saved {
                    let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                    card.add_css_class("ig-card");
                    let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                    info.set_hexpand(true);
                    let hd = gtk4::Label::new(Some(&format!(
                        "{} · {}",
                        if s.actor.is_empty() { "Saved" } else { &s.actor },
                        format_ts(s.ts_sec)
                    )));
                    hd.set_xalign(0.0);
                    hd.add_css_class("heading");
                    let b = gtk4::Label::new(Some(&s.body));
                    b.set_xalign(0.0);
                    b.set_wrap(true);
                    b.set_lines(3);
                    b.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    b.add_css_class("ig-subtitle");
                    info.append(&hd);
                    info.append(&b);
                    card.append(&info);
                    if !s.url.is_empty() {
                        let ub = gtk4::Button::with_label("↗");
                        ub.add_css_class("ig-secondary-btn");
                        let u = s.url.clone();
                        ub.connect_clicked(move |_| crate::media::open_url(&u));
                        card.append(&ub);
                    }
                    self.content.append(&card);
                }
            }
            "history" => {
                let changes = self
                    .state
                    .borrow()
                    .reader
                    .as_ref()
                    .map(queries::load_profile_changes)
                    .unwrap_or_default();
                for ch in changes {
                    let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                    card.add_css_class("ig-card");
                    let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                    info.set_hexpand(true);
                    let hd = gtk4::Label::new(Some(&format!("{} · {}", ch.field, format_ts(ch.ts_sec))));
                    hd.set_xalign(0.0);
                    hd.add_css_class("heading");
                    let d = gtk4::Label::new(Some(&format!("“{}”  →  “{}”", ch.old_val, ch.new_val)));
                    d.set_xalign(0.0);
                    d.set_wrap(true);
                    d.set_selectable(true);
                    d.add_css_class("ig-subtitle");
                    info.append(&hd);
                    info.append(&d);
                    card.append(&info);
                    if ch.day_int > 0 {
                        let tb = gtk4::Button::with_label("🕰");
                        tb.add_css_class("ig-secondary-btn");
                        let jd = self.on_jump_day.clone();
                        let di = ch.day_int;
                        tb.connect_clicked(move |_| jd(di));
                        card.append(&tb);
                    }
                    self.content.append(&card);
                }
            }
            "stories" => {
                let stories = self
                    .state
                    .borrow()
                    .reader
                    .as_ref()
                    .map(|c| queries::load_stories_scoped(c, &root_s, scope, None, 120, 0))
                    .unwrap_or_default();
                let stories_rc = Rc::new(stories);
                let grid = gtk4::FlowBox::new();
                grid.set_selection_mode(gtk4::SelectionMode::None);
                grid.set_max_children_per_line(4);
                grid.set_column_spacing(6);
                grid.set_row_spacing(6);
                for (i, s) in stories_rc.iter().enumerate() {
                    let ov = gtk4::Overlay::new();
                    ov.add_css_class("media-tile");
                    ov.set_overflow(gtk4::Overflow::Hidden);
                    let pic = gtk4::Picture::new();
                    pic.set_width_request(196);
                    pic.set_height_request(260);
                    pic.set_can_shrink(true);
                    pic.set_content_fit(gtk4::ContentFit::Cover);
                    if let Some(ref tc) = thumbs {
                        let pc = pic.clone();
                        tc.request(&s.abs_path, s.media_kind == "video", 260, move |tex| {
                            if let Some(t) = tex {
                                pc.set_paintable(Some(&t));
                            }
                        });
                    }
                    ov.set_child(Some(&pic));
                    let b = gtk4::Label::new(Some(&format!("{} · ❤️ {}", day_int_to_string(s.day_int), s.reactions_count)));
                    b.add_css_class("media-badge");
                    b.set_halign(gtk4::Align::Start);
                    b.set_valign(gtk4::Align::End);
                    b.set_margin_bottom(6);
                    b.set_margin_start(6);
                    ov.add_overlay(&b);

                    let clk = gtk4::GestureClick::new();
                    let par = self.parent.clone();
                    let st_c = self.state.clone();
                    let sc = stories_rc.clone();
                    let jd = self.on_jump_day.clone();
                    clk.connect_released(move |_, _, _, _| {
                        show_story_viewer(&par, st_c.clone(), (*sc).clone(), i, jd.clone());
                    });
                    ov.add_controller(clk);
                    grid.insert(&ov, -1);
                }
                self.content.append(&grid);
            }
            kind => {
                let kind_filter: &[&str] = match kind {
                    "archived" => &["archived_post"],
                    "other" => &["other_content"],
                    "reposts" => &["repost"],
                    _ => &["post"],
                };
                let posts = self
                    .state
                    .borrow()
                    .reader
                    .as_ref()
                    .map(|c| queries::load_posts_scoped(c, &root_s, kind_filter, scope, 120, 0))
                    .unwrap_or_default();
                let grid = gtk4::FlowBox::new();
                grid.set_selection_mode(gtk4::SelectionMode::None);
                grid.set_max_children_per_line(3);
                grid.set_column_spacing(6);
                grid.set_row_spacing(6);
                for p in posts {
                    let ov = gtk4::Overlay::new();
                    ov.add_css_class("media-tile");
                    ov.set_overflow(gtk4::Overflow::Hidden);
                    let pic = gtk4::Picture::new();
                    pic.set_width_request(264);
                    pic.set_height_request(264);
                    pic.set_can_shrink(true);
                    pic.set_content_fit(gtk4::ContentFit::Cover);
                    if let Some(ref mp) = p.primary_media_path
                        && let Some(ref tc) = thumbs
                    {
                        let pc = pic.clone();
                        let is_vid = p.primary_media_kind.as_deref() == Some("video") || mp.ends_with(".mp4");
                        tc.request(mp, is_vid, 320, move |tex| {
                            if let Some(t) = tex {
                                pc.set_paintable(Some(&t));
                            }
                        });
                    }
                    ov.set_child(Some(&pic));
                    let lbl = if !p.title.is_empty() {
                        p.title.clone()
                    } else if !p.caption.is_empty() {
                        p.caption.chars().take(28).collect()
                    } else {
                        day_int_to_string(p.day_int)
                    };
                    let b = gtk4::Label::new(Some(&lbl));
                    b.add_css_class("media-badge");
                    b.set_halign(gtk4::Align::Start);
                    b.set_valign(gtk4::Align::End);
                    b.set_margin_bottom(6);
                    b.set_margin_start(6);
                    b.set_max_width_chars(24);
                    b.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    ov.add_overlay(&b);

                    let clk = gtk4::GestureClick::new();
                    let par = self.parent.clone();
                    let st_c = self.state.clone();
                    let jd = self.on_jump_day.clone();
                    clk.connect_released(move |_, _, _, _| {
                        let mp = p.primary_media_path.clone().unwrap_or_default();
                        let is_vid = p.primary_media_kind.as_deref() == Some("video") || mp.ends_with(".mp4");
                        show_lightbox(
                            &par,
                            st_c.clone(),
                            LightboxItem {
                                abs_path: mp.clone(),
                                media_kind: if is_vid { "video".into() } else { "image".into() },
                                title: if p.title.is_empty() { "Post".into() } else { p.title.clone() },
                                subtitle: format_ts(p.ts_sec),
                                caption: p.caption.clone(),
                                meta_lines: vec![
                                    ("Type".into(), p.post_kind.clone()),
                                    ("Date".into(), format_ts(p.ts_sec)),
                                    ("Hashtags".into(), p.hashtags.clone()),
                                    ("File".into(), mp),
                                ],
                                day_int: p.day_int,
                                entity_type: "post".into(),
                                entity_id: p.id,
                                is_bookmarked: p.is_bookmarked,
                                external_url: p.url.clone(),
                            },
                            jd.clone(),
                        );
                    });
                    ov.add_controller(clk);
                    grid.insert(&ov, -1);
                }
                self.content.append(&grid);
            }
        }
    }
}
