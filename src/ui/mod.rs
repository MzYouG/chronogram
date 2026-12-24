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

use crate::config::{self, AppConfig, current_rss_mb};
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
use std::path::{Path, PathBuf};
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
        start_page: AppPage,
        gpu: GpuInfo,
    ) -> Self {
        let cfg = config::load_config();
        let turbo_mode = force_turbo.unwrap_or(cfg.turbo_mode);
        let reduced_motion = cfg.reduced_motion;
        let date_scope = if let Some((a, b)) = start_range {
            DateScope::Range { from: a, to: b }
        } else if let Some(d) = start_day {
            DateScope::SingleDay(d)
        } else {
            // Default to FULL HISTORY as requested!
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

fn make_nav_button(icon_name: &str, label: &str) -> gtk4::Button {
    let b = gtk4::Button::new();
    b.add_css_class("nav-btn");
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let ico = gtk4::Image::from_icon_name(icon_name);
    ico.set_pixel_size(16);
    let lbl = gtk4::Label::new(Some(label));
    lbl.set_xalign(0.0);
    lbl.set_hexpand(true);
    row.append(&ico);
    row.append(&lbl);
    b.set_child(Some(&row));
    b
}

pub fn build_and_run_window(
    app: &libadwaita::Application,
    initial_archive: Option<PathBuf>,
    start_day: Option<i32>,
    start_range: Option<(i32, i32)>,
    force_turbo: Option<bool>,
    start_page: AppPage,
    gpu: GpuInfo,
) {
    theme::install_css();

    let state = Rc::new(RefCell::new(AppState::new(
        initial_archive,
        start_day,
        start_range,
        force_turbo,
        start_page,
        gpu,
    )));

    let win = libadwaita::ApplicationWindow::builder()
        .application(app)
        .title("Chronogram")
        .default_width(1400)
        .default_height(880)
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

    let default_insta = PathBuf::from("/home/youg/Insta");
    let welcome = Rc::new(welcome::build_welcome_view(default_insta.is_dir()));
    root_stack.add_named(&welcome.root, Some("welcome"));

    let shell = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    shell.add_css_class("ig-shell");
    root_stack.add_named(&shell, Some("app"));

    // === LEFT SIDEBAR (Crisp Apple-grade vector symbolic icons!) ===
    let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    sidebar.add_css_class("ig-sidebar");
    sidebar.set_width_request(214);

    let brand_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    brand_row.set_margin_start(8);
    brand_row.set_margin_top(4);
    brand_row.set_margin_bottom(16);
    let brand_dot = gtk4::Label::new(Some("C"));
    brand_dot.add_css_class("ig-brand-dot");
    brand_dot.set_width_request(28);
    brand_dot.set_height_request(28);
    let brand_txt = gtk4::Label::new(Some("Chronogram"));
    brand_txt.add_css_class("ig-wordmark");
    brand_row.append(&brand_dot);
    brand_row.append(&brand_txt);
    sidebar.append(&brand_row);

    let nav_specs: &[(AppPage, &str, &str)] = &[
        (AppPage::Feed, "go-home-symbolic", "Home"),
        (AppPage::Search, "system-search-symbolic", "Search"),
        (AppPage::Explore, "view-grid-symbolic", "Explore Vault"),
        (AppPage::Reels, "media-playback-start-symbolic", "Reels"),
        (AppPage::Messages, "mail-unread-symbolic", "Messages"),
        (AppPage::Activity, "starred-symbolic", "Activity"),
        (AppPage::Insights, "preferences-system-time-symbolic", "Insights"),
        (AppPage::Profile, "avatar-default-symbolic", "Profile"),
    ];
    let nav_buttons: Rc<RefCell<Vec<(AppPage, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for &(page, icon, label) in nav_specs {
        let b = make_nav_button(icon, label);
        if page == start_page {
            b.add_css_class("nav-active");
        }
        sidebar.append(&b);
        nav_buttons.borrow_mut().push((page, b));
    }

    let side_spacer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    side_spacer.set_vexpand(true);
    sidebar.append(&side_spacer);

    let bm_btn = make_nav_button("user-bookmarks-symbolic", "Bookmarks");
    let arch_btn = make_nav_button("folder-symbolic", "Archive & GPU");
    let theme_btn = make_nav_button("weather-clear-night-symbolic", "Appearance");
    sidebar.append(&bm_btn);
    sidebar.append(&arch_btn);
    sidebar.append(&theme_btn);
    shell.append(&sidebar);

    // === MAIN RIGHT AREA ===
    let right_col = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    right_col.add_css_class("ig-main-area");
    right_col.set_hexpand(true);
    right_col.set_vexpand(true);
    shell.append(&right_col);

    // Top Floating Chrome Bar
    let topbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    topbar.add_css_class("ig-topbar");
    let view_title = gtk4::Label::new(Some("Home"));
    view_title.add_css_class("ig-view-title");
    let view_pill = gtk4::Label::new(Some(""));
    view_pill.add_css_class("ig-pill");
    let top_sp = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    top_sp.set_hexpand(true);

    // Global Archive Calendar / Date Interval Picker pill!
    let scope_btn = gtk4::MenuButton::new();
    scope_btn.add_css_class("scope-pill");
    scope_btn.set_tooltip_text(Some("Full History by default — pick a single day, interval, or As-Of snapshot"));
    let scope_btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    scope_btn_row.append(&gtk4::Image::from_icon_name("x-office-calendar-symbolic"));
    let scope_btn_lbl = gtk4::Label::new(Some("Full History"));
    scope_btn_row.append(&scope_btn_lbl);
    scope_btn.set_child(Some(&scope_btn_row));

    // "On This Day" Memories Bell popover!
    let otd_btn = gtk4::MenuButton::new();
    otd_btn.add_css_class("ig-secondary-btn");
    otd_btn.set_icon_name("alarm-symbolic");
    otd_btn.set_tooltip_text(Some("On This Day memories across your history"));

    // Graphics / Motion profile button (GPU Fluid -> Turbo -> Reduced)
    let mode_btn = gtk4::Button::new();
    mode_btn.add_css_class("mode-toggle-gpu");
    mode_btn.set_tooltip_text(Some("Cycle motion mode: GPU Fluid → Turbo Low-Power → Reduced Motion (Ctrl+T)"));

    topbar.append(&view_title);
    topbar.append(&view_pill);
    topbar.append(&top_sp);
    topbar.append(&scope_btn);
    topbar.append(&otd_btn);
    topbar.append(&mode_btn);
    right_col.append(&topbar);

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

    // Content stack (GPU crossfade in Fluid mode, instant in Turbo/keyboard!)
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
    let st_sp = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    st_sp.set_hexpand(true);
    let st_arch_lbl = gtk4::Label::new(Some("No archive open"));
    st_arch_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    statusbar.append(&st_gpu_lbl);
    statusbar.append(&st_query_lbl);
    statusbar.append(&st_rss_lbl);
    statusbar.append(&st_thumbs_lbl);
    statusbar.append(&st_sp);
    statusbar.append(&st_arch_lbl);
    right_col.append(&statusbar);

    // Forward-declared navigation callbacks
    let on_apply_scope_slot: Rc<RefCell<Option<Rc<dyn Fn(DateScope)>>>> = Rc::new(RefCell::new(None));
    let on_open_thread_slot: Rc<RefCell<Option<Rc<dyn Fn(i64, Option<i32>)>>>> = Rc::new(RefCell::new(None));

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

    let win_gtk: gtk4::Window = win.clone().upcast();
    let feed_view = Rc::new(feed::FeedView::new(win_gtk.clone(), state.clone(), jd_proxy.clone(), ot_proxy.clone(), scope_proxy.clone()));
    let search_view = search::SearchView::new(win_gtk.clone(), state.clone(), jd_proxy.clone(), ot_proxy.clone());
    let explore_view = explore::ExploreView::new(win_gtk.clone(), state.clone(), jd_proxy.clone());
    let reels_view = reels::ReelsView::new(state.clone(), jd_proxy.clone());
    let messages_view = messages::MessagesView::new(win_gtk.clone(), state.clone(), jd_proxy.clone());
    let activity_view = activity::ActivityView::new(state.clone(), jd_proxy.clone());
    let insights_view = Rc::new(insights::InsightsView::new(state.clone(), jd_proxy.clone(), ot_proxy.clone()));
    let profile_view = profile::ProfileView::new(win_gtk.clone(), state.clone(), jd_proxy.clone(), scope_proxy.clone());

    content_stack.add_named(&feed_view.root, Some("home"));
    content_stack.add_named(&search_view.root, Some("search"));
    content_stack.add_named(&explore_view.root, Some("explore"));
    content_stack.add_named(&reels_view.root, Some("reels"));
    content_stack.add_named(&messages_view.root, Some("messages"));
    content_stack.add_named(&activity_view.root, Some("activity"));
    content_stack.add_named(&insights_view.root, Some("insights"));
    content_stack.add_named(&profile_view.root, Some("profile"));

    let scrubber_guard = Rc::new(Cell::new(false));

    let refresh_chrome: Rc<dyn Fn()> = {
        let st_c = state.clone();
        let win_c = win.clone();
        let mode_btn = mode_btn.clone();
        let scope_btn = scope_btn.clone();
        let scope_btn_lbl = scope_btn_lbl.clone();
        let otd_btn = otd_btn.clone();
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
        let st_arch_lbl = st_arch_lbl.clone();
        let view_title = view_title.clone();
        let view_pill = view_pill.clone();
        let content_stack = content_stack.clone();
        let sp_cal = scope_proxy.clone();
        let jd_otd = jd_proxy.clone();
        Rc::new(move || {
            let (dark, turbo, reduced, scope, q_ms, th_cnt, arch_s, counts, page, n_days, day_idx, gpu_info, mm) = {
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
                )
            };
            theme::apply_window_classes(&win_c, dark, turbo, !scope.is_all());
            if reduced { win_c.add_css_class("mode-reduced"); } else { win_c.remove_css_class("mode-reduced"); }
            configure_stack_transition(&content_stack, mm);

            // Graphics/Motion pill
            mode_btn.remove_css_class("mode-toggle-gpu");
            mode_btn.remove_css_class("mode-toggle-turbo");
            mode_btn.remove_css_class("mode-toggle-tm");
            match mm {
                MotionMode::FluidGpu => {
                    mode_btn.add_css_class("mode-toggle-gpu");
                    mode_btn.set_label(&format!("GPU · {}", gpu_info.renderer_name.to_uppercase()));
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

            // Archive Calendar popover button
            scope_btn_lbl.set_text(&scope.label());
            scope_btn.remove_css_class("scope-pill-active");
            scope_btn.remove_css_class("scope-pill-tm");
            match scope {
                DateScope::AllHistory => {}
                DateScope::Range { .. } => scope_btn.add_css_class("scope-pill-active"),
                DateScope::SingleDay(_) | DateScope::AsOf(_) => scope_btn.add_css_class("scope-pill-tm"),
            }
            let pop = gtk4::Popover::new();
            let pop_c = pop.clone();
            let sp_inner = sp_cal.clone();
            let cal_widget = archive_calendar::build_archive_calendar_widget(
                st_c.clone(),
                Rc::new(move |sc| {
                    pop_c.popdown();
                    sp_inner(sc);
                }),
                true,
            );
            pop.set_child(Some(&cal_widget));
            scope_btn.set_popover(Some(&pop));

            // On This Day Bell popover
            let otd_pop = overlays::build_on_this_day_popover(st_c.clone(), jd_otd.clone());
            otd_btn.set_popover(Some(&otd_pop));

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
                AppPage::Feed => ("Home", format!("{} stories · {} posts", counts.stories, counts.posts + counts.archived_posts)),
                AppPage::Search => ("Search & Filter", format!("{} indexed msgs", format_compact(counts.messages))),
                AppPage::Explore => ("Explore & Media Vault", format!("{} files · {}", format_compact(counts.media_total), format_bytes(counts.media_bytes))),
                AppPage::Reels => ("Reels", "Video archive".into()),
                AppPage::Messages => ("Messages", format!("{} threads · {} msgs", counts.threads, format_compact(counts.messages))),
                AppPage::Activity => ("Activity & Social", format!("{} followers · {} following", counts.followers, counts.following)),
                AppPage::Insights => ("Insights & Analytics", format!("{} active days", counts.active_days)),
                AppPage::Profile => ("Profile", format!("{} changes", counts.profile_changes)),
            };
            view_title.set_text(vt);
            view_pill.set_text(&vp);
            st_gpu_lbl.set_text(&gpu::gpu_badge_label(&gpu_info, turbo));
            st_query_lbl.set_text(&format!("Query: {q_ms:.1} ms"));
            st_rss_lbl.set_text(&format!("RSS: {:.0} MB", current_rss_mb()));
            st_thumbs_lbl.set_text(&format!("Thumbs: {th_cnt}"));
            st_arch_lbl.set_text(&arch_s);
        })
    };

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
        let nav_buttons = nav_buttons.clone();
        let rap = refresh_active_page.clone();
        let sv = search_view.clone();
        Rc::new(move |page: AppPage, from_keyboard: bool| {
            let mm = st_c.borrow().motion_mode();
            // Instant on keyboard shortcuts (per animation audit rule #1: 100+ times/day!)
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
            for (p, b) in nav_buttons.borrow().iter() {
                if *p == page { b.add_css_class("nav-active"); } else { b.remove_css_class("nav-active"); }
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

    // Wire sidebar nav buttons
    for (page, btn) in nav_buttons.borrow().iter() {
        let sp = switch_page.clone();
        let p = *page;
        btn.connect_clicked(move |_| sp(p, false));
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
                            wc.default_btn.set_sensitive(true);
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
    let la_def = load_archive_proxy.clone();
    let di_c = default_insta.clone();
    welcome.default_btn.connect_clicked(move |_| la_def(di_c.clone(), false));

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
            );
        });
    }

    // Keyboard shortcuts (instant transitions per AUDIT.md rule #1!)
    let key = gtk4::EventControllerKey::new();
    let sp_k = switch_page.clone();
    let cm_k = cycle_motion.clone();
    let th_k = toggle_theme.clone();
    let sc_k = scope_proxy.clone();
    key.connect_key_pressed(move |_, k, _, mods| {
        let ctrl = mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
        let alt = mods.contains(gtk4::gdk::ModifierType::ALT_MASK);
        if ctrl && k == gtk4::gdk::Key::k {
            sp_k(AppPage::Search, true);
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
        if ar.is_dir() {
            Some(ar)
        } else if Path::new("/home/youg/Insta").is_dir() {
            Some(PathBuf::from("/home/youg/Insta"))
        } else {
            None
        }
    };
    if let Some(path) = auto_open {
        load_archive_proxy(path, false);
    } else {
        root_stack.set_visible_child_name("welcome");
    }

    win.present();
}
