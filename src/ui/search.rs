use crate::db::queries;
use crate::media::{export::export_search_results_csv, open_url};
use crate::models::*;
use crate::ui::AppState;
use crate::ui::overlays::{LightboxItem, show_lightbox};
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub struct SearchView {
    pub root: gtk4::Box,
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    pub entry: gtk4::SearchEntry,
    from_entry: gtk4::Entry,
    to_entry: gtk4::Entry,
    scope: Rc<RefCell<String>>,
    status_lbl: gtk4::Label,
    results: Rc<RefCell<Vec<SearchResult>>>,
    list_box: gtk4::Box,
    on_jump_day: Rc<dyn Fn(i32)>,
    on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
}

fn parse_day_filter(s: &str) -> Option<i32> {
    let clean: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean.len() == 8 {
        clean.parse::<i32>().ok()
    } else if clean.len() == 4 {
        clean.parse::<i32>().ok().map(|y| y * 10000 + 101)
    } else {
        None
    }
}

impl SearchView {
    pub fn new(
        parent: gtk4::Window,
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
        on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
    ) -> Rc<Self> {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        root.set_margin_start(18);
        root.set_margin_end(18);
        root.set_margin_top(14);
        root.set_margin_bottom(14);

        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let entry = gtk4::SearchEntry::new();
        entry.add_css_class("ig-search");
        entry.set_placeholder_text(Some("Full-text FTS5 search across 600K+ messages, captions, comments, users, hashtags... (Ctrl+K)"));
        entry.set_hexpand(true);

        let from_entry = gtk4::Entry::new();
        from_entry.add_css_class("ig-search");
        from_entry.set_placeholder_text(Some("From YYYY-MM-DD"));
        from_entry.set_width_chars(14);

        let to_entry = gtk4::Entry::new();
        to_entry.add_css_class("ig-search");
        to_entry.set_placeholder_text(Some("To YYYY-MM-DD"));
        to_entry.set_width_chars(14);

        let go_btn = gtk4::Button::with_label("Search");
        go_btn.add_css_class("ig-primary-btn");

        let export_btn = gtk4::Button::with_label("Export CSV");
        export_btn.add_css_class("ig-secondary-btn");

        top.append(&entry);
        top.append(&from_entry);
        top.append(&to_entry);
        top.append(&go_btn);
        top.append(&export_btn);
        root.append(&top);

        let row2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        chips_box.set_hexpand(true);
        let status_lbl = gtk4::Label::new(Some("Type a query — accent-insensitive Unicode FTS5!"));
        status_lbl.add_css_class("ig-pill");
        row2.append(&chips_box);
        row2.append(&status_lbl);
        root.append(&row2);

        let sc = gtk4::ScrolledWindow::builder().vexpand(true).build();
        let list_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        sc.set_child(Some(&list_box));
        root.append(&sc);

        let view = Rc::new(Self {
            root,
            parent,
            state,
            entry,
            from_entry,
            to_entry,
            scope: Rc::new(RefCell::new("all".into())),
            status_lbl,
            results: Rc::new(RefCell::new(Vec::new())),
            list_box,
            on_jump_day,
            on_open_thread,
        });

        let chip_refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (k, lbl) in [
            ("all", "All"),
            ("messages", "Messages"),
            ("posts", "Posts"),
            ("stories", "Stories"),
            ("activity", "Activity"),
            ("connections", "Users"),
            ("media", "Media Files"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if k == "all" { b.add_css_class("chip-active"); }
            let vc = view.clone();
            let ks = k.to_string();
            let cr = chip_refs.clone();
            b.connect_clicked(move |_| {
                *vc.scope.borrow_mut() = ks.clone();
                for (ck, cb) in cr.borrow().iter() {
                    if ck == &ks { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                vc.run_search();
            });
            chips_box.append(&b);
            chip_refs.borrow_mut().push((k.to_string(), b));
        }

        let vg = view.clone();
        go_btn.connect_clicked(move |_| vg.run_search());
        let va = view.clone();
        view.entry.connect_activate(move |_| va.run_search());

        let ve = view.clone();
        export_btn.connect_clicked(move |_| {
            let list = ve.results.borrow();
            if list.is_empty() {
                return;
            }
            let dir = crate::config::data_dir().join("exports");
            let _ = std::fs::create_dir_all(&dir);
            let out = dir.join(format!("search-{}.csv", chrono::Utc::now().timestamp()));
            match export_search_results_csv(&list, &out) {
                Ok(()) => ve.status_lbl.set_text(&format!("Exported {} rows", list.len())),
                Err(e) => ve.status_lbl.set_text(&format!("Export error: {e}")),
            }
        });

        view
    }

    pub fn focus_input(&self) {
        self.entry.grab_focus();
    }

    pub fn run_search(&self) {
        let q = self.entry.text().to_string();
        if q.trim().is_empty() {
            return;
        }
        let scope = self.scope.borrow().clone();
        let (scope_exact, scope_from, scope_to) = self.state.borrow().date_scope.bounds();
        let d_from = parse_day_filter(&self.from_entry.text()).or(scope_from).or(scope_exact);
        let d_to = parse_day_filter(&self.to_entry.text()).or(scope_to).or(scope_exact);

        let (hits, dur) = {
            let mut st = self.state.borrow_mut();
            let root_s = st.archive_root.to_string_lossy().to_string();
            let res = st
                .reader
                .as_ref()
                .map(|c| queries::global_search(c, &root_s, &q, &scope, d_from, d_to, 200))
                .unwrap_or_default();
            st.last_query_ms = res.1.as_secs_f64() * 1000.0;
            res
        };

        self.status_lbl.set_text(&format!(
            "{} results in {:.1} ms",
            hits.len(),
            dur.as_secs_f64() * 1000.0
        ));
        self.results.replace(hits.clone());

        while let Some(c) = self.list_box.first_child() {
            self.list_box.remove(&c);
        }

        if hits.is_empty() {
            let empty = gtk4::Label::new(Some("No matching records found. Try another keyword or widen the date range."));
            empty.add_css_class("ig-muted");
            empty.set_margin_top(24);
            self.list_box.append(&empty);
            return;
        }

        for r in hits {
            let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            card.add_css_class("ig-card");

            let badge = gtk4::Label::new(Some(&r.entity_type));
            badge.add_css_class(match r.entity_type.as_str() {
                "message" => "badge-dm",
                "story" => "badge-story",
                "post" => "badge-post",
                "connection" => "badge-amber",
                _ => "badge-archived",
            });
            badge.set_valign(gtk4::Align::Start);
            card.append(&badge);

            let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            info.set_hexpand(true);
            let title = gtk4::Label::new(Some(&format!(
                "{}  ·  {}",
                r.title,
                if r.subtitle.is_empty() {
                    day_int_to_string(r.day_int)
                } else {
                    format!("{} · {}", r.subtitle, day_int_to_string(r.day_int))
                }
            )));
            title.set_xalign(0.0);
            title.add_css_class("heading");
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

            let snip = gtk4::Label::new(Some(&r.snippet));
            snip.set_xalign(0.0);
            snip.set_wrap(true);
            snip.set_lines(3);
            snip.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            snip.add_css_class("ig-subtitle");
            info.append(&title);
            info.append(&snip);
            card.append(&info);

            if r.thread_id > 0 {
                let open_b = gtk4::Button::with_label("Open Chat");
                open_b.add_css_class("ig-secondary-btn");
                let ot = self.on_open_thread.clone();
                let tid = r.thread_id;
                let d = r.day_int;
                open_b.connect_clicked(move |_| ot(tid, if d > 0 { Some(d) } else { None }));
                card.append(&open_b);
            } else if !r.media_path.is_empty() {
                let view_b = gtk4::Button::with_label("View");
                view_b.add_css_class("ig-secondary-btn");
                let par = self.parent.clone();
                let st_c = self.state.clone();
                let rc = r.clone();
                let jd = self.on_jump_day.clone();
                view_b.connect_clicked(move |_| {
                    let is_vid = rc.media_path.to_ascii_lowercase().ends_with(".mp4");
                    show_lightbox(
                        &par,
                        st_c.clone(),
                        LightboxItem {
                            abs_path: rc.media_path.clone(),
                            media_kind: if is_vid { "video".into() } else { "image".into() },
                            title: rc.title.clone(),
                            subtitle: rc.subtitle.clone(),
                            caption: rc.snippet.clone(),
                            meta_lines: vec![("Date".into(), format_ts(rc.ts_sec))],
                            day_int: rc.day_int,
                            entity_type: rc.entity_type.clone(),
                            entity_id: rc.entity_id,
                            is_bookmarked: false,
                            external_url: rc.url.clone(),
                        },
                        jd.clone(),
                    );
                });
                card.append(&view_b);
            }
            if !r.url.is_empty() {
                let ub = gtk4::Button::with_label("↗");
                ub.add_css_class("ig-secondary-btn");
                let u = r.url.clone();
                ub.connect_clicked(move |_| open_url(&u));
                card.append(&ub);
            }
            if r.day_int > 0 {
                let tm_b = gtk4::Button::with_label("🕰");
                tm_b.add_css_class("ig-secondary-btn");
                tm_b.set_tooltip_text(Some(&format!("Jump to {}", day_int_to_pretty(r.day_int))));
                let jd = self.on_jump_day.clone();
                let d = r.day_int;
                tm_b.connect_clicked(move |_| jd(d));
                card.append(&tm_b);
            }

            self.list_box.append(&card);
        }
    }
}
