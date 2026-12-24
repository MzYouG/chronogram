use crate::config;
use crate::db::search_engine::{
    escape_markup, highlight_snippet_markup, hybrid_search, parse_flexible_date_bound,
};
use crate::media::{export::export_search_results_csv, open_url};
use crate::models::*;
use crate::ui::archive_calendar;
use crate::ui::overlays::{LightboxItem, show_lightbox};
use crate::ui::AppState;
use chrono::{Datelike, Days, Utc};
use gtk4::glib;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct SearchView {
    pub root: gtk4::Box,
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    pub entry: gtk4::SearchEntry,
    from_entry: gtk4::Entry,
    to_entry: gtk4::Entry,
    sender_entry: gtk4::Entry,
    thread_entry: gtk4::Entry,
    scope: Rc<RefCell<String>>,
    fuzzy_mode: Rc<Cell<SearchFuzzyMode>>,
    sort_mode: Rc<Cell<SearchSort>>,
    direction: Rc<Cell<DirectionFilter>>,
    time_of_day: Rc<Cell<TimeOfDayFilter>>,
    content_kind: Rc<RefCell<String>>,
    bookmarked_only: Rc<Cell<bool>>,
    filter_panel: gtk4::Box,
    filter_btn: gtk4::Button,
    chips_strip: gtk4::Box,
    fuzzy_strip: gtk4::Box,
    spark_card: gtk4::Box,
    spark_area: gtk4::DrawingArea,
    spark_lbl: gtk4::Label,
    timeline_buckets: Rc<RefCell<Vec<SearchTimelineBucket>>>,
    status_lbl: gtk4::Label,
    results: Rc<RefCell<Vec<SearchResult>>>,
    list_box: gtk4::Box,
    debounce_id: Rc<RefCell<Option<glib::SourceId>>>,
    on_jump_day: Rc<dyn Fn(i32)>,
    on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
}

fn month_header_label(day_int: i32) -> String {
    if day_int <= 0 {
        return "Undated".into();
    }
    let y = day_int / 10000;
    let m = ((day_int / 100) % 100).clamp(1, 12) as usize;
    const MON: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    format!("{} {}", MON[m - 1], y)
}

fn date_to_int(d: chrono::NaiveDate) -> i32 {
    d.year() * 10000 + d.month() as i32 * 100 + d.day() as i32
}

impl SearchView {
    pub fn new(
        parent: gtk4::Window,
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
        on_open_thread: Rc<dyn Fn(i64, Option<i32>)>,
    ) -> Rc<Self> {
        let init_fuzzy = SearchFuzzyMode::from_key(&state.borrow().config.search_fuzzy_mode);
        let init_sort = SearchSort::from_key(&state.borrow().config.search_sort_mode);

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        root.set_margin_start(18);
        root.set_margin_end(18);
        root.set_margin_top(12);
        root.set_margin_bottom(12);

        // === TOP SEARCH ROW ===
        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 7);
        let entry = gtk4::SearchEntry::new();
        entry.add_css_class("ig-search");
        entry.set_placeholder_text(Some(
            "Search messages, posts, stories, users, media… (try typos or from:me has:audio year:2024)",
        ));
        entry.set_hexpand(true);

        let help_btn = gtk4::MenuButton::new();
        help_btn.add_css_class("ig-secondary-btn");
        help_btn.set_icon_name("dialog-question-symbolic");
        help_btn.set_tooltip_text(Some("Search operators & tips"));
        let help_pop = gtk4::Popover::new();
        let help_box = gtk4::Box::new(gtk4::Orientation::Vertical, 5);
        help_box.add_css_class("panel-menu-card");
        let h_t = gtk4::Label::new(Some("Search Operators & Tips"));
        h_t.add_css_class("heading");
        h_t.set_xalign(0.0);
        help_box.append(&h_t);
        for line in [
            "from:me / from:alice  — filter sender",
            "in:\"Group Name\"  — filter chat title",
            "has:media / audio / link / reaction",
            "is:saved / archived / group / sent / recv",
            "type:messages / posts / stories / media / users",
            "after:2023-05  before:2024  on:2023-10-10",
            "year:2024  month:2024-06  time:night",
            "\"exact phrase\"  -exclude  ~force_fuzzy",
        ] {
            let l = gtk4::Label::new(Some(line));
            l.set_xalign(0.0);
            l.add_css_class("ig-subtitle");
            help_box.append(&l);
        }
        help_pop.set_child(Some(&help_box));
        help_btn.set_popover(Some(&help_pop));

        let filter_btn = gtk4::Button::with_label("Filters");
        filter_btn.add_css_class("ig-secondary-btn");

        let go_btn = gtk4::Button::with_label("Search");
        go_btn.add_css_class("ig-primary-btn");

        let export_btn = gtk4::Button::with_label("Export CSV");
        export_btn.add_css_class("ig-secondary-btn");

        top.append(&entry);
        top.append(&help_btn);
        top.append(&filter_btn);
        top.append(&go_btn);
        top.append(&export_btn);
        root.append(&top);

        // === ROW 2: SCOPES + FUZZY MODE + SORT + STATUS ===
        let row2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
        let chips_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hexpand(true)
            .build();
        chips_sc.set_child(Some(&chips_box));

        let fuzzy_seg = gtk4::Box::new(gtk4::Orientation::Horizontal, 3);
        let f_strict = gtk4::Button::with_label("Strict");
        let f_hybrid = gtk4::Button::with_label("Hybrid");
        let f_fuzzy = gtk4::Button::with_label("Fuzzy");
        for b in [&f_strict, &f_hybrid, &f_fuzzy] {
            b.add_css_class("search-seg-btn");
            fuzzy_seg.append(b);
        }

        let sort_labels = ["Best Match", "Newest", "Oldest", "Timeline", "Sender"];
        let sort_drop = gtk4::DropDown::from_strings(&sort_labels);
        sort_drop.set_selected(match init_sort {
            SearchSort::Relevance => 0,
            SearchSort::Newest => 1,
            SearchSort::Oldest => 2,
            SearchSort::Timeline => 3,
            SearchSort::Sender => 4,
        });

        let status_lbl = gtk4::Label::new(Some("Hybrid FTS5 + Fuzzy ready"));
        status_lbl.add_css_class("ig-pill");

        row2.append(&chips_sc);
        row2.append(&fuzzy_seg);
        row2.append(&sort_drop);
        row2.append(&status_lbl);
        root.append(&row2);

        // === COLLAPSIBLE STRUCTURED FILTERS & CHRONOLOGICAL PANEL ===
        let filter_panel = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        filter_panel.add_css_class("search-filter-panel");
        filter_panel.set_visible(false);

        // Chronological line
        let chrono_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let from_entry = gtk4::Entry::new();
        from_entry.add_css_class("ig-search");
        from_entry.set_placeholder_text(Some("From YYYY-MM-DD"));
        from_entry.set_width_chars(14);
        let to_entry = gtk4::Entry::new();
        to_entry.add_css_class("ig-search");
        to_entry.set_placeholder_text(Some("To YYYY-MM-DD"));
        to_entry.set_width_chars(14);

        let cal_btn = gtk4::MenuButton::new();
        cal_btn.add_css_class("ig-secondary-btn");
        cal_btn.set_icon_name("x-office-calendar-symbolic");
        cal_btn.set_tooltip_text(Some("Pick date or interval from Archive Calendar"));
        let cal_pop = gtk4::Popover::new();
        cal_btn.set_popover(Some(&cal_pop));

        let preset_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let p_all = gtk4::Button::with_label("All Dates");
        let p_7 = gtk4::Button::with_label("7d");
        let p_30 = gtk4::Button::with_label("30d");
        let p_90 = gtk4::Button::with_label("90d");
        let p_yr = gtk4::Button::with_label("This Year");
        let p_otd = gtk4::Button::with_label("On This Day");
        for b in [&p_all, &p_7, &p_30, &p_90, &p_yr, &p_otd] {
            b.add_css_class("tm-step-btn");
            preset_box.append(b);
        }

        chrono_row.append(&from_entry);
        chrono_row.append(&to_entry);
        chrono_row.append(&cal_btn);
        chrono_row.append(&preset_box);
        filter_panel.append(&chrono_row);

        // Year chips & Time-of-day chips
        let time_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let year_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hexpand(true)
            .build();
        let year_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        year_sc.set_child(Some(&year_box));

        let tod_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let tod_lbl = gtk4::Label::new(Some("Time:"));
        tod_lbl.add_css_class("ig-muted");
        tod_box.append(&tod_lbl);
        time_row.append(&year_sc);
        time_row.append(&tod_box);
        filter_panel.append(&time_row);

        // Facet line: Sender, Thread, Direction, Content kind, Bookmarked, Reset
        let facet_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let sender_entry = gtk4::Entry::new();
        sender_entry.add_css_class("ig-search");
        sender_entry.set_placeholder_text(Some("Sender / @user"));
        sender_entry.set_width_chars(14);
        let thread_entry = gtk4::Entry::new();
        thread_entry.add_css_class("ig-search");
        thread_entry.set_placeholder_text(Some("In chat / group"));
        thread_entry.set_width_chars(14);

        let dir_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let kind_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let bm_toggle = gtk4::ToggleButton::with_label("★ Saved");
        bm_toggle.add_css_class("chip-btn");
        let reset_btn = gtk4::Button::with_label("Reset");
        reset_btn.add_css_class("tm-step-btn");

        facet_row.append(&sender_entry);
        facet_row.append(&thread_entry);
        facet_row.append(&dir_box);
        facet_row.append(&kind_box);
        facet_row.append(&bm_toggle);
        facet_row.append(&reset_btn);
        filter_panel.append(&facet_row);
        root.append(&filter_panel);

        // Active parsed operator / filter chips strip
        let chips_strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
        chips_strip.set_visible(false);
        root.append(&chips_strip);

        // Fuzzy suggestion strip
        let fuzzy_strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        fuzzy_strip.set_visible(false);
        root.append(&fuzzy_strip);

        // Interactive Chronological Timeline Sparkline
        let spark_card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        spark_card.add_css_class("search-sparkline-card");
        spark_card.set_visible(false);
        let spark_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let spark_t = gtk4::Label::new(Some("Chronological Density (click any bar to filter)"));
        spark_t.add_css_class("ig-muted");
        spark_t.set_hexpand(true);
        spark_t.set_xalign(0.0);
        let spark_lbl = gtk4::Label::new(Some(""));
        spark_lbl.add_css_class("ig-muted");
        spark_lbl.add_css_class("tabular");
        spark_hdr.append(&spark_t);
        spark_hdr.append(&spark_lbl);
        let spark_area = gtk4::DrawingArea::new();
        spark_area.set_content_height(46);
        spark_area.set_hexpand(true);
        spark_card.append(&spark_hdr);
        spark_card.append(&spark_area);
        root.append(&spark_card);

        // Results list
        let sc = gtk4::ScrolledWindow::builder().vexpand(true).build();
        let list_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        list_box.set_margin_bottom(12);
        sc.set_child(Some(&list_box));
        root.append(&sc);

        let view = Rc::new(Self {
            root,
            parent,
            state,
            entry,
            from_entry,
            to_entry,
            sender_entry,
            thread_entry,
            scope: Rc::new(RefCell::new("all".into())),
            fuzzy_mode: Rc::new(Cell::new(init_fuzzy)),
            sort_mode: Rc::new(Cell::new(init_sort)),
            direction: Rc::new(Cell::new(DirectionFilter::All)),
            time_of_day: Rc::new(Cell::new(TimeOfDayFilter::Any)),
            content_kind: Rc::new(RefCell::new(String::new())),
            bookmarked_only: Rc::new(Cell::new(false)),
            filter_panel,
            filter_btn,
            chips_strip,
            fuzzy_strip,
            spark_card,
            spark_area,
            spark_lbl,
            timeline_buckets: Rc::new(RefCell::new(Vec::new())),
            status_lbl,
            results: Rc::new(RefCell::new(Vec::new())),
            list_box,
            debounce_id: Rc::new(RefCell::new(None)),
            on_jump_day,
            on_open_thread,
        });

        // Draw sparkline
        {
            let tb = view.timeline_buckets.clone();
            let st_c = view.state.clone();
            view.spark_area.set_draw_func(move |_, cr, w, h| {
                let buckets = tb.borrow();
                if buckets.is_empty() || w <= 10 || h <= 10 {
                    return;
                }
                let dark = st_c.borrow().config.dark_theme;
                let max_c = buckets.iter().map(|b| b.count).max().unwrap_or(1).max(1) as f64;
                let n = buckets.len() as f64;
                let gap = 3.0f64;
                let bw = ((w as f64 - gap * (n - 1.0)) / n).max(4.0);
                let chart_h = (h as f64) - 16.0;

                cr.select_font_face("Sans", gtk4::cairo::FontSlant::Normal, gtk4::cairo::FontWeight::Bold);
                cr.set_font_size(9.0);
                for (idx, b) in buckets.iter().enumerate() {
                    let x = idx as f64 * (bw + gap);
                    let bh = ((b.count as f64 / max_c) * chart_h).max(3.0);
                    let y = chart_h - bh + 2.0;
                    if dark {
                        cr.set_source_rgba(0.04, 0.52, 1.0, 0.72);
                    } else {
                        cr.set_source_rgba(0.0, 0.48, 1.0, 0.76);
                    }
                    let r = 3.0f64.min(bw / 2.0).min(bh / 2.0);
                    cr.new_sub_path();
                    cr.arc(x + bw - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
                    cr.arc(x + bw - r, y + bh - r, r, 0.0, std::f64::consts::FRAC_PI_2);
                    cr.arc(x + r, y + bh - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
                    cr.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2);
                    cr.close_path();
                    let _ = cr.fill();

                    if buckets.len() <= 14 || idx == 0 || idx == buckets.len() - 1 || idx % (buckets.len() / 6).max(1) == 0 {
                        if dark {
                            cr.set_source_rgba(0.75, 0.75, 0.80, 0.85);
                        } else {
                            cr.set_source_rgba(0.32, 0.32, 0.38, 0.90);
                        }
                        cr.move_to(x + 1.0, h as f64 - 2.0);
                        let _ = cr.show_text(&b.label);
                    }
                }
            });
        }

        // Click sparkline bar to filter into that month/year!
        {
            let gesture = gtk4::GestureClick::new();
            let tb = view.timeline_buckets.clone();
            let sa = view.spark_area.clone();
            let vc = view.clone();
            gesture.connect_released(move |_, _, x, _| {
                let buckets = tb.borrow().clone();
                let w = sa.width() as f64;
                if buckets.is_empty() || w <= 0.0 {
                    return;
                }
                let idx = (((x / w) * buckets.len() as f64).floor() as usize).min(buckets.len() - 1);
                let b = &buckets[idx];
                vc.from_entry.set_text(&day_int_to_string(b.day_from));
                vc.to_entry.set_text(&day_int_to_string(b.day_to));
                vc.run_search();
            });
            view.spark_area.add_controller(gesture);
        }

        // Scope chips
        let chip_refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (k, lbl) in [
            ("all", "All"),
            ("messages", "Messages"),
            ("posts", "Posts"),
            ("stories", "Stories"),
            ("activity", "Activity"),
            ("connections", "Users"),
            ("media", "Media"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if k == "all" {
                b.add_css_class("chip-active");
            }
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

        // Fuzzy segmented buttons
        let sync_fuzzy_btns = {
            let fs = f_strict.clone();
            let fh = f_hybrid.clone();
            let ff = f_fuzzy.clone();
            Rc::new(move |m: SearchFuzzyMode| {
                for (b, on) in [
                    (&fs, m == SearchFuzzyMode::Strict),
                    (&fh, m == SearchFuzzyMode::Hybrid),
                    (&ff, m == SearchFuzzyMode::Fuzzy),
                ] {
                    if on { b.add_css_class("seg-active"); } else { b.remove_css_class("seg-active"); }
                }
            })
        };
        sync_fuzzy_btns(init_fuzzy);
        for (btn, mode) in [
            (f_strict, SearchFuzzyMode::Strict),
            (f_hybrid, SearchFuzzyMode::Hybrid),
            (f_fuzzy, SearchFuzzyMode::Fuzzy),
        ] {
            let vc = view.clone();
            let sf = sync_fuzzy_btns.clone();
            btn.connect_clicked(move |_| {
                vc.fuzzy_mode.set(mode);
                {
                    let mut st = vc.state.borrow_mut();
                    st.config.search_fuzzy_mode = mode.as_key().to_string();
                    let _ = config::save_config(&st.config);
                }
                sf(mode);
                vc.run_search();
            });
        }

        // Sort dropdown
        {
            let vc = view.clone();
            sort_drop.connect_selected_notify(move |dd| {
                let mode = match dd.selected() {
                    1 => SearchSort::Newest,
                    2 => SearchSort::Oldest,
                    3 => SearchSort::Timeline,
                    4 => SearchSort::Sender,
                    _ => SearchSort::Relevance,
                };
                vc.sort_mode.set(mode);
                {
                    let mut st = vc.state.borrow_mut();
                    st.config.search_sort_mode = mode.as_key().to_string();
                    let _ = config::save_config(&st.config);
                }
                vc.run_search();
            });
        }

        // Filter drawer toggle
        {
            let vc = view.clone();
            view.filter_btn.connect_clicked(move |_| {
                let next = !vc.filter_panel.is_visible();
                vc.filter_panel.set_visible(next);
            });
        }

        // Lazy calendar popover for Search date bounds
        {
            let st_c = view.state.clone();
            let vc = view.clone();
            let cp = cal_pop.clone();
            cal_pop.connect_show(move |pop| {
                let p_close = pop.clone();
                let vc2 = vc.clone();
                let w = archive_calendar::build_archive_calendar_widget(
                    st_c.clone(),
                    Rc::new(move |sc| {
                        p_close.popdown();
                        match sc {
                            DateScope::AllHistory => {
                                vc2.from_entry.set_text("");
                                vc2.to_entry.set_text("");
                            }
                            DateScope::SingleDay(d) => {
                                let ds = day_int_to_string(d);
                                vc2.from_entry.set_text(&ds);
                                vc2.to_entry.set_text(&ds);
                            }
                            DateScope::Range { from, to } => {
                                vc2.from_entry.set_text(&day_int_to_string(from.min(to)));
                                vc2.to_entry.set_text(&day_int_to_string(from.max(to)));
                            }
                            DateScope::AsOf(d) => {
                                vc2.from_entry.set_text("");
                                vc2.to_entry.set_text(&day_int_to_string(d));
                            }
                        }
                        vc2.run_search();
                    }),
                    true,
                );
                cp.set_child(Some(&w));
            });
        }

        // Date presets
        {
            let vc = view.clone();
            p_all.connect_clicked(move |_| {
                vc.from_entry.set_text("");
                vc.to_entry.set_text("");
                vc.run_search();
            });
        }
        for (btn, days_back) in [(p_7, 7u64), (p_30, 30), (p_90, 90)] {
            let vc = view.clone();
            btn.connect_clicked(move |_| {
                let end = vc.state.borrow().meta.last_day_int;
                let base = if end > 20100000 {
                    chrono::NaiveDate::from_ymd_opt(end / 10000, ((end / 100) % 100) as u32, (end % 100) as u32)
                        .unwrap_or_else(|| Utc::now().date_naive())
                } else {
                    Utc::now().date_naive()
                };
                let start = base.checked_sub_days(Days::new(days_back)).unwrap_or(base);
                vc.from_entry.set_text(&day_int_to_string(date_to_int(start)));
                vc.to_entry.set_text(&day_int_to_string(date_to_int(base)));
                vc.run_search();
            });
        }
        {
            let vc = view.clone();
            p_yr.connect_clicked(move |_| {
                let y = (vc.state.borrow().meta.last_day_int / 10000).max(2020);
                vc.from_entry.set_text(&format!("{y}-01-01"));
                vc.to_entry.set_text(&format!("{y}-12-31"));
                vc.run_search();
            });
        }
        {
            let vc = view.clone();
            p_otd.connect_clicked(move |_| {
                let now = Utc::now().date_naive();
                let last = vc.state.borrow().meta.last_day_int;
                let y = if last > 20100000 { last / 10000 } else { now.year() };
                let ds = format!("{y:04}-{:02}-{:02}", now.month(), now.day());
                vc.from_entry.set_text(&ds);
                vc.to_entry.set_text(&ds);
                vc.run_search();
            });
        }

        // Year chips
        for y in 2018..=2026 {
            let b = gtk4::Button::with_label(&y.to_string());
            b.add_css_class("chip-btn");
            let vc = view.clone();
            b.connect_clicked(move |_| {
                vc.from_entry.set_text(&format!("{y}-01-01"));
                vc.to_entry.set_text(&format!("{y}-12-31"));
                vc.run_search();
            });
            year_box.append(&b);
        }

        // Time-of-day chips
        let tod_refs: Rc<RefCell<Vec<(TimeOfDayFilter, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (tf, lbl) in [
            (TimeOfDayFilter::Any, "Any"),
            (TimeOfDayFilter::Night, "Night"),
            (TimeOfDayFilter::Morning, "Morning"),
            (TimeOfDayFilter::Afternoon, "Afternoon"),
            (TimeOfDayFilter::Evening, "Evening"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if tf == TimeOfDayFilter::Any {
                b.add_css_class("chip-active");
            }
            let vc = view.clone();
            let tr = tod_refs.clone();
            b.connect_clicked(move |_| {
                vc.time_of_day.set(tf);
                for (k, cb) in tr.borrow().iter() {
                    if *k == tf { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                vc.run_search();
            });
            tod_box.append(&b);
            tod_refs.borrow_mut().push((tf, b));
        }

        // Direction chips
        let dir_refs: Rc<RefCell<Vec<(DirectionFilter, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (df, lbl) in [
            (DirectionFilter::All, "All"),
            (DirectionFilter::Sent, "Sent"),
            (DirectionFilter::Received, "Recv"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if df == DirectionFilter::All {
                b.add_css_class("chip-active");
            }
            let vc = view.clone();
            let dr = dir_refs.clone();
            b.connect_clicked(move |_| {
                vc.direction.set(df);
                for (k, cb) in dr.borrow().iter() {
                    if *k == df { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                vc.run_search();
            });
            dir_box.append(&b);
            dir_refs.borrow_mut().push((df, b));
        }

        // Content kind chips
        let kind_refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (k, lbl) in [
            ("", "Any"),
            ("media", "Media"),
            ("audio", "Voice"),
            ("link", "Links"),
            ("call", "Calls"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if k.is_empty() {
                b.add_css_class("chip-active");
            }
            let vc = view.clone();
            let kr = kind_refs.clone();
            let ks = k.to_string();
            b.connect_clicked(move |_| {
                *vc.content_kind.borrow_mut() = ks.clone();
                for (ck, cb) in kr.borrow().iter() {
                    if ck == &ks { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                vc.run_search();
            });
            kind_box.append(&b);
            kind_refs.borrow_mut().push((k.to_string(), b));
        }

        {
            let vc = view.clone();
            bm_toggle.connect_toggled(move |tb| {
                vc.bookmarked_only.set(tb.is_active());
                vc.run_search();
            });
        }
        {
            let vc = view.clone();
            let dr = dir_refs.clone();
            let tr = tod_refs.clone();
            let kr = kind_refs.clone();
            let bt = bm_toggle.clone();
            reset_btn.connect_clicked(move |_| {
                vc.from_entry.set_text("");
                vc.to_entry.set_text("");
                vc.sender_entry.set_text("");
                vc.thread_entry.set_text("");
                vc.direction.set(DirectionFilter::All);
                vc.time_of_day.set(TimeOfDayFilter::Any);
                *vc.content_kind.borrow_mut() = String::new();
                vc.bookmarked_only.set(false);
                bt.set_active(false);
                for (k, cb) in dr.borrow().iter() {
                    if *k == DirectionFilter::All { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                for (k, cb) in tr.borrow().iter() {
                    if *k == TimeOfDayFilter::Any { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                for (k, cb) in kr.borrow().iter() {
                    if k.is_empty() { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                vc.run_search();
            });
        }

        // Debounced live search on typing + instant on Enter/Button
        {
            let vc = view.clone();
            view.entry.connect_search_changed(move |_| {
                if let Some(old) = vc.debounce_id.borrow_mut().take() {
                    old.remove();
                }
                let v2 = vc.clone();
                let id = glib::timeout_add_local_once(std::time::Duration::from_millis(160), move || {
                    v2.debounce_id.borrow_mut().take();
                    v2.run_search();
                });
                *vc.debounce_id.borrow_mut() = Some(id);
            });
        }
        let vg = view.clone();
        go_btn.connect_clicked(move |_| vg.run_search());
        let va = view.clone();
        view.entry.connect_activate(move |_| va.run_search());
        for ent in [&view.from_entry, &view.to_entry, &view.sender_entry, &view.thread_entry] {
            let ve = view.clone();
            ent.connect_activate(move |_| ve.run_search());
        }

        // Export CSV
        let ve = view.clone();
        export_btn.connect_clicked(move |_| {
            let list = ve.results.borrow();
            if list.is_empty() {
                return;
            }
            let dir = crate::config::data_dir().join("exports");
            let _ = std::fs::create_dir_all(&dir);
            let out = dir.join(format!("search-{}.csv", Utc::now().timestamp()));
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

    fn build_filter(&self) -> (SearchFilter, usize) {
        let (scope_exact, scope_from, scope_to) = self.state.borrow().date_scope.bounds();
        let manual_from = parse_flexible_date_bound(&self.from_entry.text(), false);
        let manual_to = parse_flexible_date_bound(&self.to_entry.text(), true);
        let exact_day = if manual_from.is_none() && manual_to.is_none() {
            scope_exact
        } else {
            None
        };
        let day_from = manual_from.or(scope_from);
        let day_to = manual_to.or(scope_to);
        let ck = self.content_kind.borrow().clone();
        let has_media = ck == "media";
        let has_audio = ck == "audio";
        let has_link = ck == "link";
        let msg_kind = if ck == "call" { "call".to_string() } else { String::new() };

        let mut active_cnt = 0usize;
        if manual_from.is_some() || manual_to.is_some() { active_cnt += 1; }
        if !self.sender_entry.text().trim().is_empty() { active_cnt += 1; }
        if !self.thread_entry.text().trim().is_empty() { active_cnt += 1; }
        if self.direction.get() != DirectionFilter::All { active_cnt += 1; }
        if self.time_of_day.get() != TimeOfDayFilter::Any { active_cnt += 1; }
        if !ck.is_empty() { active_cnt += 1; }
        if self.bookmarked_only.get() { active_cnt += 1; }

        let filter = SearchFilter {
            scope: self.scope.borrow().clone(),
            exact_day,
            day_from,
            day_to,
            sender: self.sender_entry.text().trim().to_string(),
            thread_query: self.thread_entry.text().trim().to_string(),
            direction: self.direction.get(),
            msg_kind,
            has_media,
            has_audio,
            has_link,
            has_reaction: false,
            bookmarked_only: self.bookmarked_only.get(),
            min_len: 0,
            time_of_day: self.time_of_day.get(),
            fuzzy_mode: self.fuzzy_mode.get(),
            sort: self.sort_mode.get(),
            limit: 220,
        };
        (filter, active_cnt)
    }

    pub fn run_search(self: &Rc<Self>) {
        let q = self.entry.text().to_string();
        let (filter, active_cnt) = self.build_filter();
        self.filter_btn.set_label(&if active_cnt > 0 {
            format!("Filters ({active_cnt})")
        } else {
            "Filters".to_string()
        });

        let has_manual_filter = active_cnt > 0 || filter.exact_day.is_some() || filter.day_from.is_some() || filter.day_to.is_some();
        if q.trim().is_empty() && !has_manual_filter {
            while let Some(c) = self.list_box.first_child() {
                self.list_box.remove(&c);
            }
            self.chips_strip.set_visible(false);
            self.fuzzy_strip.set_visible(false);
            self.spark_card.set_visible(false);
            self.status_lbl.set_text("Hybrid FTS5 + Fuzzy ready");
            return;
        }

        let resp = {
            let mut st = self.state.borrow_mut();
            let root_s = st.archive_root.to_string_lossy().to_string();
            let r = st
                .reader
                .as_ref()
                .map(|c| hybrid_search(c, &root_s, &q, &filter))
                .unwrap_or_default();
            st.last_query_ms = r.elapsed_ms;
            r
        };

        // Update active operator chips strip
        while let Some(c) = self.chips_strip.first_child() {
            self.chips_strip.remove(&c);
        }
        for chip in &resp.active_filter_chips {
            let l = gtk4::Label::new(Some(chip));
            l.add_css_class("search-op-chip");
            self.chips_strip.append(&l);
        }
        self.chips_strip.set_visible(!resp.active_filter_chips.is_empty());

        // Update fuzzy suggestion strip
        while let Some(c) = self.fuzzy_strip.first_child() {
            self.fuzzy_strip.remove(&c);
        }
        if !resp.fuzzy_expansions.is_empty() {
            let lbl = gtk4::Label::new(Some("Also matched (fuzzy):"));
            lbl.add_css_class("ig-muted");
            self.fuzzy_strip.append(&lbl);
            for (typed, corr) in resp.fuzzy_expansions.iter().take(6) {
                let b = gtk4::Button::with_label(&format!("{typed} → {corr}"));
                b.add_css_class("search-fuzzy-btn");
                let vc = self.clone();
                let t_s = typed.clone();
                let c_s = corr.clone();
                b.connect_clicked(move |_| {
                    let cur = vc.entry.text().to_string();
                    vc.entry.set_text(&cur.replace(&t_s, &c_s));
                    vc.run_search();
                });
                self.fuzzy_strip.append(&b);
            }
            self.fuzzy_strip.set_visible(true);
        } else {
            self.fuzzy_strip.set_visible(false);
        }

        // Update timeline sparkline
        self.timeline_buckets.replace(resp.timeline.clone());
        if !resp.timeline.is_empty() {
            let peak = resp.timeline.iter().max_by_key(|b| b.count).unwrap();
            self.spark_lbl.set_text(&format!(
                "{} buckets · Peak: {} ({})",
                resp.timeline.len(),
                peak.label,
                peak.count
            ));
            self.spark_card.set_visible(true);
            self.spark_area.queue_draw();
        } else {
            self.spark_card.set_visible(false);
        }

        let mode_note = if resp.used_fuzzy_fallback { " · fuzzy" } else { "" };
        let count_txt = if resp.total_estimated > resp.results.len() {
            format!("{} / {} hits", resp.results.len(), resp.total_estimated)
        } else {
            format!("{} hits", resp.results.len())
        };
        self.status_lbl.set_text(&format!(
            "{count_txt} in {:.1} ms{mode_note}",
            resp.elapsed_ms
        ));
        self.results.replace(resp.results.clone());

        while let Some(c) = self.list_box.first_child() {
            self.list_box.remove(&c);
        }

        if resp.results.is_empty() {
            let empty = gtk4::Label::new(Some(
                "No matches found. Try switching to Fuzzy mode, removing an operator, or widening the date range.",
            ));
            empty.add_css_class("ig-muted");
            empty.set_margin_top(24);
            self.list_box.append(&empty);
            return;
        }

        let group_timeline = self.sort_mode.get() == SearchSort::Timeline;
        let dark = self.state.borrow().config.dark_theme;
        let (hl_bg, hl_fg) = if dark {
            ("rgba(10, 132, 255, 0.34)", "#ffffff")
        } else {
            ("rgba(0, 122, 255, 0.20)", "#0a3f8f")
        };
        let mut last_ym = -1i32;

        for r in resp.results {
            if group_timeline {
                let ym = if r.day_int > 0 { r.day_int / 100 } else { 0 };
                if ym != last_ym {
                    last_ym = ym;
                    let hdr = gtk4::Label::new(Some(&month_header_label(r.day_int)));
                    hdr.add_css_class("search-date-header");
                    hdr.set_xalign(0.0);
                    self.list_box.append(&hdr);
                }
            }

            let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            card.add_css_class("ig-card");
            card.add_css_class("search-result-card");

            let badges = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            badges.set_valign(gtk4::Align::Start);
            let badge = gtk4::Label::new(Some(&r.entity_type));
            badge.add_css_class(match r.entity_type.as_str() {
                "message" => "badge-dm",
                "story" => "badge-story",
                "post" => "badge-post",
                "connection" => "badge-amber",
                _ => "badge-archived",
            });
            badges.append(&badge);

            let mk_txt = match r.match_kind {
                SearchMatchKind::Fuzzy => format!("Fuzzy {:.0}%", r.score * 100.0),
                SearchMatchKind::Phrase => "Phrase".into(),
                SearchMatchKind::Exact => "Exact".into(),
                SearchMatchKind::Prefix => "Prefix".into(),
                SearchMatchKind::Operator => "Filter".into(),
            };
            let mk_lbl = gtk4::Label::new(Some(&mk_txt));
            mk_lbl.add_css_class(if r.match_kind == SearchMatchKind::Fuzzy {
                "badge-fuzzy"
            } else {
                "badge-exact"
            });
            badges.append(&mk_lbl);
            card.append(&badges);

            let info = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
            info.set_hexpand(true);
            let who_part = if r.subtitle.is_empty() {
                day_int_to_pretty(r.day_int)
            } else if r.is_me {
                format!("You → {} · {}", r.title, format_ts(r.ts_sec))
            } else {
                format!("{} · {}", r.subtitle, format_ts(r.ts_sec))
            };
            let title = gtk4::Label::new(Some(&format!("{}  ·  {}", r.title, who_part)));
            title.set_xalign(0.0);
            title.add_css_class("heading");
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

            let snip = gtk4::Label::new(None);
            let markup = if r.matched_terms.is_empty() {
                escape_markup(&r.snippet)
            } else {
                highlight_snippet_markup(&r.snippet, &r.matched_terms, hl_bg, hl_fg)
            };
            snip.set_markup(&markup);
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
