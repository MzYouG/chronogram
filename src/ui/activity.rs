use crate::db::queries;
use crate::media::open_url;
use crate::models::*;
use crate::ui::AppState;
use crate::ui::theme::make_avatar_monogram;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActTab {
    Stories,
    Comments,
    Saved,
    Connections,
    Account,
}

pub struct ActivityView {
    pub root: gtk4::Box,
    state: Rc<RefCell<AppState>>,
    tab: Rc<Cell<ActTab>>,
    sub_filter: Rc<RefCell<String>>,
    conn_kind: Rc<Cell<ConnectionViewKind>>,
    search_entry: gtk4::SearchEntry,
    count_lbl: gtk4::Label,
    sub_chips_box: gtk4::Box,
    list_box: gtk4::Box,
    on_jump_day: Rc<dyn Fn(i32)>,
}

impl ActivityView {
    pub fn new(state: Rc<RefCell<AppState>>, on_jump_day: Rc<dyn Fn(i32)>) -> Rc<Self> {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        root.set_margin_start(16);
        root.set_margin_end(16);
        root.set_margin_top(12);
        root.set_margin_bottom(12);

        // Primary tab bar
        let tab_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let search_entry = gtk4::SearchEntry::new();
        search_entry.add_css_class("ig-search");
        search_entry.set_placeholder_text(Some("Filter activity, users, comments, collections..."));
        search_entry.set_hexpand(true);
        let count_lbl = gtk4::Label::new(Some("0"));
        count_lbl.add_css_class("ig-pill");

        let top_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        top_row.append(&tab_bar);
        top_row.append(&search_entry);
        top_row.append(&count_lbl);
        root.append(&top_row);

        let sub_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let sub_chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        sub_sc.set_child(Some(&sub_chips_box));
        root.append(&sub_sc);

        let sc = gtk4::ScrolledWindow::builder().vexpand(true).build();
        let list_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        sc.set_child(Some(&list_box));
        root.append(&sc);

        let view = Rc::new(Self {
            root,
            state,
            tab: Rc::new(Cell::new(ActTab::Connections)),
            sub_filter: Rc::new(RefCell::new("all".into())),
            conn_kind: Rc::new(Cell::new(ConnectionViewKind::NotFollowingBack)),
            search_entry,
            count_lbl,
            sub_chips_box,
            list_box,
            on_jump_day,
        });

        let tab_btns: Rc<RefCell<Vec<(ActTab, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (t, lbl) in [
            (ActTab::Connections, "Connections"),
            (ActTab::Stories, "Story Activity"),
            (ActTab::Comments, "Comments"),
            (ActTab::Saved, "Saved"),
            (ActTab::Account, "Account & Logs"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if t == ActTab::Connections { b.add_css_class("chip-active"); }
            let vc = view.clone();
            let tb = tab_btns.clone();
            b.connect_clicked(move |_| {
                vc.tab.set(t);
                *vc.sub_filter.borrow_mut() = "all".into();
                for (kt, kb) in tb.borrow().iter() {
                    if *kt == t { kb.add_css_class("chip-active"); } else { kb.remove_css_class("chip-active"); }
                }
                vc.rebuild_sub_chips();
                vc.refresh();
            });
            tab_bar.append(&b);
            tab_btns.borrow_mut().push((t, b));
        }

        let vs = view.clone();
        view.search_entry.connect_search_changed(move |_| vs.refresh());

        view.rebuild_sub_chips();
        view
    }

    fn rebuild_sub_chips(self: &Rc<Self>) {
        while let Some(c) = self.sub_chips_box.first_child() {
            self.sub_chips_box.remove(&c);
        }
        match self.tab.get() {
            ActTab::Connections => {
                let specs = [
                    (ConnectionViewKind::NotFollowingBack, "Not Following Back"),
                    (ConnectionViewKind::Mutuals, "Mutuals"),
                    (ConnectionViewKind::FansOnly, "Fans Only"),
                    (ConnectionViewKind::Followers, "Followers"),
                    (ConnectionViewKind::Following, "Following"),
                    (ConnectionViewKind::CloseFriends, "Close Friends"),
                    (ConnectionViewKind::Favorited, "Favorited"),
                    (ConnectionViewKind::RecentlyUnfollowed, "Unfollowed"),
                    (ConnectionViewKind::Blocked, "Blocked"),
                    (ConnectionViewKind::Restricted, "Restricted"),
                    (ConnectionViewKind::HideStoryFrom, "Hide Story From"),
                    (ConnectionViewKind::PendingRequests, "Pending Req"),
                    (ConnectionViewKind::RecentRequests, "Recent Req"),
                    (ConnectionViewKind::ReceivedRequests, "Received Req"),
                    (ConnectionViewKind::RemovedSuggestions, "Removed Sugg"),
                    (ConnectionViewKind::CustomLists, "Custom Lists"),
                    (ConnectionViewKind::SyncedContacts, "Contacts"),
                ];
                let refs: Rc<RefCell<Vec<(ConnectionViewKind, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
                for (ck, lbl) in specs {
                    let b = gtk4::Button::with_label(lbl);
                    b.add_css_class("chip-btn");
                    if ck == self.conn_kind.get() { b.add_css_class("chip-active"); }
                    let vc = self.clone();
                    let rc = refs.clone();
                    b.connect_clicked(move |_| {
                        vc.conn_kind.set(ck);
                        for (k, bt) in rc.borrow().iter() {
                            if *k == ck { bt.add_css_class("chip-active"); } else { bt.remove_css_class("chip-active"); }
                        }
                        vc.refresh();
                    });
                    self.sub_chips_box.append(&b);
                    refs.borrow_mut().push((ck, b));
                }
            }
            ActTab::Stories => {
                self.add_act_chips(&[
                    ("all", "All Story"),
                    ("story_like", "Likes"),
                    ("story_view", "Views"),
                    ("poll", "Polls"),
                    ("question", "Questions"),
                    ("quiz", "Quizzes"),
                    ("countdown", "Countdowns"),
                    ("emoji_slider", "Sliders"),
                    ("emoji_story_reaction", "Emoji Reactions"),
                ]);
            }
            ActTab::Comments => {
                self.add_act_chips(&[
                    ("all", "All Comments"),
                    ("comment_post", "Post Comments"),
                    ("comment_reel", "Reel Comments"),
                    ("liked_comment", "Liked Comments"),
                    ("hype", "Hype"),
                ]);
            }
            ActTab::Saved => {
                let mut chips = vec![
                    ("all".to_string(), "All Saved".to_string()),
                    ("saved_post".to_string(), "Saved Posts".to_string()),
                    ("saved_collection".to_string(), "Collections".to_string()),
                    ("saved_music".to_string(), "Saved Music".to_string()),
                ];
                if let Some(ref conn) = self.state.borrow().reader {
                    for (col, cnt) in queries::load_saved_collections_list(conn).into_iter().take(12) {
                        chips.push((format!("col:{col}"), format!("{col} ({cnt})")));
                    }
                }
                let refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
                for (k, lbl) in chips {
                    let b = gtk4::Button::with_label(&lbl);
                    b.add_css_class("chip-btn");
                    if k == *self.sub_filter.borrow() { b.add_css_class("chip-active"); }
                    let vc = self.clone();
                    let ks = k.clone();
                    let rc = refs.clone();
                    b.connect_clicked(move |_| {
                        *vc.sub_filter.borrow_mut() = ks.clone();
                        for (ck, bt) in rc.borrow().iter() {
                            if ck == &ks { bt.add_css_class("chip-active"); } else { bt.remove_css_class("chip-active"); }
                        }
                        vc.refresh();
                    });
                    self.sub_chips_box.append(&b);
                    refs.borrow_mut().push((k, b));
                }
            }
            ActTab::Account => {
                self.add_act_chips(&[
                    ("all", "All Logs"),
                    ("profile_changes", "Profile Changes"),
                    ("login", "Logins"),
                    ("logout", "Logouts"),
                    ("profile_activity", "Profile Activity"),
                    ("search_profile", "Profile Searches"),
                    ("search_word", "Word Searches"),
                    ("link_history", "Link History"),
                    ("video_watched", "Videos Watched"),
                    ("post_viewed", "Posts Viewed"),
                    ("ad_viewed", "Ads Viewed"),
                    ("ad_clicked", "Ads Clicked"),
                    ("note_repost_interaction", "Notes & Reposts"),
                ]);
            }
        }
    }

    fn add_act_chips(self: &Rc<Self>, specs: &[(&str, &str)]) {
        let refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for &(k, lbl) in specs {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if k == *self.sub_filter.borrow() { b.add_css_class("chip-active"); }
            let vc = self.clone();
            let ks = k.to_string();
            let rc = refs.clone();
            b.connect_clicked(move |_| {
                *vc.sub_filter.borrow_mut() = ks.clone();
                for (ck, bt) in rc.borrow().iter() {
                    if ck == &ks { bt.add_css_class("chip-active"); } else { bt.remove_css_class("chip-active"); }
                }
                vc.refresh();
            });
            self.sub_chips_box.append(&b);
            refs.borrow_mut().push((k.to_string(), b));
        }
    }

    pub fn refresh(&self) {
        while let Some(c) = self.list_box.first_child() {
            self.list_box.remove(&c);
        }
        let q = self.search_entry.text().to_string();
        let sub = self.sub_filter.borrow().clone();

        if self.tab.get() == ActTab::Connections {
            let (rows, total, summary) = {
                let st = self.state.borrow();
                let Some(ref conn) = st.reader else { return };
                let up_to = match st.date_scope {
                    DateScope::SingleDay(d) | DateScope::AsOf(d) => Some(d),
                    DateScope::Range { to, .. } => Some(to),
                    DateScope::AllHistory => None,
                };
                let (r, t) = queries::load_connections(conn, self.conn_kind.get(), &q, up_to, 350);
                let s = queries::load_connections_summary_counts(conn);
                (r, t, s)
            };
            self.count_lbl.set_text(&format!("{} users", format_compact(total)));

            let sum_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            for (lbl, key) in [
                ("Followers", "followers"),
                ("Following", "following"),
                ("Mutuals", "mutuals"),
                ("Not Back", "not_back"),
                ("Fans", "fans"),
                ("Close", "close_friends"),
                ("Blocked", "blocked"),
                ("Unfollowed", "unfollowed"),
            ] {
                let val = summary.get(key).copied().unwrap_or(0);
                let p = gtk4::Label::new(Some(&format!("{lbl}: {}", format_compact(val))));
                p.add_css_class("ig-pill");
                sum_row.append(&p);
            }
            let csv_sp = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            csv_sp.set_hexpand(true);
            sum_row.append(&csv_sp);
            let exp_btn = gtk4::Button::with_label("Export CSV");
            exp_btn.add_css_class("ig-secondary-btn");
            let rows_exp = rows.clone();
            let cl_exp = self.count_lbl.clone();
            exp_btn.connect_clicked(move |_| {
                let dir = crate::config::data_dir().join("exports");
                let _ = std::fs::create_dir_all(&dir);
                let out = dir.join(format!("connections-{}.csv", chrono::Utc::now().timestamp()));
                if crate::media::export::export_connections_csv(&rows_exp, &out).is_ok() {
                    cl_exp.set_text(&format!("Saved {} CSV", rows_exp.len()));
                }
            });
            sum_row.append(&exp_btn);
            self.list_box.append(&sum_row);

            for c in rows {
                let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                card.add_css_class("ig-card");
                card.append(&make_avatar_monogram(&c.username, 34));
                let info = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
                info.set_hexpand(true);
                let u = gtk4::Label::new(Some(&format!("@{}", c.username)));
                u.set_xalign(0.0);
                u.add_css_class("heading");
                let sub_txt = if !c.display_name.is_empty() && c.display_name != c.username {
                    format!("{} · {}", c.display_name, day_int_to_string(c.day_int))
                } else if !c.contact.is_empty() {
                    c.contact.clone()
                } else {
                    format_ts(c.ts_sec)
                };
                let sl = gtk4::Label::new(Some(&sub_txt));
                sl.set_xalign(0.0);
                sl.add_css_class("ig-subtitle");
                info.append(&u);
                info.append(&sl);
                card.append(&info);
                if !c.url.is_empty() {
                    let ub = gtk4::Button::with_label("↗ Profile");
                    ub.add_css_class("ig-secondary-btn");
                    let url = c.url.clone();
                    ub.connect_clicked(move |_| open_url(&url));
                    card.append(&ub);
                }
                if c.day_int > 0 {
                    let jd_b = gtk4::Button::with_label("🕰");
                    jd_b.add_css_class("ig-secondary-btn");
                    let jd = self.on_jump_day.clone();
                    let d = c.day_int;
                    jd_b.connect_clicked(move |_| jd(d));
                    card.append(&jd_b);
                }
                self.list_box.append(&card);
            }
            return;
        }

        if self.tab.get() == ActTab::Account && sub == "profile_changes" {
            let changes = self
                .state
                .borrow()
                .reader
                .as_ref()
                .map(queries::load_profile_changes)
                .unwrap_or_default();
            self.count_lbl.set_text(&format!("{} changes", changes.len()));
            for ch in changes {
                let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                card.add_css_class("ig-card");
                let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                info.set_hexpand(true);
                let hd = gtk4::Label::new(Some(&format!("{} — {}", ch.field, format_ts(ch.ts_sec))));
                hd.set_xalign(0.0);
                hd.add_css_class("heading");
                let diff = gtk4::Label::new(Some(&format!("“{}”  →  “{}”", ch.old_val, ch.new_val)));
                diff.set_xalign(0.0);
                diff.set_wrap(true);
                diff.set_selectable(true);
                diff.add_css_class("ig-subtitle");
                info.append(&hd);
                info.append(&diff);
                card.append(&info);
                if ch.day_int > 0 {
                    let jd_b = gtk4::Button::with_label("🕰");
                    jd_b.add_css_class("ig-secondary-btn");
                    let jd = self.on_jump_day.clone();
                    let d = ch.day_int;
                    jd_b.connect_clicked(move |_| jd(d));
                    card.append(&jd_b);
                }
                self.list_box.append(&card);
            }
            return;
        }

        let col_filter = sub.strip_prefix("col:").map(|s| s.to_string());
        let kinds: Vec<&str> = match self.tab.get() {
            ActTab::Stories => {
                if sub == "all" {
                    vec!["story_like", "story_view", "poll", "question", "quiz", "countdown", "emoji_slider", "emoji_story_reaction", "avatar_story_reaction", "story_sticker_reaction", "question_media", "question_music"]
                } else {
                    vec![sub.as_str()]
                }
            }
            ActTab::Comments => {
                if sub == "all" {
                    vec!["comment_post", "comment_reel", "liked_comment", "hype"]
                } else {
                    vec![sub.as_str()]
                }
            }
            ActTab::Saved => {
                if sub == "all" || col_filter.is_some() {
                    vec!["saved_post", "saved_collection", "saved_music"]
                } else {
                    vec![sub.as_str()]
                }
            }
            ActTab::Account => {
                if sub == "all" {
                    vec!["login", "logout", "profile_activity", "privacy_change", "status_change", "search_profile", "search_word", "search_recent", "link_history", "post_viewed", "video_watched", "ad_viewed", "ad_clicked", "note_repost_interaction", "instant_interaction"]
                } else {
                    vec![sub.as_str()]
                }
            }
            ActTab::Connections => vec![],
        };

        let (items, total) = {
            let st = self.state.borrow();
            let root_s = st.archive_root.to_string_lossy().to_string();
            st.reader
                .as_ref()
                .map(|c| {
                    queries::load_activity_scoped(
                        c,
                        &root_s,
                        &kinds,
                        &q,
                        st.date_scope,
                        col_filter.as_deref(),
                        250,
                        0,
                    )
                })
                .unwrap_or_default()
        };

        self.count_lbl.set_text(&format!("{} shown / {}", items.len(), format_compact(total)));
        for a in items {
            let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            card.add_css_class("ig-card");
            let badge = gtk4::Label::new(Some(&a.kind.replace('_', " ")));
            badge.add_css_class(match a.kind.as_str() {
                "story_like" | "poll" | "question" | "quiz" => "badge-story",
                "comment_post" | "comment_reel" | "liked_comment" => "badge-post",
                "saved_post" | "saved_collection" => "badge-dm",
                _ => "badge-amber",
            });
            badge.set_valign(gtk4::Align::Start);
            card.append(&badge);

            let info = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            info.set_hexpand(true);
            let head = format!(
                "{}{}{}",
                if !a.actor.is_empty() { format!("@{}  ·  ", a.actor) } else { String::new() },
                if !a.collection.is_empty() { format!("[{}]  ", a.collection) } else { String::new() },
                format_ts(a.ts_sec)
            );
            let hl = gtk4::Label::new(Some(&head));
            hl.set_xalign(0.0);
            hl.add_css_class("heading");
            let txt_body = if !a.title.is_empty() && !a.body.is_empty() {
                format!("{} — {}", a.title, a.body)
            } else if !a.body.is_empty() {
                a.body.clone()
            } else {
                a.title.clone()
            };
            let bl = gtk4::Label::new(Some(&txt_body));
            bl.set_xalign(0.0);
            bl.set_wrap(true);
            bl.set_selectable(true);
            bl.set_lines(4);
            bl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            bl.add_css_class("ig-subtitle");
            info.append(&hl);
            if !txt_body.is_empty() {
                info.append(&bl);
            }
            card.append(&info);

            if !a.url.is_empty() {
                let ub = gtk4::Button::with_label("↗");
                ub.add_css_class("ig-secondary-btn");
                let u = a.url.clone();
                ub.connect_clicked(move |_| open_url(&u));
                card.append(&ub);
            }
            if a.day_int > 0 {
                let tm_b = gtk4::Button::with_label("🕰");
                tm_b.add_css_class("ig-secondary-btn");
                let jd = self.on_jump_day.clone();
                let d = a.day_int;
                tm_b.connect_clicked(move |_| jd(d));
                card.append(&tm_b);
            }
            self.list_box.append(&card);
        }
    }
}
