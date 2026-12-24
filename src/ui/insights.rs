use crate::db::queries;
use crate::models::*;
use crate::ui::AppState;
use crate::ui::theme::make_avatar_monogram;
use chrono::{Datelike, NaiveDate};
use gtk4::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub struct InsightsView {
    pub root: gtk4::ScrolledWindow,
    content: gtk4::Box,
    state: Rc<RefCell<AppState>>,
    on_jump_day: Rc<dyn Fn(i32)>,
    on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
}

impl InsightsView {
    pub fn new(
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
        on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
    ) -> Self {
        let sc = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .build();
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
        content.set_margin_start(20);
        content.set_margin_end(20);
        content.set_margin_top(16);
        content.set_margin_bottom(28);
        sc.set_child(Some(&content));
        Self {
            root: sc,
            content,
            state,
            on_jump_day,
            on_open_thread,
        }
    }

    pub fn refresh(&self) {
        while let Some(c) = self.content.first_child() {
            self.content.remove(&c);
        }

        let (counts, days, hour_dow, storage, top_threads, top_rx, top_accounts, top_tags, scope, dark) = {
            let st = self.state.borrow();
            let Some(ref conn) = st.reader else { return };
            (
                st.counts.clone(),
                queries::load_daily_stats_scoped(conn, st.date_scope),
                queries::load_hour_dow(conn),
                queries::load_storage_breakdown(conn),
                queries::load_threads_scoped(conn, None, "", true, false, false, false, st.date_scope, 12),
                queries::load_top_reactions(conn, 14),
                queries::load_top_interacted_accounts(conn, 12),
                queries::load_top_hashtags(conn, 20),
                st.date_scope,
                st.config.dark_theme,
            )
        };
        let _ = scope;

        // 1. Hero Stats Grid
        let hero = gtk4::FlowBox::new();
        hero.set_selection_mode(gtk4::SelectionMode::None);
        hero.set_column_spacing(10);
        hero.set_row_spacing(10);
        hero.set_max_children_per_line(6);
        for (lbl, val) in [
            ("Total Messages".to_string(), format_compact(counts.messages)),
            ("DM Threads".to_string(), format_compact(counts.threads)),
            ("Active Days".to_string(), format_compact(counts.active_days)),
            ("Stories Posted".to_string(), format_compact(counts.stories)),
            ("Posts / Archived".to_string(), format!("{}/{}", counts.posts, counts.archived_posts)),
            ("Media Vault".to_string(), format_bytes(counts.media_bytes)),
            ("Unlinked Vault".to_string(), format_compact(counts.media_unlinked)),
            ("No-Ext Files".to_string(), format_compact(counts.media_extless)),
            ("Comments".to_string(), format_compact(counts.comments)),
            ("Saved Items".to_string(), format_compact(counts.saved)),
            ("Story Likes".to_string(), format_compact(counts.story_likes)),
            ("Followers / Following".to_string(), format!("{}/{}", counts.followers, counts.following)),
        ] {
            let c = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            c.add_css_class("ig-stat-card");
            c.set_width_request(156);
            let v = gtk4::Label::new(Some(&val));
            v.add_css_class("ig-stat-val");
            v.set_xalign(0.0);
            let l = gtk4::Label::new(Some(&lbl));
            l.add_css_class("ig-stat-lbl");
            l.set_xalign(0.0);
            c.append(&v);
            c.append(&l);
            hero.insert(&c, -1);
        }
        self.content.append(&hero);

        // 2. Clickable Multi-Year Activity Heatmap (click any day -> Time Machine!)
        if !days.is_empty() {
            let hm_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            hm_card.add_css_class("ig-card");
            let hm_title = gtk4::Label::new(Some("Activity Heatmap — Click any day to launch Time Machine"));
            hm_title.add_css_class("heading");
            hm_title.set_xalign(0.0);
            hm_card.append(&hm_title);

            let by_day: HashMap<i32, i64> = days.iter().map(|d| (d.day_int, d.total_events)).collect();
            let years: Vec<i32> = {
                let mut ys: Vec<i32> = days.iter().map(|d| d.day_int / 10000).collect();
                ys.sort();
                ys.dedup();
                ys
            };
            let max_ev = days.iter().map(|d| d.total_events).max().unwrap_or(1).max(1) as f64;

            for yr in years.iter().rev() {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let yl = gtk4::Label::new(Some(&yr.to_string()));
                yl.add_css_class("ig-muted");
                yl.set_width_chars(5);
                row.append(&yl);

                let area = gtk4::DrawingArea::new();
                let cell = 11.0;
                let gap = 2.0;
                let step = cell + gap;
                area.set_content_width((53.0 * step + 4.0) as i32);
                area.set_content_height((7.0 * step + 2.0) as i32);
                area.set_hexpand(false);

                let yr_c = *yr;
                let map_c = by_day.clone();
                let map_clk = by_day.clone();
                area.set_draw_func(move |_, cr, _, _| {
                    let Some(jan1) = NaiveDate::from_ymd_opt(yr_c, 1, 1) else { return };
                    let lead = jan1.weekday().num_days_from_monday() as i32;
                    let total_days = if NaiveDate::from_ymd_opt(yr_c, 2, 29).is_some() { 366 } else { 365 };
                    for doy in 0..total_days {
                        let Some(d) = jan1.checked_add_days(chrono::Days::new(doy)) else { continue };
                        let day_int = d.year() * 10000 + d.month() as i32 * 100 + d.day() as i32;
                        let ev = map_c.get(&day_int).copied().unwrap_or(0);
                        let slot = lead + doy as i32;
                        let week = slot / 7;
                        let dow = slot % 7;
                        let x = week as f64 * step;
                        let y = dow as f64 * step;

                        let (r, g, b) = if ev == 0 {
                            if dark { (0.10, 0.10, 0.13) } else { (0.91, 0.91, 0.94) }
                        } else {
                            let t = ((ev as f64 + 1.0).ln() / (max_ev + 1.0).ln()).clamp(0.15, 1.0);
                            if t < 0.35 {
                                (0.48, 0.24, 0.08)
                            } else if t < 0.62 {
                                (0.85, 0.47, 0.06)
                            } else if t < 0.85 {
                                (0.96, 0.62, 0.04)
                            } else {
                                (0.98, 0.80, 0.18)
                            }
                        };
                        cr.set_source_rgb(r, g, b);
                        cr.rectangle(x, y, cell, cell);
                        let _ = cr.fill();
                    }
                });

                let jd = self.on_jump_day.clone();
                let click = gtk4::GestureClick::new();
                click.connect_released(move |_, _, x, y| {
                    let week = (x / step) as i32;
                    let dow = (y / step) as i32;
                    if !(0..54).contains(&week) || !(0..7).contains(&dow) {
                        return;
                    }
                    let Some(jan1) = NaiveDate::from_ymd_opt(yr_c, 1, 1) else { return };
                    let lead = jan1.weekday().num_days_from_monday() as i32;
                    let doy = week * 7 + dow - lead;
                    if doy < 0 {
                        return;
                    }
                    if let Some(d) = jan1.checked_add_days(chrono::Days::new(doy as u64))
                        && d.year() == yr_c
                    {
                        let di = d.year() * 10000 + d.month() as i32 * 100 + d.day() as i32;
                        let _ = map_clk.get(&di);
                        jd(di);
                    }
                });
                area.add_controller(click);
                row.append(&area);
                hm_card.append(&row);
            }
            self.content.append(&hm_card);

            // 3. Yearly Activity Stacked Bar Chart (Cairo!)
            let mut yearly: Vec<(i32, i64, i64, i64)> = Vec::new();
            let mut ymap: std::collections::BTreeMap<i32, (i64, i64, i64)> = std::collections::BTreeMap::new();
            for d in &days {
                let e = ymap.entry(d.day_int / 10000).or_insert((0, 0, 0));
                e.0 += d.msgs_sent + d.msgs_recv;
                e.1 += d.stories + d.posts + d.archived_posts;
                e.2 += d.comments + d.saved + d.story_likes + d.story_interactions;
            }
            for (y, (m, sp, act)) in ymap {
                yearly.push((y, m, sp, act));
            }
            let yr_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            yr_card.add_css_class("ig-card");
            let yt = gtk4::Label::new(Some("Yearly Volume (DMs · Stories/Posts · Activity)"));
            yt.add_css_class("heading");
            yt.set_xalign(0.0);
            yr_card.append(&yt);

            let bar_area = gtk4::DrawingArea::new();
            bar_area.set_content_height(150);
            bar_area.set_hexpand(true);
            bar_area.set_draw_func(move |_, cr, w, h| {
                if yearly.is_empty() { return; }
                let max_t = yearly.iter().map(|x| x.1 + x.2 + x.3).max().unwrap_or(1).max(1) as f64;
                let n = yearly.len() as f64;
                let bw = ((w as f64 - 40.0) / n * 0.62).clamp(18.0, 90.0);
                let gap = (w as f64 - 40.0) / n;
                let base_y = h as f64 - 24.0;
                let avail_h = (h as f64 - 42.0).max(20.0);

                for (i, (y, m, sp, act)) in yearly.iter().enumerate() {
                    let x = 20.0 + i as f64 * gap + (gap - bw) * 0.5;
                    let hm = (*m as f64 / max_t) * avail_h;
                    let hs = (*sp as f64 / max_t) * avail_h;
                    let ha = (*act as f64 / max_t) * avail_h;

                    // Messages (IG Blue)
                    cr.set_source_rgb(0.0, 0.58, 0.96);
                    cr.rectangle(x, base_y - hm, bw, hm);
                    let _ = cr.fill();
                    // Stories/Posts (IG Pink)
                    cr.set_source_rgb(0.88, 0.19, 0.42);
                    cr.rectangle(x, base_y - hm - hs, bw, hs.max(if *sp > 0 { 2.0 } else { 0.0 }));
                    let _ = cr.fill();
                    // Activity (Amber)
                    cr.set_source_rgb(0.96, 0.62, 0.04);
                    cr.rectangle(x, base_y - hm - hs - ha, bw, ha.max(if *act > 0 { 2.0 } else { 0.0 }));
                    let _ = cr.fill();

                    if dark {
                        cr.set_source_rgb(0.72, 0.72, 0.78);
                    } else {
                        cr.set_source_rgb(0.25, 0.25, 0.30);
                    }
                    cr.set_font_size(11.0);
                    cr.move_to(x + bw * 0.5 - 14.0, base_y + 15.0);
                    let _ = cr.show_text(&y.to_string());
                }
            });
            yr_card.append(&bar_area);
            self.content.append(&yr_card);
        }

        // 4. Two-column lower section: Usage Clock + Storage Breakdown
        let lower = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);

        let clock_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        clock_card.add_css_class("ig-card");
        clock_card.set_hexpand(true);
        let ct = gtk4::Label::new(Some("Message Usage Clock (Day × Hour 0–23)"));
        ct.add_css_class("heading");
        ct.set_xalign(0.0);
        clock_card.append(&ct);
        let clock_area = gtk4::DrawingArea::new();
        clock_area.set_content_height(148);
        clock_area.set_content_width(480);
        let mut grid = [[0i64; 24]; 7];
        let mut max_c = 1i64;
        for cell in &hour_dow {
            if (0..7).contains(&cell.dow) && (0..24).contains(&cell.hour) {
                grid[cell.dow as usize][cell.hour as usize] = cell.total;
                if cell.total > max_c {
                    max_c = cell.total;
                }
            }
        }
        clock_area.set_draw_func(move |_, cr, w, h| {
            let cw = ((w as f64 - 38.0) / 24.0).max(6.0);
            let ch = ((h as f64 - 22.0) / 7.0).max(8.0);
            let dows = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            for d in 0..7 {
                cr.set_source_rgb(0.55, 0.55, 0.62);
                cr.set_font_size(10.0);
                cr.move_to(2.0, d as f64 * ch + ch * 0.72);
                let _ = cr.show_text(dows[d]);
                for hr in 0..24 {
                    let v = grid[d][hr] as f64 / max_c as f64;
                    if v <= 0.0 {
                        cr.set_source_rgb(0.11, 0.11, 0.14);
                    } else {
                        cr.set_source_rgb(0.15 + 0.78 * v, 0.12 + 0.25 * (1.0 - v), 0.35 + 0.60 * v);
                    }
                    cr.rectangle(34.0 + hr as f64 * cw + 1.0, d as f64 * ch + 1.0, cw - 2.0, ch - 2.0);
                    let _ = cr.fill();
                }
            }
            cr.set_source_rgb(0.55, 0.55, 0.62);
            for hr in (0..24).step_by(3) {
                cr.move_to(34.0 + hr as f64 * cw, 7.0 * ch + 14.0);
                let _ = cr.show_text(&format!("{hr:02}"));
            }
        });
        clock_card.append(&clock_area);
        lower.append(&clock_card);

        let st_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        st_card.add_css_class("ig-card");
        st_card.set_width_request(330);
        let stl = gtk4::Label::new(Some("Storage Breakdown"));
        stl.add_css_class("heading");
        stl.set_xalign(0.0);
        st_card.append(&stl);
        let total_b = storage.iter().map(|s| s.bytes).sum::<i64>().max(1) as f64;
        for b in &storage {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let nm = gtk4::Label::new(Some(&b.label));
            nm.set_xalign(0.0);
            nm.set_hexpand(true);
            let sz = gtk4::Label::new(Some(&format!("{} ({})", format_bytes(b.bytes), format_compact(b.count))));
            sz.add_css_class("ig-muted");
            row.append(&nm);
            row.append(&sz);
            let pb = gtk4::ProgressBar::new();
            pb.set_fraction((b.bytes as f64 / total_b).clamp(0.0, 1.0));
            st_card.append(&row);
            st_card.append(&pb);
        }
        lower.append(&st_card);
        self.content.append(&lower);

        // 5. Top DM Threads + Top Reaction Emojis
        let bottom = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);

        let top_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        top_card.add_css_class("ig-card");
        top_card.set_hexpand(true);
        let ttl = gtk4::Label::new(Some("Top Conversations"));
        ttl.add_css_class("heading");
        ttl.set_xalign(0.0);
        top_card.append(&ttl);
        for t in top_threads {
            let r = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            r.append(&make_avatar_monogram(&t.title, 28));
            let nm = gtk4::Label::new(Some(&t.title));
            nm.set_xalign(0.0);
            nm.set_hexpand(true);
            let cnt = gtk4::Label::new(Some(&format!("{} msgs", format_compact(t.message_count))));
            cnt.add_css_class("ig-pill");
            let open_b = gtk4::Button::with_label("Open");
            open_b.add_css_class("ig-secondary-btn");
            let ot = self.on_open_thread.clone();
            let tid = t.id;
            open_b.connect_clicked(move |_| ot(tid, None));
            r.append(&nm);
            r.append(&cnt);
            r.append(&open_b);
            top_card.append(&r);
        }
        bottom.append(&top_card);

        if !top_rx.is_empty() {
            let rx_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            rx_card.add_css_class("ig-card");
            rx_card.set_width_request(280);
            let rl = gtk4::Label::new(Some("Top DM Reactions"));
            rl.add_css_class("heading");
            rl.set_xalign(0.0);
            rx_card.append(&rl);
            let fbox = gtk4::FlowBox::new();
            fbox.set_selection_mode(gtk4::SelectionMode::None);
            fbox.set_column_spacing(6);
            fbox.set_row_spacing(6);
            for (emoji, cnt) in top_rx {
                let p = gtk4::Label::new(Some(&format!("{emoji} {}", format_compact(cnt))));
                p.add_css_class("dm-reaction-pill");
                fbox.insert(&p, -1);
            }
            rx_card.append(&fbox);
            bottom.append(&rx_card);
        }
        self.content.append(&bottom);

        // 6. Top Interacted Accounts & Top Hashtags (Instagram Activity Insights!)
        if !top_accounts.is_empty() || !top_tags.is_empty() {
            let social_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            if !top_accounts.is_empty() {
                let ac_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
                ac_card.add_css_class("ig-card");
                ac_card.set_hexpand(true);
                let ah = gtk4::Label::new(Some("Most Interacted Accounts"));
                ah.add_css_class("heading");
                ah.set_xalign(0.0);
                ac_card.append(&ah);
                for (acct, cnt) in top_accounts {
                    let r = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    r.append(&make_avatar_monogram(&acct, 26));
                    let nl = gtk4::Label::new(Some(&format!("@{acct}")));
                    nl.set_xalign(0.0);
                    nl.set_hexpand(true);
                    let pl = gtk4::Label::new(Some(&format_compact(cnt)));
                    pl.add_css_class("ig-pill");
                    r.append(&nl);
                    r.append(&pl);
                    ac_card.append(&r);
                }
                social_row.append(&ac_card);
            }
            if !top_tags.is_empty() {
                let ht_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                ht_card.add_css_class("ig-card");
                ht_card.set_width_request(360);
                let hh = gtk4::Label::new(Some("Top Hashtags"));
                hh.add_css_class("heading");
                hh.set_xalign(0.0);
                ht_card.append(&hh);
                let fb = gtk4::FlowBox::new();
                fb.set_selection_mode(gtk4::SelectionMode::None);
                fb.set_column_spacing(6);
                fb.set_row_spacing(6);
                for (tag, cnt) in top_tags {
                    let p = gtk4::Label::new(Some(&format!("#{tag} · {cnt}")));
                    p.add_css_class("ig-pill");
                    fb.insert(&p, -1);
                }
                ht_card.append(&fb);
                social_row.append(&ht_card);
            }
            self.content.append(&social_row);
        }
    }
}
