use crate::db::queries;
use crate::models::*;
use crate::ui::AppState;
use crate::ui::overlays::{LightboxItem, show_lightbox, show_story_viewer};
use crate::ui::theme::make_avatar_monogram;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub struct FeedView {
    pub root: gtk4::ScrolledWindow,
    clamp: libadwaita::Clamp,
    content: gtk4::Box,
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    on_jump_day: Rc<dyn Fn(i32)>,
    on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
    on_apply_scope: Rc<dyn Fn(DateScope)>,
}

impl FeedView {
    pub fn new(
        parent: gtk4::Window,
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
        on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
        on_apply_scope: Rc<dyn Fn(DateScope)>,
    ) -> Self {
        let scroll = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
        outer.set_margin_start(20);
        outer.set_margin_end(20);
        outer.set_margin_top(16);
        outer.set_margin_bottom(28);
        let clamp = libadwaita::Clamp::builder()
            .maximum_size(crate::ui::theme::px(780, state.borrow().ui_scale))
            .tightening_threshold(520)
            .child(&outer)
            .build();
        scroll.set_child(Some(&clamp));

        Self {
            root: scroll,
            clamp,
            content: outer,
            parent,
            state,
            on_jump_day,
            on_open_thread,
            on_apply_scope,
        }
    }

    pub fn apply_scale(&self, scale: f64) {
        self.clamp.set_maximum_size(crate::ui::theme::px(780, scale));
    }

    pub fn refresh(&self) {
        while let Some(ch) = self.content.first_child() {
            self.content.remove(&ch);
        }
        let (scope, root_s, thumbs, turbo) = {
            let st = self.state.borrow();
            (
                st.date_scope,
                st.archive_root.to_string_lossy().to_string(),
                st.thumbs.clone(),
                st.turbo_mode,
            )
        };

        match scope {
            DateScope::SingleDay(d) => self.render_time_machine_home(d, false, &root_s, thumbs),
            DateScope::AsOf(d) => self.render_time_machine_home(d, true, &root_s, thumbs),
            DateScope::Range { .. } => self.render_interval_home(scope, &root_s, thumbs),
            DateScope::AllHistory => self.render_turbo_home(&root_s, thumbs, turbo),
        }
    }

    fn render_interval_home(
        &self,
        scope: DateScope,
        root_s: &str,
        thumbs: Option<crate::media::ThumbCache>,
    ) {
        let (sum, stories, posts, threads) = {
            let st = self.state.borrow();
            let Some(ref conn) = st.reader else { return };
            (
                queries::load_scope_summary(conn, scope),
                queries::load_stories_scoped(conn, root_s, scope, None, 32, 0),
                queries::load_posts_scoped(
                    conn,
                    root_s,
                    &["post", "archived_post", "other_content", "repost"],
                    scope,
                    40,
                    0,
                ),
                queries::load_threads_scoped(conn, None, "", true, false, false, false, scope, 10),
            )
        };

        let banner = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        banner.add_css_class("ig-card");
        let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        info.set_hexpand(true);
        let t = gtk4::Label::new(Some(&format!("Archive Interval · {}", scope.label())));
        t.add_css_class("ig-view-title");
        t.set_xalign(0.0);
        let s = gtk4::Label::new(Some(&format!(
            "{} msgs · {} stories · {} posts · {} comments · {} saved",
            format_compact(sum.msgs_sent + sum.msgs_recv),
            sum.stories,
            sum.posts + sum.archived_posts,
            sum.comments,
            sum.saved
        )));
        s.add_css_class("ig-subtitle");
        s.set_xalign(0.0);
        info.append(&t);
        info.append(&s);
        banner.append(&info);
        let reset = gtk4::Button::with_label("Full History");
        reset.add_css_class("ig-secondary-btn");
        let ap = self.on_apply_scope.clone();
        reset.connect_clicked(move |_| ap(DateScope::AllHistory));
        banner.append(&reset);
        self.content.append(&banner);

        self.render_story_ring_strip(stories, false, thumbs.clone(), &format!("Stories in {}", scope.label()));

        if !threads.is_empty() {
            let th_hdr = gtk4::Label::new(Some("Top Conversations in Interval"));
            th_hdr.add_css_class("heading");
            th_hdr.set_xalign(0.0);
            self.content.append(&th_hdr);
            let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            card.add_css_class("ig-card");
            for t in threads {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                row.append(&make_avatar_monogram(&t.title, 32));
                let nm = gtk4::Label::new(Some(&t.title));
                nm.set_xalign(0.0);
                nm.set_hexpand(true);
                let cnt = gtk4::Label::new(Some(&format!("{} msgs", format_compact(t.message_count))));
                cnt.add_css_class("ig-pill");
                let ob = gtk4::Button::with_label("Open");
                ob.add_css_class("ig-secondary-btn");
                let ot = self.on_open_thread.clone();
                let tid = t.id;
                ob.connect_clicked(move |_| ot(tid, None));
                row.append(&nm);
                row.append(&cnt);
                row.append(&ob);
                card.append(&row);
            }
            self.content.append(&card);
        }

        if !posts.is_empty() {
            let ph = gtk4::Label::new(Some(&format!("Posts in Interval ({})", posts.len())));
            ph.add_css_class("heading");
            ph.set_xalign(0.0);
            self.content.append(&ph);
            for p in &posts {
                self.append_post_card(p, thumbs.clone());
            }
        }
    }

    fn render_story_ring_strip(
        &self,
        stories: Vec<StoryItem>,
        is_tm: bool,
        thumbs: Option<crate::media::ThumbCache>,
        title_text: &str,
    ) {
        if stories.is_empty() {
            return;
        }
        let header = gtk4::Label::new(Some(title_text));
        header.add_css_class("ig-subtitle");
        header.set_xalign(0.0);
        self.content.append(&header);

        let sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .build();
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        sc.set_child(Some(&row));

        let stories_rc = Rc::new(stories);
        for (i, s) in stories_rc.iter().take(24).enumerate() {
            let btn = gtk4::Button::new();
            btn.add_css_class("story-ring-btn");
            let v = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            v.set_halign(gtk4::Align::Center);

            let ring_outer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            ring_outer.add_css_class(if is_tm { "story-ring-tm" } else { "story-ring-outer" });
            let ring_inner = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            ring_inner.add_css_class("story-ring-inner");
            let ring_sz = crate::ui::theme::px(58, self.state.borrow().ui_scale);
            let pic = gtk4::Picture::new();
            pic.set_width_request(ring_sz);
            pic.set_height_request(ring_sz);
            pic.set_content_fit(gtk4::ContentFit::Cover);
            pic.set_can_shrink(true);
            pic.add_css_class("story-avatar-round");
            pic.set_overflow(gtk4::Overflow::Hidden);
            ring_inner.set_overflow(gtk4::Overflow::Hidden);
            ring_inner.append(&pic);
            ring_outer.append(&ring_inner);

            if let Some(ref tc) = thumbs {
                let pc = pic.clone();
                tc.request(&s.abs_path, s.media_kind == "video", 140, move |tex| {
                    if let Some(t) = tex {
                        pc.set_paintable(Some(&t));
                    }
                });
            }

            let short = if is_tm {
                format_ts_time(s.ts_sec)
            } else {
                let d = day_int_to_pretty(s.day_int);
                d.split(',').next().unwrap_or(&d).to_string()
            };
            let lbl = gtk4::Label::new(Some(&short));
            lbl.add_css_class("story-ring-label");
            lbl.set_max_width_chars(12);
            lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);

            v.append(&ring_outer);
            v.append(&lbl);
            btn.set_child(Some(&v));

            let parent_c = self.parent.clone();
            let st_c = self.state.clone();
            let list_c = stories_rc.clone();
            let jd_c = self.on_jump_day.clone();
            btn.connect_clicked(move |_| {
                show_story_viewer(&parent_c, st_c.clone(), (*list_c).clone(), i, jd_c.clone());
            });
            row.append(&btn);
        }
        self.content.append(&sc);
    }

    fn render_time_machine_home(
        &self,
        day_int: i32,
        cumulative: bool,
        root_s: &str,
        thumbs: Option<crate::media::ThumbCache>,
    ) {
        let snap = {
            let st = self.state.borrow();
            let Some(ref conn) = st.reader else { return };
            queries::build_time_machine_snapshot(conn, root_s, day_int, cumulative)
        };

        // Reconstructed Profile Banner ("Your Instagram on this day!")
        let prof_card = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
        prof_card.add_css_class("ig-card");
        prof_card.add_css_class("ig-card-tm");
        let av_sz = crate::ui::theme::px(60, self.state.borrow().ui_scale);
        let av = make_avatar_monogram(&snap.profile.username, av_sz);
        if let Some(ref photo) = snap.profile.profile_photo_abs {
            let p_pic = gtk4::Picture::new();
            p_pic.set_width_request(av_sz);
            p_pic.set_height_request(av_sz);
            p_pic.set_content_fit(gtk4::ContentFit::Cover);
            p_pic.set_can_shrink(true);
            p_pic.add_css_class("story-avatar-round");
            p_pic.set_overflow(gtk4::Overflow::Hidden);
            if let Some(ref tc) = thumbs {
                let pc = p_pic.clone();
                tc.request(photo, false, 160, move |t| {
                    if let Some(tx) = t {
                        pc.set_paintable(Some(&tx));
                    }
                });
            }
            prof_card.append(&p_pic);
        } else {
            prof_card.append(&av);
        }

        let pinfo = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        pinfo.set_hexpand(true);
        let headline = gtk4::Label::new(Some(&format!(
            "🕰 {} — @{}",
            day_int_to_pretty(day_int),
            snap.profile.username
        )));
        headline.add_css_class("ig-view-title");
        headline.set_xalign(0.0);
        let sub_name = gtk4::Label::new(Some(&format!(
            "{}  ·  {} posts · {} archived · {} followers · {} following",
            snap.profile.name,
            snap.profile.posts_count,
            snap.profile.archived_count,
            snap.profile.followers_count,
            snap.profile.following_count
        )));
        sub_name.add_css_class("ig-subtitle");
        sub_name.set_xalign(0.0);
        pinfo.append(&headline);
        pinfo.append(&sub_name);
        if !snap.profile.bio.is_empty() {
            let bio = gtk4::Label::new(Some(&format!("“{}”", snap.profile.bio)));
            bio.set_xalign(0.0);
            bio.set_wrap(true);
            bio.add_css_class("ig-dim");
            pinfo.append(&bio);
        }
        for ch in &snap.profile.changes_on_day {
            let badge = gtk4::Label::new(Some(&format!(
                "✨ Changed {} on this day: “{}” → “{}”",
                ch.field, ch.old_val, ch.new_val
            )));
            badge.add_css_class("badge-amber");
            badge.set_xalign(0.0);
            badge.set_wrap(true);
            pinfo.append(&badge);
        }
        prof_card.append(&pinfo);
        self.content.append(&prof_card);

        // Quick Daily Metric Pills
        let metrics = gtk4::FlowBox::new();
        metrics.set_selection_mode(gtk4::SelectionMode::None);
        metrics.set_column_spacing(8);
        metrics.set_row_spacing(8);
        metrics.set_max_children_per_line(6);
        for (lbl, val) in [
            ("Messages", snap.stats.msgs_sent + snap.stats.msgs_recv),
            ("Threads", snap.stats.active_threads),
            ("Stories", snap.stats.stories),
            ("Posts", snap.stats.posts + snap.stats.archived_posts),
            ("Comments", snap.stats.comments),
            ("Saved", snap.stats.saved),
            ("Story Likes", snap.stats.story_likes),
            ("Interactions", snap.stats.story_interactions),
            ("Logins", snap.stats.logins),
            ("Searches", snap.stats.searches),
        ] {
            if val == 0 && !matches!(lbl, "Messages" | "Stories" | "Posts") {
                continue;
            }
            let c = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
            c.add_css_class("ig-stat-card");
            let v = gtk4::Label::new(Some(&format_compact(val)));
            v.add_css_class("ig-stat-val");
            v.set_xalign(0.0);
            let l = gtk4::Label::new(Some(lbl));
            l.add_css_class("ig-stat-lbl");
            l.set_xalign(0.0);
            c.append(&v);
            c.append(&l);
            metrics.insert(&c, -1);
        }
        self.content.append(&metrics);

        // Story Rings for that day!
        let story_hdr = if cumulative {
            format!("Active & Recent Stories up to {}", day_int_to_pretty(day_int))
        } else {
            format!("Stories Posted on {} ({})", day_int_to_pretty(day_int), snap.stories_24h.len())
        };
        let had_stories = !snap.stories_24h.is_empty();
        self.render_story_ring_strip(snap.stories_24h, true, thumbs.clone(), &story_hdr);

        // Active DM Conversations that day
        if !snap.threads.is_empty() {
            let th_hdr = gtk4::Label::new(Some(&format!(
                "{} ({})",
                if cumulative { "Conversations As Of This Day" } else { "People You Talked To That Day" },
                snap.threads.len()
            )));
            th_hdr.add_css_class("heading");
            th_hdr.set_xalign(0.0);
            self.content.append(&th_hdr);

            let th_card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            th_card.add_css_class("ig-card");
            for t in snap.threads.iter().take(10) {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                row.append(&make_avatar_monogram(&t.title, 34));
                let mid = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
                mid.set_hexpand(true);
                let nm = gtk4::Label::new(Some(&t.title));
                nm.set_xalign(0.0);
                nm.add_css_class("heading");
                let pv = gtk4::Label::new(Some(&t.last_preview));
                pv.set_xalign(0.0);
                pv.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                pv.add_css_class("ig-subtitle");
                mid.append(&nm);
                mid.append(&pv);
                row.append(&mid);

                let cnt = gtk4::Label::new(Some(&format!("{} msgs", format_compact(t.message_count))));
                cnt.add_css_class("ig-pill");
                row.append(&cnt);

                let open_b = gtk4::Button::with_label("Open");
                open_b.add_css_class("ig-secondary-btn");
                let ot = self.on_open_thread.clone();
                let tid = t.id;
                open_b.connect_clicked(move |_| ot(tid, Some(day_int)));
                row.append(&open_b);
                th_card.append(&row);
            }
            self.content.append(&th_card);
        }

        // Posts
        if !snap.posts.is_empty() {
            let p_hdr = gtk4::Label::new(Some(&format!(
                "{} ({})",
                if cumulative { "Feed Posts Up To This Day" } else { "Posts Published On This Day" },
                snap.posts.len()
            )));
            p_hdr.add_css_class("heading");
            p_hdr.set_xalign(0.0);
            self.content.append(&p_hdr);
            for p in &snap.posts {
                self.append_post_card(p, thumbs.clone());
            }
        }

        // Highlights (comments, saved, story likes, polls, quizzes)
        if !snap.highlights.is_empty() {
            let h_hdr = gtk4::Label::new(Some(&format!(
                "Activity On This Day ({})",
                snap.highlights.len()
            )));
            h_hdr.add_css_class("heading");
            h_hdr.set_xalign(0.0);
            self.content.append(&h_hdr);
            let h_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            h_card.add_css_class("ig-card");
            for a in snap.highlights.iter().take(25) {
                let r = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let time_l = gtk4::Label::new(Some(&format_ts_time(a.ts_sec)));
                time_l.add_css_class("ig-muted");
                time_l.set_width_chars(6);
                let badge = gtk4::Label::new(Some(&a.kind.replace('_', " ")));
                badge.add_css_class("badge-post");
                let txt = gtk4::Label::new(Some(&format!(
                    "{}{}",
                    if a.actor.is_empty() { String::new() } else { format!("@{} — ", a.actor) },
                    if !a.body.is_empty() { &a.body } else { &a.title }
                )));
                txt.set_xalign(0.0);
                txt.set_wrap(true);
                txt.set_hexpand(true);
                r.append(&time_l);
                r.append(&badge);
                r.append(&txt);
                h_card.append(&r);
            }
            self.content.append(&h_card);
        }

        // Follows, Logins & Searches
        if !snap.follows_gained.is_empty() || !snap.following_added.is_empty() || !snap.logins.is_empty() || !snap.searches.is_empty() {
            let c_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            c_card.add_css_class("ig-card");
            let ct = gtk4::Label::new(Some("Connections, Searches & Logins"));
            ct.add_css_class("heading");
            ct.set_xalign(0.0);
            c_card.append(&ct);
            if !snap.follows_gained.is_empty() {
                let users: Vec<String> = snap.follows_gained.iter().map(|c| format!("@{}", c.username)).collect();
                let l = gtk4::Label::new(Some(&format!("New followers: {}", users.join(", "))));
                l.set_xalign(0.0);
                l.set_wrap(true);
                c_card.append(&l);
            }
            if !snap.following_added.is_empty() {
                let users: Vec<String> = snap.following_added.iter().map(|c| format!("@{}", c.username)).collect();
                let l = gtk4::Label::new(Some(&format!("You followed: {}", users.join(", "))));
                l.set_xalign(0.0);
                l.set_wrap(true);
                c_card.append(&l);
            }
            for s in snap.searches.iter().take(10) {
                let l = gtk4::Label::new(Some(&format!("🔍 {} {} {}", format_ts_time(s.ts_sec), s.actor, s.body)));
                l.add_css_class("ig-subtitle");
                l.set_xalign(0.0);
                l.set_wrap(true);
                c_card.append(&l);
            }
            for lg in snap.logins.iter().take(8) {
                let l = gtk4::Label::new(Some(&format!("🔐 {} {} — {}", format_ts_time(lg.ts_sec), lg.kind, lg.body)));
                l.add_css_class("ig-muted");
                l.set_xalign(0.0);
                l.set_wrap(true);
                c_card.append(&l);
            }
            self.content.append(&c_card);
        }

        // "On This Day" in other years!
        if !snap.other_years_same_md.is_empty() {
            let otd_hdr = gtk4::Label::new(Some("On This Day In Other Years"));
            otd_hdr.add_css_class("heading");
            otd_hdr.set_xalign(0.0);
            self.content.append(&otd_hdr);
            let fbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            for (yr, ds) in &snap.other_years_same_md {
                let b = gtk4::Button::with_label(&format!(
                    "{yr} · {} msgs · {} stories",
                    ds.msgs_sent + ds.msgs_recv,
                    ds.stories
                ));
                b.add_css_class("ig-secondary-btn");
                let jd = self.on_jump_day.clone();
                let target = ds.day_int;
                b.connect_clicked(move |_| jd(target));
                fbox.append(&b);
            }
            self.content.append(&fbox);
        }

        if snap.stats.total_events == 0 && snap.posts.is_empty() && !had_stories {
            let empty = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            empty.add_css_class("ig-card");
            let l = gtk4::Label::new(Some("Quiet day — no recorded Instagram activity on this exact date."));
            l.add_css_class("ig-subtitle");
            let hint = gtk4::Label::new(Some("Use ◀ Prev Active / Next Active ▶ or toggle “As Of Day” in the Time Machine bar above."));
            hint.add_css_class("ig-muted");
            empty.append(&l);
            empty.append(&hint);
            self.content.append(&empty);
        }
    }

    fn render_turbo_home(
        &self,
        root_s: &str,
        thumbs: Option<crate::media::ThumbCache>,
        turbo: bool,
    ) {
        let (stories, posts, counts) = {
            let st = self.state.borrow();
            let Some(ref conn) = st.reader else { return };
            (
                queries::load_stories(conn, root_s, None, None, None, 24, 0),
                queries::load_posts(
                    conn,
                    root_s,
                    &["post", "archived_post", "other_content", "repost"],
                    None,
                    None,
                    30,
                    0,
                ),
                st.counts.clone(),
            )
        };

        // Top compact banner
        let hero = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        hero.add_css_class("ig-card");
        let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        info.set_hexpand(true);
        let (y0, y1) = {
            let st = self.state.borrow();
            (st.meta.first_day_int / 10000, st.meta.last_day_int / 10000)
        };
        let t = gtk4::Label::new(Some(&format!(
            "Full History ({y0}–{y1}) · {} msgs · {} stories · {} media{}",
            format_compact(counts.messages),
            format_compact(counts.stories),
            format_compact(counts.media_total),
            if turbo { " · Turbo" } else { "" }
        )));
        t.set_xalign(0.0);
        t.add_css_class("heading");
        let s = gtk4::Label::new(Some("Browse everything by default, or use the top-right Archive Calendar to pick any day or date interval."));
        s.set_xalign(0.0);
        s.add_css_class("ig-subtitle");
        info.append(&t);
        info.append(&s);
        hero.append(&info);

        let rand_btn = gtk4::Button::with_label("Random Day");
        rand_btn.add_css_class("ig-primary-btn");
        let st_r = self.state.clone();
        let jd_r = self.on_jump_day.clone();
        rand_btn.connect_clicked(move |_| {
            let day = st_r
                .borrow()
                .reader
                .as_ref()
                .and_then(|c| queries::random_active_day(c, 50));
            if let Some(d) = day {
                jd_r(d);
            }
        });
        hero.append(&rand_btn);
        self.content.append(&hero);

        self.render_story_ring_strip(stories, false, thumbs.clone(), "Recent Stories Archive");

        let feed_lbl = gtk4::Label::new(Some(&format!(
            "Posts, Archived & Reposts ({} shown)",
            posts.len()
        )));
        feed_lbl.add_css_class("heading");
        feed_lbl.set_xalign(0.0);
        self.content.append(&feed_lbl);

        for p in &posts {
            self.append_post_card(p, thumbs.clone());
        }
    }

    fn append_post_card(&self, p: &PostItem, thumbs: Option<crate::media::ThumbCache>) {
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        card.add_css_class("ig-post-card");

        // Header
        let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        hdr.set_margin_start(14);
        hdr.set_margin_end(14);
        hdr.set_margin_top(10);
        hdr.set_margin_bottom(10);
        let owner = if !p.owner_username.is_empty() {
            p.owner_username.clone()
        } else {
            self.state.borrow().meta.owner_username.clone()
        };
        hdr.append(&make_avatar_monogram(&owner, crate::ui::theme::px(32, self.state.borrow().ui_scale)));
        let htxt = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
        htxt.set_hexpand(true);
        let u_lbl = gtk4::Label::new(Some(&format!("@{owner}")));
        u_lbl.set_xalign(0.0);
        u_lbl.add_css_class("heading");
        let dt_lbl = gtk4::Label::new(Some(&format_ts(p.ts_sec)));
        dt_lbl.set_xalign(0.0);
        dt_lbl.add_css_class("ig-muted");
        htxt.append(&u_lbl);
        htxt.append(&dt_lbl);
        hdr.append(&htxt);

        let badge = gtk4::Label::new(Some(match p.post_kind.as_str() {
            "archived_post" => "Archived",
            "repost" => "Repost",
            "other_content" => "Content",
            _ if p.is_draft => "Draft",
            _ => "Post",
        }));
        badge.add_css_class(match p.post_kind.as_str() {
            "archived_post" => "badge-archived",
            "repost" => "badge-amber",
            _ => "badge-post",
        });
        hdr.append(&badge);

        if p.day_int > 0 {
            let tm_b = gtk4::Button::with_label("🕰");
            tm_b.add_css_class("ig-secondary-btn");
            tm_b.set_tooltip_text(Some(&format!("Jump to {}", day_int_to_pretty(p.day_int))));
            let jd = self.on_jump_day.clone();
            let d = p.day_int;
            tm_b.connect_clicked(move |_| jd(d));
            hdr.append(&tm_b);
        }
        card.append(&hdr);

        // Media preview
        if let Some(ref mp) = p.primary_media_path {
            let is_vid = p.primary_media_kind.as_deref() == Some("video") || mp.ends_with(".mp4");
            let overlay = gtk4::Overlay::new();
            let pic = gtk4::Picture::new();
            pic.set_height_request(360);
            pic.set_hexpand(true);
            pic.set_can_shrink(true);
            pic.set_content_fit(gtk4::ContentFit::Cover);
            if let Some(ref tc) = thumbs {
                let pc = pic.clone();
                tc.request(mp, is_vid, 640, move |tex| {
                    if let Some(t) = tex {
                        pc.set_paintable(Some(&t));
                    }
                });
            }
            overlay.set_child(Some(&pic));
            if is_vid {
                let vb = gtk4::Label::new(Some("▶ VIDEO"));
                vb.add_css_class("media-badge");
                vb.set_halign(gtk4::Align::End);
                vb.set_valign(gtk4::Align::Start);
                vb.set_margin_top(10);
                vb.set_margin_end(10);
                overlay.add_overlay(&vb);
            }
            let click = gtk4::GestureClick::new();
            let par = self.parent.clone();
            let st_c = self.state.clone();
            let post_c = p.clone();
            let mp_c = mp.clone();
            let jd_c = self.on_jump_day.clone();
            click.connect_released(move |_, _, _, _| {
                let item = LightboxItem {
                    abs_path: mp_c.clone(),
                    media_kind: if is_vid { "video".into() } else { "image".into() },
                    title: if post_c.title.is_empty() { "Post".into() } else { post_c.title.clone() },
                    subtitle: format!("{} · {}", post_c.post_kind, format_ts(post_c.ts_sec)),
                    caption: post_c.caption.clone(),
                    meta_lines: vec![
                        ("Date".into(), format_ts(post_c.ts_sec)),
                        ("Hashtags".into(), post_c.hashtags.clone()),
                        ("Place".into(), post_c.place.clone()),
                        ("Subtitles".into(), post_c.subtitles_path.clone()),
                        ("File".into(), mp_c.clone()),
                    ],
                    day_int: post_c.day_int,
                    entity_type: "post".into(),
                    entity_id: post_c.id,
                    is_bookmarked: post_c.is_bookmarked,
                    external_url: post_c.url.clone(),
                };
                show_lightbox(&par, st_c.clone(), item, jd_c.clone());
            });
            overlay.add_controller(click);
            card.append(&overlay);
        }

        // Caption & Footer
        let foot = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        foot.set_margin_start(14);
        foot.set_margin_end(14);
        foot.set_margin_top(10);
        foot.set_margin_bottom(12);
        if !p.title.is_empty() && !matches!(p.title.as_str(), "Media" | "Owner" | "Hashtags" | "User Information") {
            let tl = gtk4::Label::new(Some(&p.title));
            tl.set_xalign(0.0);
            tl.set_wrap(true);
            tl.add_css_class("heading");
            foot.append(&tl);
        }
        if !p.caption.is_empty() {
            let cl = gtk4::Label::new(Some(&p.caption));
            cl.set_xalign(0.0);
            cl.set_wrap(true);
            cl.set_selectable(true);
            cl.set_lines(6);
            cl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            foot.append(&cl);
        }
        let act_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let bm = gtk4::Button::with_label(if p.is_bookmarked { "★ Saved" } else { "☆ Save" });
        bm.add_css_class("ig-secondary-btn");
        let st_bm = self.state.clone();
        let pid = p.id;
        let bmc = bm.clone();
        bm.connect_clicked(move |_| {
            if let Some(ref conn) = st_bm.borrow().reader
                && let Ok(on) = queries::toggle_bookmark(conn, "post", pid, "")
            {
                bmc.set_label(if on { "★ Saved" } else { "☆ Save" });
            }
        });
        act_row.append(&bm);
        if !p.url.is_empty() {
            let u = gtk4::Button::with_label("↗ Instagram");
            u.add_css_class("ig-secondary-btn");
            let url = p.url.clone();
            u.connect_clicked(move |_| crate::media::open_url(&url));
            act_row.append(&u);
        }
        if !p.hashtags.is_empty() {
            let ht = gtk4::Label::new(Some(&format!("#{}", p.hashtags.replace(' ', " #"))));
            ht.add_css_class("ig-muted");
            ht.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            ht.set_hexpand(true);
            ht.set_xalign(1.0);
            act_row.append(&ht);
        }
        foot.append(&act_row);
        card.append(&foot);
        self.content.append(&card);
    }
}
