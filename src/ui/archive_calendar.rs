use crate::db::queries;
use crate::models::*;
use crate::ui::AppState;
use chrono::{Datelike, NaiveDate, Utc};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerMode {
    Day,
    Interval,
    AsOf,
}

/// Authentic Instagram Archive Calendar & Interval Picker.
/// Renders mini story/post thumbnails inside day cells, activity heat density rings,
/// continuous interval capsule highlighting (`From → To`), quick presets, and year chips!
pub fn build_archive_calendar_widget(
    state: Rc<RefCell<AppState>>,
    on_apply: Rc<dyn Fn(DateScope)>,
    compact_popover: bool,
) -> gtk4::Box {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    root.add_css_class("arch-cal-card");
    if compact_popover {
        root.set_width_request(500);
    }

    let (init_scope, last_day, first_day) = {
        let st = state.borrow();
        (st.date_scope, st.meta.last_day_int, st.meta.first_day_int)
    };
    let anchor = init_scope.primary_day().unwrap_or(last_day.max(20250101));
    let init_y = (anchor / 10000).clamp(2015, 2030);
    let init_m = ((anchor / 100) % 100).clamp(1, 12) as u32;

    let init_mode = match init_scope {
        DateScope::Range { .. } => PickerMode::Interval,
        DateScope::AsOf(_) => PickerMode::AsOf,
        _ => PickerMode::Day,
    };

    let year_cell = Rc::new(Cell::new(init_y));
    let month_cell = Rc::new(Cell::new(init_m));
    let mode_cell = Rc::new(Cell::new(init_mode));
    let range_start: Rc<Cell<Option<i32>>> = Rc::new(Cell::new(match init_scope {
        DateScope::Range { from, .. } => Some(from),
        _ => None,
    }));
    let range_end: Rc<Cell<Option<i32>>> = Rc::new(Cell::new(match init_scope {
        DateScope::Range { to, .. } => Some(to),
        _ => None,
    }));

    // === Header: Mode Switcher (Day | Interval | As Of) ===
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title = gtk4::Label::new(Some("Archive Calendar"));
    title.add_css_class("heading");
    title.set_hexpand(true);
    title.set_xalign(0.0);
    top.append(&title);

    let mode_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    let btn_day = gtk4::Button::with_label("Day");
    let btn_rng = gtk4::Button::with_label("Interval");
    let btn_asof = gtk4::Button::with_label("As Of");
    for b in [&btn_day, &btn_rng, &btn_asof] {
        b.add_css_class("chip-btn");
        mode_box.append(b);
    }
    top.append(&mode_box);
    root.append(&top);

    // === Quick Interval Presets ===
    let presets = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
    let p_all = gtk4::Button::with_label("Full History");
    let p_7 = gtk4::Button::with_label("Last 7d");
    let p_30 = gtk4::Button::with_label("Last 30d");
    let p_yr = gtk4::Button::with_label("This Year");
    let p_otd = gtk4::Button::with_label("On This Day");
    let p_peak = gtk4::Button::with_label("Peak Day");
    for b in [&p_all, &p_7, &p_30, &p_yr, &p_otd, &p_peak] {
        b.add_css_class("tm-step-btn");
        presets.append(b);
    }
    root.append(&presets);

    // === Year jump strip ===
    let min_y = if first_day > 20100000 { first_day / 10000 } else { 2020 };
    let max_y = if last_day > 20100000 { last_day / 10000 } else { 2026 };
    let yr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    let yr_buttons: Rc<RefCell<Vec<(i32, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for y in min_y..=max_y {
        let b = gtk4::Button::with_label(&y.to_string());
        b.add_css_class("chip-btn");
        yr_row.append(&b);
        yr_buttons.borrow_mut().push((y, b));
    }
    let yr_sc = gtk4::ScrolledWindow::builder()
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    yr_sc.set_child(Some(&yr_row));
    root.append(&yr_sc);

    // === Month stepper ===
    let nav = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let prev_m = gtk4::Button::from_icon_name("go-previous-symbolic");
    prev_m.add_css_class("tm-step-btn");
    let m_lbl = gtk4::Label::new(None);
    m_lbl.set_hexpand(true);
    m_lbl.add_css_class("ig-view-title");
    let next_m = gtk4::Button::from_icon_name("go-next-symbolic");
    next_m.add_css_class("tm-step-btn");
    nav.append(&prev_m);
    nav.append(&m_lbl);
    nav.append(&next_m);
    root.append(&nav);

    // === Calendar Grid (7 columns with real story/post thumbnails!) ===
    let grid = gtk4::Grid::new();
    grid.set_row_spacing(5);
    grid.set_column_spacing(5);
    grid.set_column_homogeneous(true);
    for (i, d) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].iter().enumerate() {
        let l = gtk4::Label::new(Some(d));
        l.add_css_class("ig-muted");
        l.set_halign(gtk4::Align::Center);
        grid.attach(&l, i as i32, 0, 1, 1);
    }
    root.append(&grid);

    // === Footer: live selection readout + Apply Interval button ===
    let foot = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let sel_lbl = gtk4::Label::new(Some("Click any day to jump, or switch to Interval to pick a range."));
    sel_lbl.add_css_class("ig-subtitle");
    sel_lbl.set_hexpand(true);
    sel_lbl.set_xalign(0.0);
    sel_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let apply_btn = gtk4::Button::with_label("Apply Interval");
    apply_btn.add_css_class("ig-primary-btn");
    apply_btn.set_visible(init_mode == PickerMode::Interval);
    foot.append(&sel_lbl);
    foot.append(&apply_btn);
    root.append(&foot);

    let sync_mode_chips = {
        let bd = btn_day.clone();
        let br = btn_rng.clone();
        let ba = btn_asof.clone();
        let ab = apply_btn.clone();
        let mc = mode_cell.clone();
        Rc::new(move || {
            let m = mc.get();
            for (btn, active) in [(&bd, m == PickerMode::Day), (&br, m == PickerMode::Interval), (&ba, m == PickerMode::AsOf)] {
                if active { btn.add_css_class("chip-active"); } else { btn.remove_css_class("chip-active"); }
            }
            ab.set_visible(m == PickerMode::Interval);
        })
    };
    sync_mode_chips();

    let render_month: Rc<dyn Fn()> = {
        let grid = grid.clone();
        let m_lbl = m_lbl.clone();
        let sel_lbl = sel_lbl.clone();
        let yc = year_cell.clone();
        let mc = month_cell.clone();
        let mode_c = mode_cell.clone();
        let rs_c = range_start.clone();
        let re_c = range_end.clone();
        let st_c = state.clone();
        let oa = on_apply.clone();
        let yr_btns = yr_buttons.clone();
        let self_render: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
        let sr_outer = self_render.clone();
        let sr_in = sr_outer.clone();

        let f: Rc<dyn Fn()> = Rc::new(move || {
            for r in 1..=6 {
                for c in 0..7 {
                    if let Some(ch) = grid.child_at(c, r) {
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
            m_lbl.set_text(&format!("{} {y}", MN[(m - 1) as usize]));
            for (by, bt) in yr_btns.borrow().iter() {
                if *by == y { bt.add_css_class("chip-active"); } else { bt.remove_css_class("chip-active"); }
            }

            let (cells, thumbs, cur_scope) = {
                let st = st_c.borrow();
                let root_s = st.archive_root.to_string_lossy().to_string();
                let map = st
                    .reader
                    .as_ref()
                    .map(|c| queries::load_month_archive_cells(c, &root_s, y, m))
                    .unwrap_or_default();
                (map, st.thumbs.clone(), st.date_scope)
            };

            let (r_lo, r_hi) = match (rs_c.get(), re_c.get()) {
                (Some(a), Some(b)) => (Some(a.min(b)), Some(a.max(b))),
                (Some(a), None) => (Some(a), Some(a)),
                _ => match cur_scope {
                    DateScope::Range { from, to } => (Some(from.min(to)), Some(from.max(to))),
                    DateScope::SingleDay(d) => (Some(d), Some(d)),
                    _ => (None, None),
                },
            };

            if mode_c.get() == PickerMode::Interval {
                match (rs_c.get(), re_c.get()) {
                    (Some(a), Some(b)) => {
                        let sc = DateScope::Range { from: a.min(b), to: a.max(b) };
                        if let Some(ref conn) = st_c.borrow().reader {
                            let sum = queries::load_scope_summary(conn, sc);
                            sel_lbl.set_text(&format!(
                                "{} · {} msgs · {} stories · {} posts",
                                sc.label(),
                                format_compact(sum.msgs_sent + sum.msgs_recv),
                                sum.stories,
                                sum.posts + sum.archived_posts
                            ));
                        }
                    }
                    (Some(a), None) => sel_lbl.set_text(&format!("Start: {} — now click end day", day_int_to_pretty(a))),
                    _ => sel_lbl.set_text("Click start day, then end day for interval"),
                }
            } else {
                sel_lbl.set_text(&format!("Active scope: {}", cur_scope.label()));
            }

            let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else { return };
            let lead = first.weekday().num_days_from_monday() as i32;
            let days_in_m = (1..=31).rev().find(|&d| NaiveDate::from_ymd_opt(y, m, d).is_some()).unwrap_or(30);

            for d in 1..=days_in_m {
                let slot = lead + d as i32 - 1;
                let row = 1 + slot / 7;
                let col = slot % 7;
                let day_int = y * 10000 + m as i32 * 100 + d as i32;
                let info = cells.get(&day_int);

                let btn = gtk4::Button::new();
                btn.add_css_class("arch-day-cell");
                if compact_popover {
                    btn.set_size_request(56, 62);
                } else {
                    btn.set_size_request(76, 86);
                }

                let is_endpoint = r_lo == Some(day_int) || r_hi == Some(day_int);
                let in_range = matches!((r_lo, r_hi), (Some(a), Some(b)) if day_int >= a && day_int <= b);
                if is_endpoint && r_lo.is_some() {
                    btn.add_css_class("arch-day-endpoint");
                } else if in_range {
                    btn.add_css_class("arch-day-in-range");
                } else if let Some(ci) = info {
                    if ci.msg_count >= 180 || ci.story_count >= 3 || ci.post_count > 0 {
                        btn.add_css_class("arch-day-heavy");
                    } else if ci.msg_count > 0 || ci.story_count > 0 {
                        btn.add_css_class("arch-day-dm");
                    } else {
                        btn.add_css_class("arch-day-empty");
                    }
                } else {
                    btn.add_css_class("arch-day-empty");
                }

                let ov = gtk4::Overlay::new();
                ov.set_overflow(gtk4::Overflow::Hidden);
                if let Some(ci) = info
                    && !ci.thumb_path.is_empty()
                {
                    let pic = gtk4::Picture::new();
                    pic.set_can_shrink(true);
                    pic.set_content_fit(gtk4::ContentFit::Cover);
                    pic.set_hexpand(true);
                    pic.set_vexpand(true);
                    ov.set_child(Some(&pic));
                    if let Some(ref tc) = thumbs {
                        let pc = pic.clone();
                        tc.request(&ci.thumb_path, ci.is_video, 140, move |tex| {
                            if let Some(t) = tex {
                                pc.set_paintable(Some(&t));
                            }
                        });
                    }
                    let num = gtk4::Label::new(Some(&d.to_string()));
                    num.add_css_class("arch-day-num-badge");
                    num.set_halign(gtk4::Align::Start);
                    num.set_valign(gtk4::Align::Start);
                    num.set_margin_start(3);
                    num.set_margin_top(3);
                    ov.add_overlay(&num);
                    if ci.story_count > 1 || ci.post_count > 0 {
                        let cnt_b = gtk4::Label::new(Some(&format!(
                            "{}{}",
                            if ci.story_count > 0 { format!("{}s", ci.story_count) } else { String::new() },
                            if ci.post_count > 0 { format!(" {}p", ci.post_count) } else { String::new() }
                        )));
                        cnt_b.add_css_class("media-badge");
                        cnt_b.set_halign(gtk4::Align::End);
                        cnt_b.set_valign(gtk4::Align::End);
                        cnt_b.set_margin_end(3);
                        cnt_b.set_margin_bottom(3);
                        ov.add_overlay(&cnt_b);
                    }
                } else {
                    let vb = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                    vb.set_valign(gtk4::Align::Center);
                    vb.set_halign(gtk4::Align::Center);
                    let num = gtk4::Label::new(Some(&d.to_string()));
                    num.add_css_class("arch-day-num-light");
                    vb.append(&num);
                    if let Some(ci) = info
                        && ci.msg_count > 0
                    {
                        let ml = gtk4::Label::new(Some(&format_compact(ci.msg_count)));
                        ml.add_css_class("arch-day-meta");
                        vb.append(&ml);
                    }
                    ov.set_child(Some(&vb));
                }

                if let Some(ci) = info {
                    btn.set_tooltip_text(Some(&format!(
                        "{}\n{} msgs · {} stories · {} posts",
                        day_int_to_pretty(day_int),
                        ci.msg_count,
                        ci.story_count,
                        ci.post_count
                    )));
                }
                btn.set_child(Some(&ov));

                let mode_clk = mode_c.clone();
                let rs_clk = rs_c.clone();
                let re_clk = re_c.clone();
                let oa_clk = oa.clone();
                let sr_clk = sr_in.clone();
                btn.connect_clicked(move |_| match mode_clk.get() {
                    PickerMode::Day => oa_clk(DateScope::SingleDay(day_int)),
                    PickerMode::AsOf => oa_clk(DateScope::AsOf(day_int)),
                    PickerMode::Interval => {
                        match (rs_clk.get(), re_clk.get()) {
                            (Some(_), None) => {
                                re_clk.set(Some(day_int));
                            }
                            _ => {
                                rs_clk.set(Some(day_int));
                                re_clk.set(None);
                            }
                        }
                        if let Some(ref rf) = *sr_clk.borrow() {
                            rf();
                        }
                    }
                });

                grid.attach(&btn, col, row, 1, 1);
            }
        });
        *sr_outer.borrow_mut() = Some(f.clone());
        f
    };

    render_month();

    // Wire mode switches
    for (btn, m) in [(&btn_day, PickerMode::Day), (&btn_rng, PickerMode::Interval), (&btn_asof, PickerMode::AsOf)] {
        let mc = mode_cell.clone();
        let sm = sync_mode_chips.clone();
        let rm = render_month.clone();
        btn.connect_clicked(move |_| {
            mc.set(m);
            sm();
            rm();
        });
    }

    // Wire month nav
    {
        let yc = year_cell.clone();
        let mc = month_cell.clone();
        let rm = render_month.clone();
        prev_m.connect_clicked(move |_| {
            if mc.get() == 1 {
                mc.set(12);
                yc.set(yc.get() - 1);
            } else {
                mc.set(mc.get() - 1);
            }
            rm();
        });
    }
    {
        let yc = year_cell.clone();
        let mc = month_cell.clone();
        let rm = render_month.clone();
        next_m.connect_clicked(move |_| {
            if mc.get() == 12 {
                mc.set(1);
                yc.set(yc.get() + 1);
            } else {
                mc.set(mc.get() + 1);
            }
            rm();
        });
    }

    // Wire year chips (click selects that year month jump; double-intent? jump to Jan/Dec range or scroll month!)
    for (yr, btn) in yr_buttons.borrow().iter() {
        let yv = *yr;
        let yc = year_cell.clone();
        let mc = month_cell.clone();
        let rm = render_month.clone();
        let mode_c = mode_cell.clone();
        let oa = on_apply.clone();
        btn.connect_clicked(move |_| {
            yc.set(yv);
            if mode_c.get() == PickerMode::Interval {
                oa(DateScope::Range {
                    from: yv * 10000 + 101,
                    to: yv * 10000 + 1231,
                });
            } else {
                if mc.get() > 12 { mc.set(1); }
                rm();
            }
        });
    }

    // Wire presets
    let oa_all = on_apply.clone();
    p_all.connect_clicked(move |_| oa_all(DateScope::AllHistory));

    let oa_7 = on_apply.clone();
    let ld7 = last_day;
    p_7.connect_clicked(move |_| {
        oa_7(DateScope::Range { from: shift_day(ld7, -6), to: ld7 });
    });

    let oa_30 = on_apply.clone();
    let ld30 = last_day;
    p_30.connect_clicked(move |_| {
        oa_30(DateScope::Range { from: shift_day(ld30, -29), to: ld30 });
    });

    let oa_yr = on_apply.clone();
    let yc_p = year_cell.clone();
    p_yr.connect_clicked(move |_| {
        let y = yc_p.get();
        oa_yr(DateScope::Range { from: y * 10000 + 101, to: y * 10000 + 1231 });
    });

    let st_otd = state.clone();
    let oa_otd = on_apply.clone();
    p_otd.connect_clicked(move |_| {
        let now = Utc::now();
        let md = now.month() as i32 * 100 + now.day() as i32;
        let match_day = st_otd
            .borrow()
            .daily_stats
            .iter()
            .rev()
            .find(|d| (d.day_int % 10000) == md && d.total_events > 0)
            .map(|d| d.day_int)
            .unwrap_or(last_day);
        oa_otd(DateScope::SingleDay(match_day));
    });

    let st_pk = state.clone();
    let oa_pk = on_apply.clone();
    p_peak.connect_clicked(move |_| {
        if let Some(best) = st_pk.borrow().daily_stats.iter().max_by_key(|d| d.total_events) {
            oa_pk(DateScope::SingleDay(best.day_int));
        }
    });

    // Apply Interval button
    let rs_ap = range_start.clone();
    let re_ap = range_end.clone();
    let oa_ap = on_apply.clone();
    apply_btn.connect_clicked(move |_| {
        if let Some(a) = rs_ap.get() {
            let b = re_ap.get().unwrap_or(a);
            oa_ap(DateScope::Range { from: a.min(b), to: a.max(b) });
        }
    });

    root
}

pub fn shift_day(day_int: i32, delta_days: i64) -> i32 {
    if day_int <= 20000101 {
        return day_int;
    }
    let y = day_int / 10000;
    let m = ((day_int / 100) % 100) as u32;
    let d = (day_int % 100) as u32;
    let Some(nd) = NaiveDate::from_ymd_opt(y, m, d) else {
        return day_int;
    };
    let next = if delta_days >= 0 {
        nd.checked_add_days(chrono::Days::new(delta_days as u64))
    } else {
        nd.checked_sub_days(chrono::Days::new((-delta_days) as u64))
    };
    next.map(|x| x.year() * 10000 + x.month() as i32 * 100 + x.day() as i32)
        .unwrap_or(day_int)
}
