pub mod activity;
pub mod archive_calendar;
pub mod explore;
pub mod feed;
pub mod gpu;
pub mod insights;
pub mod messages;
pub mod motion;
pub mod overlays;
pub mod profile;
pub mod reels;
pub mod search;
pub mod theme;
pub mod welcome;

use crate::config::{self, AppConfig, clamp_ui_scale, current_rss_mb};
use crate::db::{self, queries};
use crate::media::ThumbCache;
use crate::media::player::MediaPlayer;
use crate::models::*;
use crate::parser;
use crate::ui::gpu::GpuInfo;
use crate::ui::motion::{MotionMode, configure_stack_transition, spring_fade_in};
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita::prelude::AdwApplicationWindowExt;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;

pub struct AppState {
    pub config: AppConfig,
    pub archive_root: PathBuf,
    pub db_path: PathBuf,
    pub reader: Option<rusqlite::Connection>,
    pub meta: ArchiveMeta,
    pub counts: ArchiveCounts,
    pub daily_stats: Vec<DayStats>,
    pub current_page: AppPage,
    pub turbo_mode: bool,
    pub reduced_motion: bool,
    pub ui_scale: f64,
    pub sidebar_compact: bool,
    /// Full History by default! Can be switched to SingleDay, Range { from, to }, or AsOf.
    pub date_scope: DateScope,
    pub tm_day: i32,
    pub thumbs: Option<ThumbCache>,
    pub player: Rc<RefCell<MediaPlayer>>,
    pub gpu: GpuInfo,
    pub last_query_ms: f64,
}

impl AppState {
    pub fn new(
        initial_archive: Option<PathBuf>,
        start_day: Option<i32>,
        start_range: Option<(i32, i32)>,
        force_turbo: Option<bool>,
        force_scale: Option<f64>,
        start_page: AppPage,
        gpu: GpuInfo,
    ) -> Self {
        let cfg = config::load_config();
        let turbo_mode = force_turbo.unwrap_or(cfg.turbo_mode);
        let reduced_motion = cfg.reduced_motion;
        let ui_scale = clamp_ui_scale(force_scale.unwrap_or(cfg.ui_scale));
        let sidebar_compact = cfg.sidebar_compact;
        let date_scope = if let Some((a, b)) = start_range {
            DateScope::Range { from: a, to: b }
        } else if let Some(d) = start_day {
            DateScope::SingleDay(d)
        } else {
            DateScope::AllHistory
        };
        let archive_root = initial_archive
            .or_else(|| cfg.active_archive.as_ref().map(PathBuf::from))
            .unwrap_or_default();
        let db_path = if archive_root.as_os_str().is_empty() {
            PathBuf::new()
        } else {
            config::db_path_for(&archive_root)
        };
        let tm_day = start_day
            .or_else(|| start_range.map(|(_, b)| b))
            .or(cfg.last_time_machine_day)
            .unwrap_or(0);
        Self {
            config: cfg,
            archive_root,
            db_path,
            reader: None,
            meta: ArchiveMeta::default(),
            counts: ArchiveCounts::default(),
            daily_stats: Vec::new(),
            current_page: start_page,
            turbo_mode,
            reduced_motion,
            ui_scale,
            sidebar_compact,
            date_scope,
            tm_day,
            thumbs: None,
            player: Rc::new(RefCell::new(MediaPlayer::new())),
            gpu,
            last_query_ms: 0.0,
        }
    }

    pub fn motion_mode(&self) -> MotionMode {
        if self.turbo_mode {
            MotionMode::TurboLowPower
        } else if self.reduced_motion {
            MotionMode::ReducedMotion
        } else {
            MotionMode::FluidGpu
        }
    }

    pub fn time_machine(&self) -> bool {
        !self.date_scope.is_all()
    }
}

struct NavWidgets {
    btn: gtk4::Button,
    icon: gtk4::Image,
    label: gtk4::Label,
    row: gtk4::Box,
    text: &'static str,
}

fn make_nav_button(icon_name: &str, label: &'static str, scale: f64) -> NavWidgets {
    let b = gtk4::Button::new();
    b.add_css_class("nav-btn");
    b.set_tooltip_text(Some(label));
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let ico = gtk4::Image::from_icon_name(icon_name);
    ico.set_pixel_size(theme::px(16, scale));
    let lbl = gtk4::Label::new(Some(label));
    lbl.set_xalign(0.0);
    lbl.set_hexpand(true);
    row.append(&ico);
    row.append(&lbl);
    b.set_child(Some(&row));
    NavWidgets {
        btn: b,
        icon: ico,
        label: lbl,
        row,
        text: label,
    }
}

fn bind_scroll_edge(sc: &gtk4::ScrolledWindow, topbar: &gtk4::Box) {
    let tb = topbar.clone();
    let active = Cell::new(false);
    sc.vadjustment().connect_value_changed(move |adj| {
        let scrolled = adj.value() > 12.0;
        if scrolled != active.get() {
            active.set(scrolled);
            if scrolled {
                tb.add_css_class("ig-topbar-scrolled");
            } else {
                tb.remove_css_class("ig-topbar-scrolled");
            }
        }
    });
}

fn build_dpi_controls_box(
    state: Rc<RefCell<AppState>>,
    on_scale: Rc<dyn Fn(f64)>,
) -> gtk4::Box {
    let box_root = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    let cur = state.borrow().ui_scale;

    let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let title = gtk4::Label::new(Some("Display Scale / DPI"));
    title.add_css_class("heading");
    title.set_xalign(0.0);
    title.set_hexpand(true);
    let readout = gtk4::Label::new(Some(&format!("{:.0}% · {:.0} DPI", cur * 100.0, cur * 96.0)));
    readout.add_css_class("ig-pill");
    hdr.append(&title);
    hdr.append(&readout);
    box_root.append(&hdr);

    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let minus = gtk4::Button::with_label("−");
    minus.add_css_class("ig-secondary-btn");
    let slider = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 75.0, 175.0, 5.0);
    slider.set_hexpand(true);
    slider.set_draw_value(false);
    slider.set_value((cur * 100.0).round());
    let plus = gtk4::Button::with_label("+");
    plus.add_css_class("ig-secondary-btn");
    row.append(&minus);
    row.append(&slider);
    row.append(&plus);
    box_root.append(&row);

    let guard = Rc::new(Cell::new(false));
    let sync = {
        let on_sc = on_scale.clone();
        let ro = readout.clone();
        let sl = slider.clone();
        let g = guard.clone();
        Rc::new(move |scale: f64| {
            let s = clamp_ui_scale(scale);
            g.set(true);
            sl.set_value((s * 100.0).round());
            g.set(false);
            ro.set_text(&format!("{:.0}% · {:.0} DPI", s * 100.0, s * 96.0));
            on_sc(s);
        })
    };
    {
        let s = sync.clone();
        let g = guard.clone();
        slider.connect_value_changed(move |sc| {
            if !g.get() {
                s(sc.value() / 100.0);
            }
        });
    }
    {
        let s = sync.clone();
        let st_c = state.clone();
        minus.connect_clicked(move |_| s(st_c.borrow().ui_scale - 0.10));
    }
    {
        let s = sync.clone();
        let st_c = state.clone();
        plus.connect_clicked(move |_| s(st_c.borrow().ui_scale + 0.10));
    }

    let presets = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    for (lbl, val) in [("85%", 0.85), ("100%", 1.0), ("125%", 1.25), ("150%", 1.50)] {
        let b = gtk4::Button::with_label(lbl);
        b.add_css_class("chip-btn");
        b.set_hexpand(true);
        let s = sync.clone();
        b.connect_clicked(move |_| s(val));
        presets.append(&b);
    }
    box_root.append(&presets);

    let hint = gtk4::Label::new(Some("Shortcuts: Ctrl++ / Ctrl+− / Ctrl+Shift+0"));
    hint.add_css_class("ig-muted");
    hint.set_xalign(0.0);
    box_root.append(&hint);
    box_root
}

pub fn build_and_run_window(
    app: &libadwaita::Application,
    initial_archive: Option<PathBuf>,
    start_day: Option<i32>,
    start_range: Option<(i32, i32)>,
    force_turbo: Option<bool>,
    force_scale: Option<f64>,
    start_page: AppPage,
    gpu: GpuInfo,
) {
    let state = Rc::new(RefCell::new(AppState::new(
        initial_archive,
        start_day,
        start_range,
        force_turbo,
        force_scale,
        start_page,
        gpu,
    )));
    let init_scale = state.borrow().ui_scale;
    theme::install_css(init_scale);

    let win = libadwaita::ApplicationWindow::builder()
        .application(app)
        .title("Chronogram")
        .default_width(theme::px(1400, init_scale).min(1560))
        .default_height(theme::px(880, init_scale).min(940))
        .build();
    win.add_css_class("chronogram-root");
    {
        let st = state.borrow();
        theme::apply_window_classes(&win, st.config.dark_theme, st.turbo_mode, st.time_machine());
        if st.reduced_motion {
            win.add_css_class("mode-reduced");
        }
    }

    let root_stack = gtk4::Stack::new();
    root_stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
    root_stack.set_transition_duration(180);
    win.set_content(Some(&root_stack));

    let welcome = Rc::new(welcome::build_welcome_view());
    root_stack.add_named(&welcome.root, Some("welcome"));

    let shell = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    shell.add_css_class("ig-shell");
    root_stack.add_named(&shell, Some("app"));

    // === LEFT COLLAPSIBLE SIDEBAR (Expanded 214px ↔ Compact 68px Icon Rail) ===
    let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    sidebar.add_css_class("ig-sidebar");
    sidebar.set_width_request(theme::px(232, init_scale).min(272));

    let brand_handle = gtk4::WindowHandle::new();
    let brand_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    brand_row.set_margin_start(8);
    brand_row.set_margin_top(2);
    brand_row.set_margin_bottom(14);
    let brand_dot = gtk4::Label::new(Some("C"));
    brand_dot.add_css_class("ig-brand-dot");
    brand_dot.set_width_request(theme::px(28, init_scale));
    brand_dot.set_height_request(theme::px(28, init_scale));
    brand_dot.set_halign(gtk4::Align::Center);
    brand_dot.set_valign(gtk4::Align::Center);
    let brand_txt = gtk4::Label::new(Some("Chronogram"));
    brand_txt.add_css_class("ig-wordmark");
    brand_row.append(&brand_dot);
    brand_row.append(&brand_txt);
    brand_handle.set_child(Some(&brand_row));
    sidebar.append(&brand_handle);

    let nav_specs: &[(AppPage, &str, &'static str)] = &[
        (AppPage::Feed, "go-home-symbolic", "Home"),
        (AppPage::Search, "system-search-symbolic", "Search"),
        (AppPage::Explore, "view-grid-symbolic", "Explore Vault"),
        (AppPage::Reels, "media-playback-start-symbolic", "Reels"),
        (AppPage::Messages, "mail-unread-symbolic", "Messages"),
        (AppPage::Activity, "emblem-favorite-symbolic", "Activity"),
        (AppPage::Insights, "preferences-system-time-symbolic", "Insights"),
        (AppPage::Profile, "avatar-default-symbolic", "Profile"),
    ];
    let nav_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .build();
    let nav_list_box = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    nav_scroll.set_child(Some(&nav_list_box));
    let nav_widgets: Rc<RefCell<Vec<(AppPage, NavWidgets)>>> = Rc::new(RefCell::new(Vec::new()));
    for &(page, icon, label) in nav_specs {
        let nw = make_nav_button(icon, label, init_scale);
        if page == start_page {
            nw.btn.add_css_class("nav-active");
        }
        nav_list_box.append(&nw.btn);
        nav_widgets.borrow_mut().push((page, nw));
    }
    sidebar.append(&nav_scroll);

    let bm_nw = make_nav_button("user-bookmarks-symbolic", "Bookmarks", init_scale);
    let arch_nw = make_nav_button("folder-symbolic", "Archive & Display", init_scale);
    let theme_nw = make_nav_button("weather-clear-night-symbolic", "Appearance", init_scale);
    let bm_btn = bm_nw.btn.clone();
    let arch_btn = arch_nw.btn.clone();
    let theme_btn = theme_nw.btn.clone();
    sidebar.append(&bm_nw.btn);
    sidebar.append(&arch_nw.btn);
    sidebar.append(&theme_nw.btn);
    let footer_widgets = Rc::new(RefCell::new(vec![bm_nw, arch_nw, theme_nw]));
    shell.append(&sidebar);

    // === MAIN RIGHT AREA ===
    let right_col = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    right_col.add_css_class("ig-main-area");
    right_col.set_hexpand(true);
    right_col.set_vexpand(true);
    shell.append(&right_col);

    // === DYNAMIC TOP PANEL (Integrated CSD WindowHandle + Controls) ===
    let topbar_handle = gtk4::WindowHandle::new();
    let topbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    topbar.add_css_class("ig-topbar");
    topbar_handle.set_child(Some(&topbar));

    let sidebar_toggle_btn = gtk4::Button::from_icon_name("sidebar-show-symbolic");
    sidebar_toggle_btn.add_css_class("win-ctrl-btn");
    sidebar_toggle_btn.set_tooltip_text(Some("Collapse / expand sidebar (Ctrl+B)"));

    let view_title = gtk4::Label::new(Some("Home"));
    view_title.add_css_class("ig-view-title");
    view_title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let view_pill = gtk4::Label::new(Some(""));
    view_pill.add_css_class("ig-pill");
    let top_sp = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    top_sp.set_hexpand(true);

    // Global Archive Calendar / Date Interval Picker pill (LAZY popover!)
    let scope_btn = gtk4::MenuButton::new();
    scope_btn.add_css_class("scope-pill");
    scope_btn.set_tooltip_text(Some("Full History by default — pick a single day, interval, or As-Of snapshot"));
    let scope_btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    scope_btn_row.append(&gtk4::Image::from_icon_name("x-office-calendar-symbolic"));
    let scope_btn_lbl = gtk4::Label::new(Some("Full History"));
    scope_btn_row.append(&scope_btn_lbl);
    scope_btn.set_child(Some(&scope_btn_row));
    let scope_pop = gtk4::Popover::new();
    scope_btn.set_popover(Some(&scope_pop));

    // "On This Day" Memories popover (LAZY popover!)
    let otd_btn = gtk4::MenuButton::new();
    otd_btn.add_css_class("win-ctrl-btn");
    otd_btn.set_icon_name("document-open-recent-symbolic");
    otd_btn.set_tooltip_text(Some("On This Day memories across your history"));
    let otd_pop = gtk4::Popover::new();
    otd_btn.set_popover(Some(&otd_pop));

    // Live DPI / UI Scale Pill Popover
    let dpi_btn = gtk4::MenuButton::new();
    dpi_btn.add_css_class("dpi-pill");
    dpi_btn.set_tooltip_text(Some("App DPI / Display Scale (Ctrl++ / Ctrl+− / Ctrl+Shift+0)"));
    let dpi_btn_lbl = gtk4::Label::new(Some(&format!("{:.0}%", init_scale * 100.0)));
    dpi_btn.set_child(Some(&dpi_btn_lbl));
    let dpi_pop = gtk4::Popover::new();
    dpi_btn.set_popover(Some(&dpi_pop));

    // Graphics / Motion profile button (GPU Fluid -> Turbo -> Reduced)
    let mode_btn = gtk4::Button::new();
    mode_btn.add_css_class("mode-toggle-gpu");
    mode_btn.set_tooltip_text(Some("Cycle motion mode: GPU Fluid → Turbo Low-Power → Reduced Motion (Ctrl+T)"));

    // Dynamic Panel / Window Resize Presets Menu
    let panel_menu_btn = gtk4::MenuButton::new();
    panel_menu_btn.add_css_class("win-ctrl-btn");
    panel_menu_btn.set_icon_name("view-more-symbolic");
    panel_menu_btn.set_tooltip_text(Some("Window resize presets, fullscreen, sidebar & display options"));
    let panel_pop = gtk4::Popover::new();
    panel_menu_btn.set_popover(Some(&panel_pop));

    // Integrated Window Control Buttons (Reduce / Resize / Exit)
    let win_ctrl_group = gtk4::Box::new(gtk4::Orientation::Horizontal, 3);
    win_ctrl_group.add_css_class("win-ctrl-group");
    win_ctrl_group.set_valign(gtk4::Align::Center);

    let min_btn = gtk4::Button::from_icon_name("window-minimize-symbolic");
    min_btn.add_css_class("win-ctrl-btn");
    min_btn.set_tooltip_text(Some("Reduce / Minimize window"));

    let max_btn = gtk4::Button::from_icon_name("window-maximize-symbolic");
    max_btn.add_css_class("win-ctrl-btn");
    max_btn.set_tooltip_text(Some("Maximize / Restore window (double-click top bar)"));

    let close_btn = gtk4::Button::from_icon_name("window-close-symbolic");
    close_btn.add_css_class("win-ctrl-btn");
    close_btn.add_css_class("win-ctrl-close");
    close_btn.set_tooltip_text(Some("Exit Chronogram"));

    win_ctrl_group.append(&min_btn);
    win_ctrl_group.append(&max_btn);
    win_ctrl_group.append(&close_btn);

    topbar.append(&sidebar_toggle_btn);
    topbar.append(&view_title);
    topbar.append(&view_pill);
    topbar.append(&top_sp);
    topbar.append(&scope_btn);
    topbar.append(&otd_btn);
    topbar.append(&dpi_btn);
    topbar.append(&mode_btn);
    topbar.append(&panel_menu_btn);
    topbar.append(&win_ctrl_group);
    right_col.append(&topbar_handle);

    // === CONDITIONAL TEMPORAL / INTERVAL BAR (hidden in Full History!) ===
    let tm_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    tm_bar.add_css_class("tm-bar");
    tm_bar.set_visible(false);

    let tm_prev_active = gtk4::Button::with_label("◀ Active");
    tm_prev_active.add_css_class("tm-step-btn");
    let tm_prev_day = gtk4::Button::from_icon_name("go-previous-symbolic");
    tm_prev_day.add_css_class("tm-step-btn");
    let tm_date_lbl = gtk4::Label::new(Some("—"));
    tm_date_lbl.add_css_class("tm-date-btn");
    let tm_next_day = gtk4::Button::from_icon_name("go-next-symbolic");
    tm_next_day.add_css_class("tm-step-btn");
    let tm_next_active = gtk4::Button::with_label("Active ▶");
    tm_next_active.add_css_class("tm-step-btn");
    let tm_scope_toggle = gtk4::Button::with_label("Exact Day");
    tm_scope_toggle.add_css_class("tm-step-btn");
    let tm_scrubber = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.0, 100.0, 1.0);
    tm_scrubber.set_hexpand(true);
    tm_scrubber.set_draw_value(false);
    let tm_summary = gtk4::Label::new(Some(""));
    tm_summary.add_css_class("tm-chip");
    let tm_reset_btn = gtk4::Button::with_label("Full History ✕");
    tm_reset_btn.add_css_class("tm-step-btn");

    tm_bar.append(&tm_prev_active);
    tm_bar.append(&tm_prev_day);
    tm_bar.append(&tm_date_lbl);
    tm_bar.append(&tm_next_day);
    tm_bar.append(&tm_next_active);
    tm_bar.append(&tm_scope_toggle);
    tm_bar.append(&tm_scrubber);
    tm_bar.append(&tm_summary);
    tm_bar.append(&tm_reset_btn);
    right_col.append(&tm_bar);

    // Content stack
    let content_stack = gtk4::Stack::new();
    content_stack.add_css_class("ig-content-stack");
    content_stack.set_hexpand(true);
    content_stack.set_vexpand(true);
    configure_stack_transition(&content_stack, state.borrow().motion_mode());
    right_col.append(&content_stack);

    // Telemetry Status Bar
    let statusbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    statusbar.add_css_class("ig-statusbar");
    let st_gpu_lbl = gtk4::Label::new(Some(""));
    let st_query_lbl = gtk4::Label::new(Some("Query: —"));
    let st_rss_lbl = gtk4::Label::new(Some("RSS: —"));
    let st_thumbs_lbl = gtk4::Label::new(Some("Thumbs: 0"));
    let st_dpi_lbl = gtk4::Label::new(Some(&format!("DPI: {:.0}%", init_scale * 100.0)));
    let st_sp = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    st_sp.set_hexpand(true);
    let st_arch_lbl = gtk4::Label::new(Some("No archive open"));
    st_arch_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    st_arch_lbl.set_max_width_chars(38);
    st_arch_lbl.set_margin_end(6);
    statusbar.append(&st_gpu_lbl);
    statusbar.append(&st_query_lbl);
    statusbar.append(&st_rss_lbl);
    statusbar.append(&st_thumbs_lbl);
    statusbar.append(&st_dpi_lbl);
    statusbar.append(&st_sp);
    statusbar.append(&st_arch_lbl);
    right_col.append(&statusbar);

    // Forward-declared navigation & chrome callbacks
    let on_apply_scope_slot: Rc<RefCell<Option<Rc<dyn Fn(DateScope)>>>> = Rc::new(RefCell::new(None));
    let on_open_thread_slot: Rc<RefCell<Option<Rc<dyn Fn(i64, Option<i32>)>>>> = Rc::new(RefCell::new(None));
    let on_scale_slot: Rc<RefCell<Option<Rc<dyn Fn(f64)>>>> = Rc::new(RefCell::new(None));
    let on_nav_slot: Rc<RefCell<Option<Rc<dyn Fn(AppPage)>>>> = Rc::new(RefCell::new(None));

    let scope_proxy: Rc<dyn Fn(DateScope)> = {
        let s = on_apply_scope_slot.clone();
        Rc::new(move |sc| {
            if let Some(ref f) = *s.borrow() {
                f(sc);
            }
        })
    };
    let jd_proxy: Rc<dyn Fn(i32)> = {
        let sp = scope_proxy.clone();
        Rc::new(move |day| sp(DateScope::SingleDay(day)))
    };
    let ot_proxy: Rc<dyn Fn(i64, Option<i32>)> = {
        let s = on_open_thread_slot.clone();
        Rc::new(move |tid, d| {
            if let Some(ref f) = *s.borrow() {
                f(tid, d);
            }
        })
    };
    let nav_proxy: Rc<dyn Fn(AppPage)> = {
        let s = on_nav_slot.clone();
        Rc::new(move |pg| {
            if let Some(ref f) = *s.borrow() {
                f(pg);
            }
        })
    };
    let scale_proxy: Rc<dyn Fn(f64)> = {
        let s = on_scale_slot.clone();
        Rc::new(move |val| {
            if let Some(ref f) = *s.borrow() {
                f(val);
            }
        })
    };

    let win_gtk: gtk4::Window = win.clone().upcast();
    let feed_view = Rc::new(feed::FeedView::new(win_gtk.clone(), state.clone(), jd_proxy.clone(), ot_proxy.clone(), scope_proxy.clone(), nav_proxy.clone()));
    let search_view = search::SearchView::new(win_gtk.clone(), state.clone(), jd_proxy.clone(), ot_proxy.clone());
    let explore_view = explore::ExploreView::new(win_gtk.clone(), state.clone(), jd_proxy.clone());
    let reels_view = reels::ReelsView::new(state.clone(), jd_proxy.clone());
    let messages_view = messages::MessagesView::new(win_gtk.clone(), state.clone(), jd_proxy.clone());
    let activity_view = activity::ActivityView::new(state.clone(), jd_proxy.clone());
    let insights_view = Rc::new(insights::InsightsView::new(state.clone(), jd_proxy.clone(), ot_proxy.clone()));
    let profile_view = profile::ProfileView::new(win_gtk.clone(), state.clone(), jd_proxy.clone(), scope_proxy.clone());

    bind_scroll_edge(&feed_view.root, &topbar);
    bind_scroll_edge(&profile_view.root, &topbar);

    content_stack.add_named(&feed_view.root, Some("home"));
    content_stack.add_named(&search_view.root, Some("search"));
    content_stack.add_named(&explore_view.root, Some("explore"));
    content_stack.add_named(&reels_view.root, Some("reels"));
    content_stack.add_named(&messages_view.root, Some("messages"));
    content_stack.add_named(&activity_view.root, Some("activity"));
    content_stack.add_named(&insights_view.root, Some("insights"));
    content_stack.add_named(&profile_view.root, Some("profile"));

    // Wire integrated window control buttons
    {
        let w = win.clone();
        min_btn.connect_clicked(move |_| w.minimize());
    }
    {
        let w = win.clone();
        max_btn.connect_clicked(move |_| {
            if w.is_maximized() {
                w.unmaximize();
            } else {
                w.maximize();
            }
        });
    }
    {
        let mb = max_btn.clone();
        win.connect_maximized_notify(move |w| {
            mb.set_icon_name(if w.is_maximized() {
                "window-restore-symbolic"
            } else {
                "window-maximize-symbolic"
            });
        });
    }
    {
        let w = win.clone();
        close_btn.connect_clicked(move |_| w.close());
    }

    // Track responsive window compaction
    let auto_compact = Rc::new(Cell::new(false));
    let narrow_topbar = Rc::new(Cell::new(false));

    let apply_sidebar_layout: Rc<dyn Fn()> = {
        let st_c = state.clone();
        let sb = sidebar.clone();
        let br = brand_row.clone();
        let bt = brand_txt.clone();
        let bd = brand_dot.clone();
        let nws = nav_widgets.clone();
        let fws = footer_widgets.clone();
        let ac = auto_compact.clone();
        let ctrl_btns = vec![
            sidebar_toggle_btn.clone(),
            min_btn.clone(),
            max_btn.clone(),
            close_btn.clone(),
        ];
        Rc::new(move || {
            let (pref_compact, scale) = {
                let st = st_c.borrow();
                (st.sidebar_compact, st.ui_scale)
            };
            let compact = pref_compact || ac.get();
            if compact {
                sb.add_css_class("sidebar-compact");
                sb.set_width_request(theme::px(64, scale).min(78));
                bt.set_visible(false);
                br.set_halign(gtk4::Align::Center);
                br.set_margin_start(0);
            } else {
                sb.remove_css_class("sidebar-compact");
                sb.set_width_request(theme::px(232, scale).min(272));
                bt.set_visible(true);
                br.set_halign(gtk4::Align::Start);
                br.set_margin_start(8);
            }
            bd.set_width_request(theme::px(28, scale));
            bd.set_height_request(theme::px(28, scale));
            let ico_px = theme::px(16, scale);
            let ctrl_px = theme::px(15, scale);
            for cb in &ctrl_btns {
                if let Some(img) = cb.child().and_downcast::<gtk4::Image>() {
                    img.set_pixel_size(ctrl_px);
                }
                cb.set_width_request(theme::px(28, scale));
                cb.set_height_request(theme::px(28, scale));
            }
            for (_, nw) in nws.borrow().iter() {
                nw.label.set_visible(!compact);
                nw.icon.set_pixel_size(ico_px);
                nw.row.set_halign(if compact { gtk4::Align::Center } else { gtk4::Align::Fill });
                nw.btn.set_tooltip_text(Some(nw.text));
            }
            for nw in fws.borrow().iter() {
                nw.label.set_visible(!compact);
                nw.icon.set_pixel_size(ico_px);
                nw.row.set_halign(if compact { gtk4::Align::Center } else { gtk4::Align::Fill });
                nw.btn.set_tooltip_text(Some(nw.text));
            }
        })
    };
    apply_sidebar_layout();

    let toggle_sidebar_pref: Rc<dyn Fn()> = {
        let st_c = state.clone();
        let ac = auto_compact.clone();
        let asl = apply_sidebar_layout.clone();
        Rc::new(move || {
            {
                let mut st = st_c.borrow_mut();
                let next = !(st.sidebar_compact || ac.get());
                ac.set(false);
                st.sidebar_compact = next;
                st.config.sidebar_compact = next;
                let _ = config::save_config(&st.config);
            }
            asl();
        })
    };
    {
        let ts = toggle_sidebar_pref.clone();
        sidebar_toggle_btn.connect_clicked(move |_| ts());
    }

    // Lazy popovers: rebuild content ONLY when opened!
    {
        let st_c = state.clone();
        let sp_cal = scope_proxy.clone();
        let spop_c = scope_pop.clone();
        scope_pop.connect_show(move |pop| {
            let pop_close = pop.clone();
            let sp_inner = sp_cal.clone();
            let cal_widget = archive_calendar::build_archive_calendar_widget(
                st_c.clone(),
                Rc::new(move |sc| {
                    pop_close.popdown();
                    sp_inner(sc);
                }),
                true,
            );
            spop_c.set_child(Some(&cal_widget));
        });
    }
    {
        let st_c = state.clone();
        let jd_otd = jd_proxy.clone();
        otd_pop.connect_show(move |pop| {
            let built = overlays::build_on_this_day_popover(st_c.clone(), jd_otd.clone());
            if let Some(child) = built.child() {
                built.set_child(None::<&gtk4::Widget>);
                pop.set_child(Some(&child));
            }
        });
    }
    {
        let st_c = state.clone();
        let sp_dpi = scale_proxy.clone();
        dpi_pop.connect_show(move |pop| {
            let card = build_dpi_controls_box(st_c.clone(), sp_dpi.clone());
            card.add_css_class("panel-menu-card");
            pop.set_child(Some(&card));
        });
    }

    let scrubber_guard = Rc::new(Cell::new(false));

    let refresh_chrome: Rc<dyn Fn()> = {
        let st_c = state.clone();
        let win_c = win.clone();
        let mode_btn = mode_btn.clone();
        let scope_btn = scope_btn.clone();
        let scope_btn_lbl = scope_btn_lbl.clone();
        let dpi_btn_lbl = dpi_btn_lbl.clone();
        let tm_bar = tm_bar.clone();
        let tm_date_lbl = tm_date_lbl.clone();
        let tm_scope_toggle = tm_scope_toggle.clone();
        let tm_scrubber = tm_scrubber.clone();
        let tm_summary = tm_summary.clone();
        let tm_prev_active = tm_prev_active.clone();
        let tm_prev_day = tm_prev_day.clone();
        let tm_next_day = tm_next_day.clone();
        let tm_next_active = tm_next_active.clone();
        let sg = scrubber_guard.clone();
        let st_gpu_lbl = st_gpu_lbl.clone();
        let st_query_lbl = st_query_lbl.clone();
        let st_rss_lbl = st_rss_lbl.clone();
        let st_thumbs_lbl = st_thumbs_lbl.clone();
        let st_dpi_lbl = st_dpi_lbl.clone();
        let st_arch_lbl = st_arch_lbl.clone();
        let view_title = view_title.clone();
        let view_pill = view_pill.clone();
        let content_stack = content_stack.clone();
        let nt = narrow_topbar.clone();
        Rc::new(move || {
            let (dark, turbo, reduced, scope, q_ms, th_cnt, arch_s, counts, page, n_days, day_idx, gpu_info, mm, scale) = {
                let st = st_c.borrow();
                let anchor = st.date_scope.primary_day().unwrap_or(st.tm_day);
                let di = st.daily_stats.iter().position(|d| d.day_int >= anchor).unwrap_or(0);
                (
                    st.config.dark_theme,
                    st.turbo_mode,
                    st.reduced_motion,
                    st.date_scope,
                    st.last_query_ms,
                    st.thumbs.as_ref().map(|t| t.cached_count()).unwrap_or(0),
                    st.archive_root.to_string_lossy().to_string(),
                    st.counts.clone(),
                    st.current_page,
                    st.daily_stats.len(),
                    di,
                    st.gpu.clone(),
                    st.motion_mode(),
                    st.ui_scale,
                )
            };
            theme::apply_window_classes(&win_c, dark, turbo, !scope.is_all());
            if reduced { win_c.add_css_class("mode-reduced"); } else { win_c.remove_css_class("mode-reduced"); }
            configure_stack_transition(&content_stack, mm);

            dpi_btn_lbl.set_text(&format!("{:.0}%", scale * 100.0));
            st_dpi_lbl.set_text(&format!("DPI: {:.0}%", scale * 100.0));

            // Graphics/Motion pill
            mode_btn.remove_css_class("mode-toggle-gpu");
            mode_btn.remove_css_class("mode-toggle-turbo");
            mode_btn.remove_css_class("mode-toggle-tm");
            let is_narrow = nt.get();
            match mm {
                MotionMode::FluidGpu => {
                    mode_btn.add_css_class("mode-toggle-gpu");
                    mode_btn.set_label(&if is_narrow {
                        "GPU".to_string()
                    } else {
                        format!("GPU · {}", gpu_info.renderer_name.to_uppercase())
                    });
                }
                MotionMode::TurboLowPower => {
                    mode_btn.add_css_class("mode-toggle-turbo");
                    mode_btn.set_label("Turbo");
                }
                MotionMode::ReducedMotion => {
                    mode_btn.add_css_class("mode-toggle-tm");
                    mode_btn.set_label("Reduced");
                }
            }

            // Archive Calendar pill label & highlight
            scope_btn_lbl.set_text(&scope.label());
            scope_btn.remove_css_class("scope-pill-active");
            scope_btn.remove_css_class("scope-pill-tm");
            match scope {
                DateScope::AllHistory => {}
                DateScope::Range { .. } => scope_btn.add_css_class("scope-pill-active"),
                DateScope::SingleDay(_) | DateScope::AsOf(_) => scope_btn.add_css_class("scope-pill-tm"),
            }

            // Temporal / Interval bar
            match scope {
                DateScope::AllHistory => {
                    tm_bar.set_visible(false);
                }
                DateScope::Range { .. } => {
                    tm_bar.set_visible(true);
                    tm_bar.remove_css_class("tm-bar");
                    tm_bar.add_css_class("tm-bar-range");
                    tm_date_lbl.remove_css_class("tm-date-btn");
                    tm_date_lbl.add_css_class("tm-date-btn-range");
                    tm_prev_active.set_visible(false);
                    tm_prev_day.set_visible(false);
                    tm_next_day.set_visible(false);
                    tm_next_active.set_visible(false);
                    tm_scrubber.set_visible(false);
                    tm_scope_toggle.set_visible(false);
                    tm_date_lbl.set_text(&scope.label());
                    if let Some(ref conn) = st_c.borrow().reader {
                        let s = queries::load_scope_summary(conn, scope);
                        tm_summary.set_text(&format!(
                            "{} msgs · {} stories · {} posts · {} saved",
                            format_compact(s.msgs_sent + s.msgs_recv),
                            s.stories,
                            s.posts + s.archived_posts,
                            s.saved
                        ));
                    }
                }
                DateScope::SingleDay(d) | DateScope::AsOf(d) => {
                    tm_bar.set_visible(true);
                    tm_bar.remove_css_class("tm-bar-range");
                    tm_bar.add_css_class("tm-bar");
                    tm_date_lbl.remove_css_class("tm-date-btn-range");
                    tm_date_lbl.add_css_class("tm-date-btn");
                    tm_prev_active.set_visible(true);
                    tm_prev_day.set_visible(true);
                    tm_next_day.set_visible(true);
                    tm_next_active.set_visible(true);
                    tm_scrubber.set_visible(true);
                    tm_scope_toggle.set_visible(true);
                    tm_date_lbl.set_text(&day_int_to_pretty(d));
                    tm_scope_toggle.set_label(if matches!(scope, DateScope::AsOf(_)) {
                        "As Of Day"
                    } else {
                        "Exact Day"
                    });
                    if n_days > 1 {
                        sg.set(true);
                        tm_scrubber.set_range(0.0, (n_days - 1) as f64);
                        tm_scrubber.set_value(day_idx as f64);
                        sg.set(false);
                    }
                    if let Some(ref conn) = st_c.borrow().reader {
                        let ds = queries::get_day_stats(conn, d);
                        tm_summary.set_text(&format!(
                            "{} msgs · {} stories · {} saved · {} likes",
                            ds.msgs_sent + ds.msgs_recv,
                            ds.stories,
                            ds.saved,
                            ds.story_likes
                        ));
                    }
                }
            }

            let (vt, vp) = match page {
                AppPage::Feed => (
                    "Home",
                    format!(
                        "{} stories · {} posts",
                        format_compact(counts.stories),
                        format_compact(counts.posts + counts.archived_posts)
                    ),
                ),
                AppPage::Search => ("Search & Filter", format!("Hybrid FTS5 + Fuzzy · {}", format_compact(counts.messages))),
                AppPage::Explore => ("Explore & Media Vault", format!("{} files · {}", format_compact(counts.media_total), format_bytes(counts.media_bytes))),
                AppPage::Reels => ("Reels", "Video archive".into()),
                AppPage::Messages => ("Messages", format!("{} threads · {} msgs", counts.threads, format_compact(counts.messages))),
                AppPage::Activity => ("Activity & Social", format!("{} followers · {} following", counts.followers, counts.following)),
                AppPage::Insights => ("Insights & Analytics", format!("{} active days", counts.active_days)),
                AppPage::Profile => ("Profile", format!("{} changes", counts.profile_changes)),
            };
            view_title.set_text(vt);
            view_pill.set_text(&vp);
            view_pill.set_visible(!is_narrow);
            st_gpu_lbl.set_text(&gpu::gpu_badge_label(&gpu_info, turbo));
            st_query_lbl.set_text(&format!("Query: {q_ms:.1} ms"));
            st_rss_lbl.set_text(&format!("RSS: {:.0} MB", current_rss_mb()));
            st_thumbs_lbl.set_text(&format!("Thumbs: {th_cnt}"));
            st_arch_lbl.set_text(&arch_s);
        })
    };

    // Wire live DPI scaling callback
    {
        let st_c = state.clone();
        let asl = apply_sidebar_layout.clone();
        let rc = refresh_chrome.clone();
        let fv = feed_view.clone();
        let ev = explore_view.clone();
        let mv = messages_view.clone();
        let pv = profile_view.clone();
        let w_sc = win.clone();
        let ac_sc = auto_compact.clone();
        let nt_sc = narrow_topbar.clone();
        *on_scale_slot.borrow_mut() = Some(Rc::new(move |new_scale: f64| {
            let s = clamp_ui_scale(new_scale);
            {
                let mut st = st_c.borrow_mut();
                st.ui_scale = s;
                st.config.ui_scale = s;
                let _ = config::save_config(&st.config);
            }
            theme::apply_ui_scale(s);
            let ww = w_sc.width();
            if ww > 0 {
                ac_sc.set(ww < theme::px(1240, s));
                nt_sc.set(ww < theme::px(1080, s));
            }
            asl();
            fv.apply_scale(s);
            ev.apply_scale(s);
            mv.apply_scale(s);
            pv.apply_scale(s);
            match st_c.borrow().current_page {
                AppPage::Feed => fv.refresh(),
                AppPage::Profile => pv.refresh(),
                _ => {}
            }
            rc();
        }));
    }

    // Dynamic Panel / Resize Presets Popover (lazy build on show)
    let cycle_motion_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let toggle_theme_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let w_c = win.clone();
        let st_c = state.clone();
        let ts_c = toggle_sidebar_pref.clone();
        let sp_dpi = scale_proxy.clone();
        let cm_s = cycle_motion_slot.clone();
        let tt_s = toggle_theme_slot.clone();
        panel_pop.connect_show(move |pop| {
            let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
            card.add_css_class("panel-menu-card");

            let r_hdr = gtk4::Label::new(Some("Window Size & Mode"));
            r_hdr.add_css_class("heading");
            r_hdr.set_xalign(0.0);
            card.append(&r_hdr);

            let size_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
            for (lbl, ww, wh) in [
                ("Compact", 1060, 680),
                ("Standard", 1400, 880),
                ("Wide", 1680, 980),
            ] {
                let b = gtk4::Button::with_label(lbl);
                b.add_css_class("chip-btn");
                b.set_hexpand(true);
                let wc = w_c.clone();
                let pc = pop.clone();
                b.connect_clicked(move |_| {
                    pc.popdown();
                    if wc.is_fullscreen() {
                        wc.unfullscreen();
                    }
                    if wc.is_maximized() {
                        wc.unmaximize();
                    }
                    wc.set_default_size(ww, wh);
                });
                size_row.append(&b);
            }
            card.append(&size_row);

            let act_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
            let fs_btn = gtk4::Button::with_label(if w_c.is_fullscreen() { "Exit Fullscreen" } else { "Fullscreen (F11)" });
            fs_btn.add_css_class("ig-secondary-btn");
            fs_btn.set_hexpand(true);
            {
                let wc = w_c.clone();
                let pc = pop.clone();
                fs_btn.connect_clicked(move |_| {
                    pc.popdown();
                    if wc.is_fullscreen() { wc.unfullscreen(); } else { wc.fullscreen(); }
                });
            }
            let sb_btn = gtk4::Button::with_label("Toggle Rail");
            sb_btn.add_css_class("ig-secondary-btn");
            {
                let ts = ts_c.clone();
                let pc = pop.clone();
                sb_btn.connect_clicked(move |_| {
                    pc.popdown();
                    ts();
                });
            }
            act_row.append(&fs_btn);
            act_row.append(&sb_btn);
            card.append(&act_row);

            let sep = gtk4::Separator::new(gtk4::Orientation::Horizontal);
            card.append(&sep);

            card.append(&build_dpi_controls_box(st_c.clone(), sp_dpi.clone()));

            let sep2 = gtk4::Separator::new(gtk4::Orientation::Horizontal);
            card.append(&sep2);

            let quick_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let t_btn = gtk4::Button::with_label(if st_c.borrow().config.dark_theme { "Light Theme" } else { "Dark Theme" });
            t_btn.add_css_class("ig-secondary-btn");
            t_btn.set_hexpand(true);
            {
                let tt = tt_s.clone();
                let pc = pop.clone();
                t_btn.connect_clicked(move |_| {
                    pc.popdown();
                    if let Some(ref f) = *tt.borrow() { f(); }
                });
            }
            let m_btn = gtk4::Button::with_label("Cycle Motion");
            m_btn.add_css_class("ig-secondary-btn");
            {
                let cm = cm_s.clone();
                let pc = pop.clone();
                m_btn.connect_clicked(move |_| {
                    pc.popdown();
                    if let Some(ref f) = *cm.borrow() { f(); }
                });
            }
            quick_row.append(&t_btn);
            quick_row.append(&m_btn);
            card.append(&quick_row);

            pop.set_child(Some(&card));
        });
    }

    let refresh_active_page: Rc<dyn Fn()> = {
        let st_c = state.clone();
        let fv = feed_view.clone();
        let ev = explore_view.clone();
        let rv = reels_view.clone();
        let mv = messages_view.clone();
        let av = activity_view.clone();
        let iv = insights_view.clone();
        let pv = profile_view.clone();
        let rc = refresh_chrome.clone();
        Rc::new(move || {
            let page = st_c.borrow().current_page;
            if page != AppPage::Reels {
                rv.stop_playback();
            }
            match page {
                AppPage::Feed => fv.refresh(),
                AppPage::Search => {}
                AppPage::Explore => ev.refresh(),
                AppPage::Reels => rv.refresh(),
                AppPage::Messages => mv.refresh(),
                AppPage::Activity => av.refresh(),
                AppPage::Insights => iv.refresh(),
                AppPage::Profile => pv.refresh(),
            }
            rc();
        })
    };

    let switch_page: Rc<dyn Fn(AppPage, bool)> = {
        let st_c = state.clone();
        let stack = content_stack.clone();
        let nws = nav_widgets.clone();
        let rap = refresh_active_page.clone();
        let sv = search_view.clone();
        Rc::new(move |page: AppPage, from_keyboard: bool| {
            let mm = st_c.borrow().motion_mode();
            if from_keyboard {
                stack.set_transition_type(gtk4::StackTransitionType::None);
            } else {
                configure_stack_transition(&stack, mm);
            }
            st_c.borrow_mut().current_page = page;
            let name = match page {
                AppPage::Feed => "home",
                AppPage::Search => "search",
                AppPage::Explore => "explore",
                AppPage::Reels => "reels",
                AppPage::Messages => "messages",
                AppPage::Activity => "activity",
                AppPage::Insights => "insights",
                AppPage::Profile => "profile",
            };
            stack.set_visible_child_name(name);
            if !from_keyboard
                && let Some(child) = stack.visible_child()
            {
                spring_fade_in(&child, mm);
            }
            for (p, nw) in nws.borrow().iter() {
                if *p == page {
                    nw.btn.add_css_class("nav-active");
                } else {
                    nw.btn.remove_css_class("nav-active");
                }
            }
            rap();
            if page == AppPage::Search {
                sv.focus_input();
            }
        })
    };

    // Wire DateScope application
    {
        let st_c = state.clone();
        let sp = switch_page.clone();
        let rap = refresh_active_page.clone();
        *on_apply_scope_slot.borrow_mut() = Some(Rc::new(move |sc: DateScope| {
            {
                let mut st = st_c.borrow_mut();
                st.date_scope = sc;
                if let Some(d) = sc.primary_day() {
                    st.tm_day = d;
                    st.config.last_time_machine_day = Some(d);
                    let _ = config::save_config(&st.config);
                }
            }
            if st_c.borrow().current_page == AppPage::Insights && matches!(sc, DateScope::SingleDay(_)) {
                sp(AppPage::Feed, false);
            } else {
                rap();
            }
        }));
    }

    // Wire Open-Thread
    {
        let sp = switch_page.clone();
        let mv = messages_view.clone();
        *on_open_thread_slot.borrow_mut() = Some(Rc::new(move |tid: i64, day: Option<i32>| {
            sp(AppPage::Messages, false);
            mv.open_thread_by_id(tid, day);
        }));
    }
    {
        let sp = switch_page.clone();
        *on_nav_slot.borrow_mut() = Some(Rc::new(move |pg: AppPage| {
            sp(pg, false);
        }));
    }

    // Wire sidebar nav buttons
    for (page, nw) in nav_widgets.borrow().iter() {
        let sp = switch_page.clone();
        let p = *page;
        nw.btn.connect_clicked(move |_| sp(p, false));
    }

    // Graphics / Motion profile cycle: Fluid GPU -> Turbo -> Reduced Motion
    let cycle_motion: Rc<dyn Fn()> = {
        let st_c = state.clone();
        let rc = refresh_chrome.clone();
        Rc::new(move || {
            {
                let mut st = st_c.borrow_mut();
                match (st.turbo_mode, st.reduced_motion) {
                    (false, false) => {
                        st.turbo_mode = true;
                        st.reduced_motion = false;
                    }
                    (true, _) => {
                        st.turbo_mode = false;
                        st.reduced_motion = true;
                    }
                    (false, true) => {
                        st.turbo_mode = false;
                        st.reduced_motion = false;
                    }
                }
                st.config.turbo_mode = st.turbo_mode;
                st.config.reduced_motion = st.reduced_motion;
                if let Some(ref tc) = st.thumbs { tc.set_turbo(st.turbo_mode); }
                let _ = config::save_config(&st.config);
            }
            rc();
        })
    };
    *cycle_motion_slot.borrow_mut() = Some(cycle_motion.clone());
    let cm_btn = cycle_motion.clone();
    mode_btn.connect_clicked(move |_| cm_btn());

    // Temporal bar controls
    {
        let st_c = state.clone();
        let sp = scope_proxy.clone();
        tm_prev_active.connect_clicked(move |_| {
            let next = {
                let st = st_c.borrow();
                let d = st.date_scope.primary_day().unwrap_or(st.tm_day);
                st.reader.as_ref().and_then(|c| queries::adjacent_active_day(c, d, false))
            };
            if let Some(d) = next {
                let is_asof = matches!(st_c.borrow().date_scope, DateScope::AsOf(_));
                sp(if is_asof { DateScope::AsOf(d) } else { DateScope::SingleDay(d) });
            }
        });
    }
    {
        let st_c = state.clone();
        let sp = scope_proxy.clone();
        tm_next_active.connect_clicked(move |_| {
            let next = {
                let st = st_c.borrow();
                let d = st.date_scope.primary_day().unwrap_or(st.tm_day);
                st.reader.as_ref().and_then(|c| queries::adjacent_active_day(c, d, true))
            };
            if let Some(d) = next {
                let is_asof = matches!(st_c.borrow().date_scope, DateScope::AsOf(_));
                sp(if is_asof { DateScope::AsOf(d) } else { DateScope::SingleDay(d) });
            }
        });
    }
    {
        let st_c = state.clone();
        let sp = scope_proxy.clone();
        tm_prev_day.connect_clicked(move |_| {
            let d = archive_calendar::shift_day(st_c.borrow().date_scope.primary_day().unwrap_or(st_c.borrow().tm_day), -1);
            sp(if matches!(st_c.borrow().date_scope, DateScope::AsOf(_)) { DateScope::AsOf(d) } else { DateScope::SingleDay(d) });
        });
    }
    {
        let st_c = state.clone();
        let sp = scope_proxy.clone();
        tm_next_day.connect_clicked(move |_| {
            let d = archive_calendar::shift_day(st_c.borrow().date_scope.primary_day().unwrap_or(st_c.borrow().tm_day), 1);
            sp(if matches!(st_c.borrow().date_scope, DateScope::AsOf(_)) { DateScope::AsOf(d) } else { DateScope::SingleDay(d) });
        });
    }
    {
        let st_c = state.clone();
        let sp = scope_proxy.clone();
        tm_scope_toggle.connect_clicked(move |_| {
            let sc = st_c.borrow().date_scope;
            match sc {
                DateScope::SingleDay(d) => sp(DateScope::AsOf(d)),
                DateScope::AsOf(d) => sp(DateScope::SingleDay(d)),
                _ => {}
            }
        });
    }
    {
        let sp = scope_proxy.clone();
        tm_reset_btn.connect_clicked(move |_| sp(DateScope::AllHistory));
    }
    {
        let st_c = state.clone();
        let sg = scrubber_guard.clone();
        let rap = refresh_active_page.clone();
        tm_scrubber.connect_value_changed(move |sc| {
            if sg.get() { return; }
            let idx = sc.value().round() as usize;
            let day_opt = st_c.borrow().daily_stats.get(idx).map(|d| d.day_int);
            if let Some(d) = day_opt {
                {
                    let mut st = st_c.borrow_mut();
                    st.tm_day = d;
                    st.date_scope = if matches!(st.date_scope, DateScope::AsOf(_)) {
                        DateScope::AsOf(d)
                    } else {
                        DateScope::SingleDay(d)
                    };
                }
                rap();
            }
        });
    }

    // Appearance toggle
    let toggle_theme: Rc<dyn Fn()> = {
        let st_c = state.clone();
        let rap = refresh_active_page.clone();
        Rc::new(move || {
            {
                let mut st = st_c.borrow_mut();
                st.config.dark_theme = !st.config.dark_theme;
                let _ = config::save_config(&st.config);
            }
            rap();
        })
    };
    *toggle_theme_slot.borrow_mut() = Some(toggle_theme.clone());
    let tt_btn = toggle_theme.clone();
    theme_btn.connect_clicked(move |_| tt_btn());

    // Background Archive Loader
    let load_archive_fn_slot: Rc<RefCell<Option<Rc<dyn Fn(PathBuf, bool)>>>> = Rc::new(RefCell::new(None));
    let load_archive_proxy: Rc<dyn Fn(PathBuf, bool)> = {
        let s = load_archive_fn_slot.clone();
        Rc::new(move |p, rebuild| {
            if let Some(ref f) = *s.borrow() {
                f(p, rebuild);
            }
        })
    };

    {
        let st_c = state.clone();
        let root_stack = root_stack.clone();
        let welcome_c = welcome.clone();
        let sp = switch_page.clone();
        *load_archive_fn_slot.borrow_mut() = Some(Rc::new(move |root_path: PathBuf, rebuild: bool| {
            if !root_path.is_dir() { return; }
            let db_path = config::db_path_for(&root_path);
            let need_ingest = rebuild || !db::is_archive_indexed(&db_path);

            let finish = {
                let st_c = st_c.clone();
                let root_stack = root_stack.clone();
                let welcome_c = welcome_c.clone();
                let sp = sp.clone();
                let rp = root_path.clone();
                let dp = db_path.clone();
                Rc::new(move || {
                    let Ok(reader) = db::open_reader(&dp) else {
                        welcome_c.set_idle();
                        return;
                    };
                    let meta = queries::load_archive_meta(&reader);
                    let counts = queries::load_archive_counts(&reader);
                    let days = queries::load_daily_stats(&reader);
                    {
                        let mut st = st_c.borrow_mut();
                        if let Some(old_t) = st.thumbs.take() {
                            old_t.shutdown();
                        }
                        st.thumbs = Some(ThumbCache::new(&rp, st.turbo_mode));
                        st.archive_root = rp.clone();
                        st.db_path = dp.clone();
                        config::add_recent(&mut st.config, &rp);
                        let _ = config::save_config(&st.config);
                        if st.tm_day <= 0 || st.tm_day < meta.first_day_int || st.tm_day > meta.last_day_int {
                            st.tm_day = meta.last_day_int;
                        }
                        st.meta = meta;
                        st.counts = counts;
                        st.daily_stats = days;
                        st.reader = Some(reader);
                    }
                    welcome_c.set_idle();
                    root_stack.set_visible_child_name("app");
                    let start_page = st_c.borrow().current_page;
                    sp(start_page, true);
                })
            };

            if !need_ingest {
                finish();
                return;
            }

            root_stack.set_visible_child_name("welcome");
            welcome_c.set_progress(&IngestProgress {
                stage: "Starting indexer...".into(),
                current: 0,
                total: 6,
                detail: root_path.to_string_lossy().to_string(),
                ..Default::default()
            });

            let shared_prog = Arc::new(Mutex::new(IngestProgress::default()));
            let sp_bg = Arc::clone(&shared_prog);
            let rp_bg = root_path.clone();
            let dp_bg = db_path.clone();
            thread::spawn(move || {
                let res = parser::ingest_archive(&rp_bg, &dp_bg, rebuild, |p| {
                    if let Ok(mut g) = sp_bg.lock() { *g = p; }
                });
                if let Ok(mut g) = sp_bg.lock() {
                    if let Err(e) = res {
                        g.error = Some(e.to_string());
                        g.stage = "Error".into();
                        g.detail = e.to_string();
                    }
                    g.done = true;
                }
            });

            let wc = welcome_c.clone();
            let fin = finish.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                let snap = shared_prog.lock().ok().map(|g| g.clone());
                if let Some(p) = snap {
                    wc.set_progress(&p);
                    if p.done {
                        if p.error.is_none() {
                            fin();
                        } else {
                            wc.pick_btn.set_sensitive(true);
                        }
                        return glib::ControlFlow::Break;
                    }
                }
                glib::ControlFlow::Continue
            });
        }));
    }

    let open_folder_dialog: Rc<dyn Fn()> = {
        let win_c = win.clone();
        let la = load_archive_proxy.clone();
        Rc::new(move || {
            let dlg = gtk4::FileDialog::builder()
                .title("Select Instagram Export Folder")
                .modal(true)
                .build();
            let la_c = la.clone();
            dlg.select_folder(Some(&win_c), gtk4::gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res
                    && let Some(path) = file.path()
                {
                    la_c(path, false);
                }
            });
        })
    };

    let ofd_w = open_folder_dialog.clone();
    welcome.pick_btn.connect_clicked(move |_| ofd_w());

    {
        let par = win_gtk.clone();
        let st_c = state.clone();
        let jd = jd_proxy.clone();
        let ot = ot_proxy.clone();
        bm_btn.connect_clicked(move |_| {
            overlays::show_bookmarks_dialog(&par, st_c.clone(), jd.clone(), ot.clone());
        });
    }
    {
        let par = win_gtk.clone();
        let st_c = state.clone();
        let ofd = open_folder_dialog.clone();
        let la_reb = load_archive_proxy.clone();
        let la_sw = load_archive_proxy.clone();
        let sp_dpi = scale_proxy.clone();
        arch_btn.connect_clicked(move |_| {
            let st_r = st_c.clone();
            let lr = la_reb.clone();
            let lsw = la_sw.clone();
            overlays::show_archive_manager(
                &par,
                st_c.clone(),
                ofd.clone(),
                Rc::new(move || {
                    let rp = st_r.borrow().archive_root.clone();
                    lr(rp, true);
                }),
                Rc::new(move |path_str| lsw(PathBuf::from(path_str), false)),
                sp_dpi.clone(),
            );
        });
    }

    // Keyboard shortcuts (instant transitions!)
    let key = gtk4::EventControllerKey::new();
    let sp_k = switch_page.clone();
    let cm_k = cycle_motion.clone();
    let th_k = toggle_theme.clone();
    let sc_k = scope_proxy.clone();
    let ts_k = toggle_sidebar_pref.clone();
    let dpi_k = scale_proxy.clone();
    let st_k = state.clone();
    let w_k = win.clone();
    key.connect_key_pressed(move |_, k, _, mods| {
        let ctrl = mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
        let alt = mods.contains(gtk4::gdk::ModifierType::ALT_MASK);
        let shift = mods.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
        if k == gtk4::gdk::Key::F11 {
            if w_k.is_fullscreen() { w_k.unfullscreen(); } else { w_k.fullscreen(); }
            return glib::Propagation::Stop;
        }
        if ctrl && k == gtk4::gdk::Key::k {
            sp_k(AppPage::Search, true);
            return glib::Propagation::Stop;
        }
        if ctrl && k == gtk4::gdk::Key::b {
            ts_k();
            return glib::Propagation::Stop;
        }
        if ctrl && k == gtk4::gdk::Key::t {
            cm_k();
            return glib::Propagation::Stop;
        }
        if ctrl && k == gtk4::gdk::Key::d {
            th_k();
            return glib::Propagation::Stop;
        }
        if ctrl && (k == gtk4::gdk::Key::plus || k == gtk4::gdk::Key::equal || k == gtk4::gdk::Key::KP_Add) {
            dpi_k(st_k.borrow().ui_scale + 0.10);
            return glib::Propagation::Stop;
        }
        if ctrl && (k == gtk4::gdk::Key::minus || k == gtk4::gdk::Key::KP_Subtract) {
            dpi_k(st_k.borrow().ui_scale - 0.10);
            return glib::Propagation::Stop;
        }
        if ctrl && (k == gtk4::gdk::Key::parenright || (shift && k == gtk4::gdk::Key::_0)) {
            dpi_k(1.0);
            return glib::Propagation::Stop;
        }
        if ctrl && k == gtk4::gdk::Key::_0 {
            sc_k(DateScope::AllHistory);
            return glib::Propagation::Stop;
        }
        if alt {
            match k {
                gtk4::gdk::Key::_1 => { sp_k(AppPage::Feed, true); return glib::Propagation::Stop; }
                gtk4::gdk::Key::_2 => { sp_k(AppPage::Search, true); return glib::Propagation::Stop; }
                gtk4::gdk::Key::_3 => { sp_k(AppPage::Explore, true); return glib::Propagation::Stop; }
                gtk4::gdk::Key::_4 => { sp_k(AppPage::Reels, true); return glib::Propagation::Stop; }
                gtk4::gdk::Key::_5 => { sp_k(AppPage::Messages, true); return glib::Propagation::Stop; }
                gtk4::gdk::Key::_6 => { sp_k(AppPage::Activity, true); return glib::Propagation::Stop; }
                gtk4::gdk::Key::_7 => { sp_k(AppPage::Insights, true); return glib::Propagation::Stop; }
                gtk4::gdk::Key::_8 => { sp_k(AppPage::Profile, true); return glib::Propagation::Stop; }
                _ => {}
            }
        }
        glib::Propagation::Proceed
    });
    win.add_controller(key);

    // Lightweight responsive width observer (scale-aware breakpoints!)
    {
        let w_obs = win.clone();
        let st_obs = state.clone();
        let ac = auto_compact.clone();
        let nt = narrow_topbar.clone();
        let asl = apply_sidebar_layout.clone();
        let rc = refresh_chrome.clone();
        let last_key = Cell::new((0i32, 0i32));
        glib::timeout_add_local(std::time::Duration::from_millis(220), move || {
            let ww = w_obs.width();
            let s = st_obs.borrow().ui_scale;
            let key = (ww, (s * 100.0).round() as i32);
            if ww > 0 && key != last_key.get() {
                last_key.set(key);
                let want_ac = ww < theme::px(1240, s);
                let want_nt = ww < theme::px(1080, s);
                let mut changed = false;
                if want_ac != ac.get() {
                    ac.set(want_ac);
                    asl();
                    changed = true;
                }
                if want_nt != nt.get() {
                    nt.set(want_nt);
                    changed = true;
                }
                if changed {
                    rc();
                }
            }
            glib::ControlFlow::Continue
        });
    }

    let st_close = state.clone();
    win.connect_close_request(move |_| {
        st_close.borrow().player.borrow_mut().stop();
        if let Some(ref tc) = st_close.borrow().thumbs {
            tc.shutdown();
        }
        glib::Propagation::Proceed
    });

    let st_tel = state.clone();
    let rss_l = st_rss_lbl.clone();
    let th_l = st_thumbs_lbl.clone();
    glib::timeout_add_local(std::time::Duration::from_secs(2), move || {
        rss_l.set_text(&format!("RSS: {:.0} MB", current_rss_mb()));
        let cnt = st_tel.borrow().thumbs.as_ref().map(|t| t.cached_count()).unwrap_or(0);
        th_l.set_text(&format!("Thumbs: {cnt}"));
        glib::ControlFlow::Continue
    });

    let auto_open = {
        let ar = state.borrow().archive_root.clone();
        ar.is_dir().then_some(ar)
    };
    if let Some(path) = auto_open {
        load_archive_proxy(path, false);
    } else {
        root_stack.set_visible_child_name("welcome");
    }

    win.present();
}
