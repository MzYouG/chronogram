use crate::db::queries;
use crate::media::{open_external, open_url};
use crate::media::player::MediaPlayer;
use crate::models::*;
use crate::ui::AppState;
use crate::ui::motion::{spring_fade_in, spring_scroll_to};
use crate::ui::overlays::{LightboxItem, format_duration, show_lightbox};
use crate::ui::theme::make_avatar_monogram;
use gtk4::glib;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const MSG_PAGE: i64 = 120;

pub struct MessagesView {
    pub root: gtk4::Box,
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    threads: Rc<RefCell<Vec<ThreadSummary>>>,
    thread_store: gtk4::StringList,
    active_thread: Rc<RefCell<Option<ThreadSummary>>>,
    cat_filter: Rc<RefCell<String>>,
    sort_by_count: Rc<Cell<bool>>,
    only_media: Rc<Cell<bool>>,
    only_audio: Rc<Cell<bool>>,
    only_groups: Rc<Cell<bool>>,
    thread_search: gtk4::SearchEntry,
    thread_count_lbl: gtk4::Label,
    left_pane: gtk4::Box,
    left_stack: gtk4::Stack,
    search_results_box: gtk4::Box,
    dm_filter_row: gtk4::Box,
    dm_quick_filter: Rc<RefCell<String>>,
    dm_fuzzy_mode: Rc<Cell<SearchFuzzyMode>>,
    search_debounce: Rc<RefCell<Option<glib::SourceId>>>,

    // Right chat pane
    chat_title_lbl: gtk4::Label,
    chat_sub_lbl: gtk4::Label,
    pin_btn: gtk4::Button,
    info_btn: gtk4::Button,
    cal_btn: gtk4::MenuButton,
    chat_search: gtk4::SearchEntry,
    match_lbl: gtk4::Label,
    match_prev_btn: gtk4::Button,
    match_next_btn: gtk4::Button,
    match_hits: Rc<RefCell<Vec<(i64, i64)>>>,
    match_idx: Rc<Cell<usize>>,
    highlighted_msg_id: Rc<Cell<Option<i64>>>,
    msg_kind_filter: Rc<RefCell<String>>,
    messages: Rc<RefCell<Vec<MessageRow>>>,
    msg_store: gtk4::StringList,
    msg_list: gtk4::ListView,
    msg_scroll: gtk4::ScrolledWindow,
    chat_stack: gtk4::Stack,
    load_older_btn: gtk4::Button,
    peek_future: Rc<Cell<bool>>,
    peek_btn: gtk4::Button,

    // Slide-in Chat Details / Shared Media Drawer (IG `ⓘ`)
    drawer: gtk4::Box,
    drawer_content: gtk4::Box,
    drawer_tab: Rc<RefCell<String>>,
    drawer_open: Rc<Cell<bool>>,
    on_jump_day: Rc<dyn Fn(i32)>,
}

impl MessagesView {
    pub fn new(
        parent: gtk4::Window,
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
    ) -> Rc<Self> {
        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        root.add_css_class("dm-messages-shell");
        root.set_overflow(gtk4::Overflow::Hidden);
        root.set_margin_start(10);
        root.set_margin_end(10);
        root.set_margin_top(10);
        root.set_margin_bottom(10);
        root.set_hexpand(true);
        root.set_vexpand(true);

        let init_scale = state.borrow().ui_scale;
        // === LEFT PANE: THREAD LIST + UNIFIED MESSAGE-CONTENT SEARCH ===
        let left = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        left.add_css_class("dm-pane-list");
        left.set_width_request(crate::ui::theme::px(404, init_scale).min(460));
        left.set_margin_top(12);
        left.set_margin_bottom(8);

        let l_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        l_hdr.set_margin_start(14);
        l_hdr.set_margin_end(12);
        let dm_lbl = gtk4::Label::new(Some("Direct"));
        dm_lbl.add_css_class("ig-view-title");
        dm_lbl.set_hexpand(true);
        dm_lbl.set_xalign(0.0);
        let thread_count_lbl = gtk4::Label::new(Some("0"));
        thread_count_lbl.add_css_class("ig-pill");
        let sort_btn = gtk4::Button::with_label("Recent");
        sort_btn.add_css_class("chip-btn");
        l_hdr.append(&dm_lbl);
        l_hdr.append(&thread_count_lbl);
        l_hdr.append(&sort_btn);
        left.append(&l_hdr);

        let thread_search = gtk4::SearchEntry::new();
        thread_search.add_css_class("ig-search");
        thread_search.set_placeholder_text(Some("Search people, typos & message content..."));
        thread_search.set_margin_start(10);
        thread_search.set_margin_end(10);
        left.append(&thread_search);

        // Quick search filter strip (shown automatically when typing in DM search)
        let dm_filter_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        dm_filter_row.set_margin_start(10);
        dm_filter_row.set_margin_end(10);
        dm_filter_row.set_visible(false);
        let dm_quick_filter = Rc::new(RefCell::new("all".to_string()));
        let dm_fuzzy_mode = Rc::new(Cell::new(SearchFuzzyMode::Hybrid));
        let dm_qf_refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (k, lbl) in [
            ("all", "All"),
            ("media", "Media"),
            ("audio", "Voice"),
            ("link", "Links"),
            ("sent", "Sent"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if k == "all" { b.add_css_class("chip-active"); }
            dm_filter_row.append(&b);
            dm_qf_refs.borrow_mut().push((k.to_string(), b));
        }
        let dm_fz_btn = gtk4::Button::with_label("~Fuzzy");
        dm_fz_btn.add_css_class("search-seg-btn");
        dm_fz_btn.add_css_class("seg-active");
        dm_fz_btn.set_tooltip_text(Some("Toggle fuzzy typo tolerance"));
        dm_filter_row.append(&dm_fz_btn);
        left.append(&dm_filter_row);

        let t_chip_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let t_chips = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
        t_chips.set_margin_start(10);
        t_chips.set_margin_end(10);
        t_chip_sc.set_child(Some(&t_chips));
        left.append(&t_chip_sc);

        // Stack switches between virtualized thread list and unified search hits (Conversations + Messages)
        let left_stack = gtk4::Stack::new();
        left_stack.set_transition_type(gtk4::StackTransitionType::None);
        left_stack.set_vexpand(true);

        let threads: Rc<RefCell<Vec<ThreadSummary>>> = Rc::new(RefCell::new(Vec::new()));
        let thread_store = gtk4::StringList::new(&[]);
        let t_factory = gtk4::SignalListItemFactory::new();
        t_factory.connect_setup(|_, obj| {
            let li = obj.downcast_ref::<gtk4::ListItem>().unwrap();
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row.add_css_class("dm-thread-row");

            let av_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            av_box.set_valign(gtk4::Align::Center);
            row.append(&av_box);

            let mid = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            mid.set_hexpand(true);
            let top_r = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let name = gtk4::Label::new(None);
            name.set_xalign(0.0);
            name.set_hexpand(true);
            name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            name.add_css_class("heading");
            let date = gtk4::Label::new(None);
            date.add_css_class("ig-muted");
            date.add_css_class("tabular");
            top_r.append(&name);
            top_r.append(&date);

            let bot_r = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let prev = gtk4::Label::new(None);
            prev.set_xalign(0.0);
            prev.set_hexpand(true);
            prev.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            prev.add_css_class("ig-subtitle");
            let cnt = gtk4::Label::new(None);
            cnt.add_css_class("ig-pill");
            bot_r.append(&prev);
            bot_r.append(&cnt);

            mid.append(&top_r);
            mid.append(&bot_r);
            row.append(&mid);
            li.set_child(Some(&row));
        });

        let threads_bind = threads.clone();
        t_factory.connect_bind(move |_, obj| {
            let li = obj.downcast_ref::<gtk4::ListItem>().unwrap();
            let pos = li.position() as usize;
            let Some(row) = li.child().and_downcast::<gtk4::Box>() else { return };
            let Some(av_box) = row.first_child().and_downcast::<gtk4::Box>() else { return };
            let Some(mid) = av_box.next_sibling().and_downcast::<gtk4::Box>() else { return };
            let Some(top_r) = mid.first_child().and_downcast::<gtk4::Box>() else { return };
            let Some(bot_r) = top_r.next_sibling().and_downcast::<gtk4::Box>() else { return };
            let Some(name_l) = top_r.first_child().and_downcast::<gtk4::Label>() else { return };
            let Some(date_l) = name_l.next_sibling().and_downcast::<gtk4::Label>() else { return };
            let Some(prev_l) = bot_r.first_child().and_downcast::<gtk4::Label>() else { return };
            let Some(cnt_l) = prev_l.next_sibling().and_downcast::<gtk4::Label>() else { return };

            while let Some(c) = av_box.first_child() {
                av_box.remove(&c);
            }
            if let Some(t) = threads_bind.borrow().get(pos) {
                av_box.append(&make_avatar_monogram(&t.title, 40));
                name_l.set_text(&format!("{}{}", if t.is_pinned { "● " } else { "" }, t.title));
                date_l.set_text(&day_int_to_short(t.last_day));
                prev_l.set_text(if t.last_preview.is_empty() {
                    if t.is_group { "Group conversation" } else { "Instagram chat" }
                } else {
                    &t.last_preview
                });
                cnt_l.set_text(&format_compact(t.message_count));
            }
        });

        let t_sel = gtk4::SingleSelection::new(Some(thread_store.clone()));
        t_sel.set_autoselect(false);
        t_sel.set_can_unselect(true);
        let t_list = gtk4::ListView::new(Some(t_sel.clone()), Some(t_factory));
        t_list.add_css_class("ig-clean-list");
        let t_sc = gtk4::ScrolledWindow::builder().vexpand(true).build();
        t_sc.set_child(Some(&t_list));
        left_stack.add_named(&t_sc, Some("threads"));

        let sr_sc = gtk4::ScrolledWindow::builder().vexpand(true).build();
        let search_results_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        search_results_box.set_margin_bottom(12);
        sr_sc.set_child(Some(&search_results_box));
        left_stack.add_named(&sr_sc, Some("search"));

        left.append(&left_stack);
        root.append(&left);

        // === CENTER PANE: ACTIVE CHAT ===
        let right = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        right.set_hexpand(true);
        right.set_vexpand(true);

        let chat_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        chat_hdr.add_css_class("dm-chat-header");
        let cinfo = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
        cinfo.set_hexpand(true);
        let chat_title_lbl = gtk4::Label::new(Some("Select a conversation"));
        chat_title_lbl.add_css_class("ig-view-title");
        chat_title_lbl.set_xalign(0.0);
        chat_title_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let chat_sub_lbl = gtk4::Label::new(Some("Search people or message text on the left"));
        chat_sub_lbl.add_css_class("ig-muted");
        chat_sub_lbl.set_xalign(0.0);
        cinfo.append(&chat_title_lbl);
        cinfo.append(&chat_sub_lbl);

        let peek_btn = gtk4::Button::with_label("Show Future");
        peek_btn.add_css_class("chip-btn");
        peek_btn.set_visible(false);

        let chat_search = gtk4::SearchEntry::new();
        chat_search.add_css_class("ig-search");
        chat_search.set_placeholder_text(Some("Find in chat (fuzzy)..."));
        chat_search.set_width_request(crate::ui::theme::px(168, init_scale));

        let match_lbl = gtk4::Label::new(Some(""));
        match_lbl.add_css_class("ig-muted");
        match_lbl.add_css_class("tabular");
        match_lbl.set_visible(false);
        let match_prev_btn = gtk4::Button::from_icon_name("go-up-symbolic");
        match_prev_btn.add_css_class("tm-step-btn");
        match_prev_btn.set_visible(false);
        let match_next_btn = gtk4::Button::from_icon_name("go-down-symbolic");
        match_next_btn.add_css_class("tm-step-btn");
        match_next_btn.set_visible(false);

        let cal_btn = gtk4::MenuButton::new();
        cal_btn.add_css_class("ig-secondary-btn");
        cal_btn.set_icon_name("x-office-calendar-symbolic");
        cal_btn.set_tooltip_text(Some("Jump to a date in this chat"));

        let pin_btn = gtk4::Button::from_icon_name("view-pin-symbolic");
        pin_btn.add_css_class("ig-secondary-btn");
        pin_btn.set_tooltip_text(Some("Pin conversation"));

        let info_btn = gtk4::Button::from_icon_name("dialog-information-symbolic");
        info_btn.add_css_class("ig-secondary-btn");
        info_btn.set_tooltip_text(Some("Chat details & shared media"));

        chat_hdr.append(&cinfo);
        chat_hdr.append(&peek_btn);
        chat_hdr.append(&chat_search);
        chat_hdr.append(&match_prev_btn);
        chat_hdr.append(&match_next_btn);
        chat_hdr.append(&match_lbl);
        chat_hdr.append(&cal_btn);
        chat_hdr.append(&pin_btn);
        chat_hdr.append(&info_btn);
        right.append(&chat_hdr);

        // Message kind filter strip
        let m_filter_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        m_filter_bar.set_margin_start(14);
        m_filter_bar.set_margin_end(14);
        m_filter_bar.set_margin_top(6);
        m_filter_bar.set_margin_bottom(6);
        let load_older_btn = gtk4::Button::with_label("Load Older");
        load_older_btn.add_css_class("ig-secondary-btn");
        load_older_btn.set_visible(false);
        let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        let m_chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
        m_filter_bar.append(&m_chips_box);
        m_filter_bar.append(&spacer);
        m_filter_bar.append(&load_older_btn);
        right.append(&m_filter_bar);

        // Virtualized message stream
        let messages: Rc<RefCell<Vec<MessageRow>>> = Rc::new(RefCell::new(Vec::new()));
        let msg_store = gtk4::StringList::new(&[]);
        let highlighted_msg_id: Rc<Cell<Option<i64>>> = Rc::new(Cell::new(None));

        let m_factory = gtk4::SignalListItemFactory::new();
        m_factory.connect_setup(|_, obj| {
            let li = obj.downcast_ref::<gtk4::ListItem>().unwrap();
            let wrap = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            wrap.set_margin_start(16);
            wrap.set_margin_end(16);
            wrap.set_margin_top(3);
            wrap.set_margin_bottom(3);
            li.set_child(Some(&wrap));
        });

        let msgs_bind = messages.clone();
        let st_bind = state.clone();
        let par_bind = parent.clone();
        let jd_bind = on_jump_day.clone();
        let hl_bind = highlighted_msg_id.clone();
        m_factory.connect_bind(move |_, obj| {
            let li = obj.downcast_ref::<gtk4::ListItem>().unwrap();
            let pos = li.position() as usize;
            let Some(wrap) = li.child().and_downcast::<gtk4::Box>() else { return };
            while let Some(c) = wrap.first_child() {
                wrap.remove(&c);
            }
            let (m_opt, prev_day) = {
                let list = msgs_bind.borrow();
                let m = list.get(pos).cloned();
                let pd = if pos > 0 { list.get(pos - 1).map(|x| x.day_int).unwrap_or(0) } else { 0 };
                (m, pd)
            };
            let Some(m) = m_opt else { return };

            if m.day_int > 0 && m.day_int != prev_day {
                let sep_b = gtk4::Button::with_label(&day_int_to_pretty(m.day_int));
                sep_b.add_css_class("dm-date-sep");
                sep_b.set_has_frame(false);
                sep_b.set_halign(gtk4::Align::Center);
                sep_b.set_tooltip_text(Some("Jump to this day in Time Machine"));
                let jd = jd_bind.clone();
                let d = m.day_int;
                sep_b.connect_clicked(move |_| jd(d));
                wrap.append(&sep_b);
            }

            if m.msg_kind == "call" || m.msg_kind == "system" {
                let pill = gtk4::Label::new(Some(&format!(
                    "{} · {}  {}",
                    if m.msg_kind == "call" { "Call" } else { "•" },
                    m.sender,
                    if !m.call_info.is_empty() { &m.call_info } else { &m.text }
                )));
                pill.add_css_class("dm-system-pill");
                pill.set_halign(gtk4::Align::Center);
                pill.set_wrap(true);
                wrap.append(&pill);
                return;
            }

            let row = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            row.set_halign(if m.is_me { gtk4::Align::End } else { gtk4::Align::Start });

            if !m.is_me && !m.sender.is_empty() {
                let sl = gtk4::Label::new(Some(&m.sender));
                sl.add_css_class("ig-muted");
                sl.set_xalign(0.0);
                sl.set_margin_start(6);
                row.append(&sl);
            }

            let bubble = gtk4::Box::new(gtk4::Orientation::Vertical, 5);
            bubble.add_css_class(if m.is_me { "dm-bubble-me" } else { "dm-bubble-other" });
            if hl_bind.get() == Some(m.id) {
                bubble.add_css_class("dm-bubble-highlight");
            }

            if !m.media_path.is_empty() {
                match m.msg_kind.as_str() {
                    "photo" | "gif" | "sticker" => {
                        let pic = gtk4::Picture::new();
                        pic.set_width_request(248);
                        pic.set_height_request(200);
                        pic.set_can_shrink(true);
                        pic.set_content_fit(gtk4::ContentFit::Cover);
                        pic.set_overflow(gtk4::Overflow::Hidden);
                        if let Some(tc) = st_bind.borrow().thumbs.clone() {
                            let pc = pic.clone();
                            tc.request(&m.media_path, false, 340, move |tex| {
                                if let Some(t) = tex {
                                    pc.set_paintable(Some(&t));
                                }
                            });
                        }
                        let click = gtk4::GestureClick::new();
                        let par_c = par_bind.clone();
                        let st_c = st_bind.clone();
                        let mc = m.clone();
                        let jdc = jd_bind.clone();
                        click.connect_released(move |_, _, _, _| {
                            show_lightbox(
                                &par_c,
                                st_c.clone(),
                                LightboxItem {
                                    abs_path: mc.media_path.clone(),
                                    media_kind: "image".into(),
                                    title: format!("DM Photo — {}", mc.sender),
                                    subtitle: format_ts(mc.ts_sec),
                                    caption: mc.text.clone(),
                                    meta_lines: vec![
                                        ("Thread".into(), mc.thread_title.clone()),
                                        ("Sender".into(), mc.sender.clone()),
                                        ("Date".into(), format_ts(mc.ts_sec)),
                                        ("File".into(), mc.media_path.clone()),
                                    ],
                                    day_int: mc.day_int,
                                    entity_type: "message".into(),
                                    entity_id: mc.id,
                                    is_bookmarked: mc.is_bookmarked,
                                    external_url: String::new(),
                                },
                                jdc.clone(),
                            );
                        });
                        pic.add_controller(click);
                        bubble.append(&pic);
                    }
                    "video" => {
                        let ov = gtk4::Overlay::new();
                        ov.set_overflow(gtk4::Overflow::Hidden);
                        let pic = gtk4::Picture::new();
                        pic.set_width_request(248);
                        pic.set_height_request(200);
                        pic.set_can_shrink(true);
                        pic.set_content_fit(gtk4::ContentFit::Cover);
                        if let Some(tc) = st_bind.borrow().thumbs.clone() {
                            let pc = pic.clone();
                            tc.request(&m.media_path, true, 340, move |tex| {
                                if let Some(t) = tex {
                                    pc.set_paintable(Some(&t));
                                }
                            });
                        }
                        ov.set_child(Some(&pic));
                        let vb = gtk4::Label::new(Some("▶ Play Video"));
                        vb.add_css_class("media-badge");
                        vb.set_halign(gtk4::Align::Center);
                        vb.set_valign(gtk4::Align::Center);
                        ov.add_overlay(&vb);
                        let click = gtk4::GestureClick::new();
                        let par_c = par_bind.clone();
                        let st_c = st_bind.clone();
                        let mc = m.clone();
                        let jdc = jd_bind.clone();
                        click.connect_released(move |_, _, _, _| {
                            show_lightbox(
                                &par_c,
                                st_c.clone(),
                                LightboxItem {
                                    abs_path: mc.media_path.clone(),
                                    media_kind: "video".into(),
                                    title: format!("DM Video — {}", mc.sender),
                                    subtitle: format_ts(mc.ts_sec),
                                    caption: mc.text.clone(),
                                    meta_lines: vec![
                                        ("Thread".into(), mc.thread_title.clone()),
                                        ("Sender".into(), mc.sender.clone()),
                                        ("Date".into(), format_ts(mc.ts_sec)),
                                        ("File".into(), mc.media_path.clone()),
                                    ],
                                    day_int: mc.day_int,
                                    entity_type: "message".into(),
                                    entity_id: mc.id,
                                    is_bookmarked: mc.is_bookmarked,
                                    external_url: String::new(),
                                },
                                jdc.clone(),
                            );
                        });
                        ov.add_controller(click);
                        bubble.append(&ov);
                    }
                    "audio" => {
                        let arow = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        arow.add_css_class("dm-audio-card");
                        let play_b = gtk4::Button::with_label("▶ Voice");
                        play_b.add_css_class("ig-secondary-btn");
                        let dur_l = gtk4::Label::new(Some("0:00"));
                        dur_l.add_css_class("ig-muted");
                        dur_l.add_css_class("tabular");
                        arow.append(&play_b);
                        arow.append(&dur_l);
                        let pr = st_bind.borrow().player.clone();
                        let ap = m.media_path.clone();
                        let pb_c = play_b.clone();
                        let dl_c = dur_l.clone();
                        play_b.connect_clicked(move |_| {
                            if pr.borrow().current_uri() == ap {
                                let p = pr.borrow_mut().toggle_pause();
                                pb_c.set_label(if p { "⏸ Voice" } else { "▶ Voice" });
                                return;
                            }
                            let pb2 = pb_c.clone();
                            let dl2 = dl_c.clone();
                            let cb: Rc<dyn Fn(f64, f64, bool)> = Rc::new(move |pos, dur, ended| {
                                dl2.set_text(&format!("{}/{}", format_duration(pos), format_duration(dur)));
                                if ended {
                                    pb2.set_label("▶ Voice");
                                }
                            });
                            MediaPlayer::play_media(&pr, &ap, None, true, false, Some(cb));
                            pb_c.set_label("⏸ Voice");
                        });
                        bubble.append(&arow);
                    }
                    "file" => {
                        let bn = std::path::Path::new(&m.media_path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Attachment");
                        let fb = gtk4::Button::with_label(&format!("PDF · {bn}"));
                        fb.add_css_class("ig-secondary-btn");
                        let fp = m.media_path.clone();
                        fb.connect_clicked(move |_| open_external(&fp));
                        bubble.append(&fb);
                    }
                    _ => {}
                }
            }

            if !m.share_url.is_empty() {
                let sc = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                sc.add_css_class("dm-share-card");
                let st_txt = if !m.share_title.is_empty() {
                    m.share_title.clone()
                } else {
                    "Shared Instagram Post / Reel".to_string()
                };
                let st_l = gtk4::Label::new(Some(&st_txt));
                st_l.set_xalign(0.0);
                st_l.set_wrap(true);
                st_l.set_max_width_chars(44);
                st_l.set_lines(3);
                st_l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                sc.append(&st_l);
                if !m.share_owner.is_empty() {
                    let ow = gtk4::Label::new(Some(&format!("@{}", m.share_owner)));
                    ow.set_xalign(0.0);
                    ow.add_css_class("ig-muted");
                    sc.append(&ow);
                }
                let ub = gtk4::Button::with_label("↗ Open Link");
                ub.add_css_class("chip-btn");
                ub.set_halign(gtk4::Align::Start);
                let url_c = m.share_url.clone();
                ub.connect_clicked(move |_| open_url(&url_c));
                sc.append(&ub);
                bubble.append(&sc);
            }

            if !m.text.is_empty() {
                let txt = gtk4::Label::new(Some(&m.text));
                txt.set_xalign(0.0);
                txt.set_wrap(true);
                txt.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                txt.set_max_width_chars(56);
                txt.set_selectable(true);
                bubble.append(&txt);
            }

            row.append(&bubble);

            let foot = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            foot.set_halign(if m.is_me { gtk4::Align::End } else { gtk4::Align::Start });
            if !m.reactions.is_empty() {
                let rl = gtk4::Label::new(Some(&m.reactions.replace('|', " ")));
                rl.add_css_class("dm-reaction-pill");
                foot.append(&rl);
            }
            let tl = gtk4::Label::new(Some(&format_ts_time(m.ts_sec)));
            tl.add_css_class("ig-muted");
            tl.add_css_class("tabular");
            foot.append(&tl);

            let star = gtk4::Button::from_icon_name(if m.is_bookmarked {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            });
            star.set_has_frame(false);
            let st_s = st_bind.clone();
            let mid = m.id;
            let sc_b = star.clone();
            star.connect_clicked(move |_| {
                if let Some(ref conn) = st_s.borrow().reader
                    && let Ok(on) = queries::toggle_bookmark(conn, "message", mid, "")
                {
                    sc_b.set_icon_name(if on { "starred-symbolic" } else { "non-starred-symbolic" });
                }
            });
            foot.append(&star);
            row.append(&foot);
            wrap.append(&row);
        });

        let msg_sel = gtk4::NoSelection::new(Some(msg_store.clone()));
        let msg_list = gtk4::ListView::new(Some(msg_sel), Some(m_factory));
        msg_list.add_css_class("ig-clean-list");
        let msg_scroll = gtk4::ScrolledWindow::builder().vexpand(true).hexpand(true).build();
        msg_scroll.set_child(Some(&msg_list));

        let chat_stack = gtk4::Stack::new();
        chat_stack.set_transition_type(gtk4::StackTransitionType::None);
        chat_stack.set_vexpand(true);
        chat_stack.set_hexpand(true);

        // Authentic Instagram "Your messages" empty state
        let empty_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        empty_box.set_valign(gtk4::Align::Center);
        empty_box.set_halign(gtk4::Align::Center);
        let empty_ico_wrap = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        empty_ico_wrap.add_css_class("dm-empty-circle");
        empty_ico_wrap.set_halign(gtk4::Align::Center);
        empty_ico_wrap.set_valign(gtk4::Align::Center);
        let empty_ico = gtk4::Image::from_icon_name("mail-unread-symbolic");
        empty_ico.set_pixel_size(crate::ui::theme::px(32, init_scale));
        empty_ico.set_valign(gtk4::Align::Center);
        empty_ico.set_halign(gtk4::Align::Center);
        empty_ico.set_vexpand(true);
        empty_ico_wrap.append(&empty_ico);
        let empty_title = gtk4::Label::new(Some("Your messages"));
        empty_title.add_css_class("ig-view-title");
        let empty_sub = gtk4::Label::new(Some("Select a conversation or search people & message text on the left."));
        empty_sub.add_css_class("ig-muted");
        empty_box.append(&empty_ico_wrap);
        empty_box.append(&empty_title);
        empty_box.append(&empty_sub);

        chat_stack.add_named(&empty_box, Some("empty"));
        chat_stack.add_named(&msg_scroll, Some("chat"));
        chat_stack.set_visible_child_name("empty");
        right.append(&chat_stack);
        root.append(&right);

        // === RIGHT SLIDE-IN DRAWER: CHAT DETAILS & SHARED MEDIA (IG `ⓘ`) ===
        let drawer = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        drawer.add_css_class("dm-drawer");
        drawer.set_width_request(crate::ui::theme::px(310, init_scale));
        drawer.set_visible(false);
        let drawer_sc = gtk4::ScrolledWindow::builder().vexpand(true).build();
        let drawer_content = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        drawer_sc.set_child(Some(&drawer_content));
        drawer.append(&drawer_sc);
        root.append(&drawer);

        let view = Rc::new(Self {
            root,
            parent,
            state,
            threads,
            thread_store,
            active_thread: Rc::new(RefCell::new(None)),
            cat_filter: Rc::new(RefCell::new("all".into())),
            sort_by_count: Rc::new(Cell::new(false)),
            only_media: Rc::new(Cell::new(false)),
            only_audio: Rc::new(Cell::new(false)),
            only_groups: Rc::new(Cell::new(false)),
            thread_search,
            thread_count_lbl,
            left_pane: left,
            left_stack,
            search_results_box,
            dm_filter_row,
            dm_quick_filter,
            dm_fuzzy_mode,
            search_debounce: Rc::new(RefCell::new(None)),
            chat_title_lbl,
            chat_sub_lbl,
            pin_btn,
            info_btn,
            cal_btn,
            chat_search,
            match_lbl,
            match_prev_btn,
            match_next_btn,
            match_hits: Rc::new(RefCell::new(Vec::new())),
            match_idx: Rc::new(Cell::new(0)),
            highlighted_msg_id,
            msg_kind_filter: Rc::new(RefCell::new("all".into())),
            messages,
            msg_store,
            msg_list,
            msg_scroll,
            chat_stack,
            load_older_btn,
            peek_future: Rc::new(Cell::new(false)),
            peek_btn,
            drawer,
            drawer_content,
            drawer_tab: Rc::new(RefCell::new("media".into())),
            drawer_open: Rc::new(Cell::new(false)),
            on_jump_day,
        });

        // Left category chips
        let t_chip_refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (key, lbl) in [
            ("all", "All"),
            ("inbox", "Inbox"),
            ("message_requests", "Req"),
            ("groups", "Grp"),
            ("media", "Media"),
            ("audio", "Voice"),
            ("broadcast", "Cast"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if key == "all" { b.add_css_class("chip-active"); }
            let vc = view.clone();
            let k = key.to_string();
            let cr = t_chip_refs.clone();
            b.connect_clicked(move |_| {
                vc.only_media.set(k == "media");
                vc.only_audio.set(k == "audio");
                vc.only_groups.set(k == "groups");
                if matches!(k.as_str(), "all" | "inbox" | "message_requests" | "broadcast") {
                    *vc.cat_filter.borrow_mut() = k.clone();
                } else {
                    *vc.cat_filter.borrow_mut() = "all".into();
                }
                for (ck, cb) in cr.borrow().iter() {
                    if ck == &k { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                if vc.thread_search.text().trim().is_empty() {
                    vc.refresh_threads();
                } else {
                    vc.run_unified_dm_search();
                }
            });
            t_chips.append(&b);
            t_chip_refs.borrow_mut().push((key.to_string(), b));
        }

        // In-chat kind filter chips
        let mk_refs: Rc<RefCell<Vec<(String, gtk4::Button)>>> = Rc::new(RefCell::new(Vec::new()));
        for (k, lbl) in [
            ("all", "All"),
            ("media", "Photos/Videos"),
            ("audio", "Voice"),
            ("share", "Shared Reels"),
            ("file", "Files"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if k == "all" { b.add_css_class("chip-active"); }
            let vc = view.clone();
            let ks = k.to_string();
            let mr = mk_refs.clone();
            b.connect_clicked(move |_| {
                *vc.msg_kind_filter.borrow_mut() = ks.clone();
                for (ck, cb) in mr.borrow().iter() {
                    if ck == &ks { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                vc.reload_active_messages(true);
            });
            m_chips_box.append(&b);
            mk_refs.borrow_mut().push((k.to_string(), b));
        }

        // Sort toggle
        let vsort = view.clone();
        let sb_c = sort_btn.clone();
        sort_btn.connect_clicked(move |_| {
            let next = !vsort.sort_by_count.get();
            vsort.sort_by_count.set(next);
            sb_c.set_label(if next { "Top Msgs" } else { "Recent" });
            vsort.refresh_threads();
        });

        // DM quick search filter chips & fuzzy toggle
        for (k, btn) in dm_qf_refs.borrow().iter() {
            let vc = view.clone();
            let ks = k.clone();
            let refs = dm_qf_refs.clone();
            btn.connect_clicked(move |_| {
                *vc.dm_quick_filter.borrow_mut() = ks.clone();
                for (ck, cb) in refs.borrow().iter() {
                    if ck == &ks { cb.add_css_class("chip-active"); } else { cb.remove_css_class("chip-active"); }
                }
                if !vc.thread_search.text().trim().is_empty() {
                    vc.run_unified_dm_search();
                }
            });
        }
        {
            let vc = view.clone();
            let fb = dm_fz_btn.clone();
            dm_fz_btn.connect_clicked(move |_| {
                let next = match vc.dm_fuzzy_mode.get() {
                    SearchFuzzyMode::Hybrid => SearchFuzzyMode::Strict,
                    _ => SearchFuzzyMode::Hybrid,
                };
                vc.dm_fuzzy_mode.set(next);
                if next == SearchFuzzyMode::Strict {
                    fb.remove_css_class("seg-active");
                } else {
                    fb.add_css_class("seg-active");
                }
                if !vc.thread_search.text().trim().is_empty() {
                    vc.run_unified_dm_search();
                }
                vc.run_in_chat_search();
            });
        }

        // Unified left search bar: debounced 120ms searches BOTH Conversations AND Message Content (Hybrid FTS5 + Fuzzy)!
        let vts = view.clone();
        view.thread_search.connect_search_changed(move |_| {
            if let Some(id) = vts.search_debounce.borrow_mut().take() {
                id.remove();
            }
            let vc = vts.clone();
            let sid = glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
                *vc.search_debounce.borrow_mut() = None;
                let q = vc.thread_search.text().trim().to_string();
                if q.is_empty() {
                    vc.dm_filter_row.set_visible(false);
                    vc.left_stack.set_visible_child_name("threads");
                    vc.refresh_threads();
                } else {
                    vc.dm_filter_row.set_visible(true);
                    vc.left_stack.set_visible_child_name("search");
                    vc.run_unified_dm_search();
                }
            });
            *vts.search_debounce.borrow_mut() = Some(sid);
        });

        // Thread selection
        let vsl = view.clone();
        t_sel.connect_selection_changed(move |sel, _, _| {
            let pos = sel.selected() as usize;
            let th_opt = vsl.threads.borrow().get(pos).cloned();
            if let Some(th) = th_opt {
                vsl.open_thread(th, None);
            }
        });

        // In-chat search with ↑/↓ FTS5 match jumping!
        let vcs = view.clone();
        view.chat_search.connect_search_changed(move |_| vcs.run_in_chat_search());
        let vmp = view.clone();
        view.match_prev_btn.connect_clicked(move |_| vmp.step_in_chat_match(1)); // older
        let vmn = view.clone();
        view.match_next_btn.connect_clicked(move |_| vmn.step_in_chat_match(-1)); // newer

        let vlo = view.clone();
        view.load_older_btn.connect_clicked(move |_| vlo.load_older_messages());

        let vpin = view.clone();
        view.pin_btn.connect_clicked(move |_| {
            let tid_opt = vpin.active_thread.borrow().as_ref().map(|t| t.id);
            if let Some(tid) = tid_opt
                && let Some(ref conn) = vpin.state.borrow().reader
                && let Ok(pinned) = queries::toggle_thread_pin(conn, tid)
            {
                vpin.pin_btn.set_tooltip_text(Some(if pinned { "Pinned — click to unpin" } else { "Pin conversation" }));
                vpin.refresh_threads();
            }
        });

        let vinf = view.clone();
        view.info_btn.connect_clicked(move |_| {
            let next = !vinf.drawer_open.get();
            vinf.drawer_open.set(next);
            vinf.drawer.set_visible(next);
            if next {
                let mode = vinf.state.borrow().motion_mode();
                spring_fade_in(&vinf.drawer, mode);
                vinf.render_drawer();
            }
        });

        let vpf = view.clone();
        view.peek_btn.connect_clicked(move |_| {
            let next = !vpf.peek_future.get();
            vpf.peek_future.set(next);
            vpf.peek_btn.set_label(if next { "Hide Future" } else { "Show Future" });
            vpf.reload_active_messages(true);
        });

        let _ = (&view.parent, &view.msg_list);
        view
    }

    pub fn refresh(self: &Rc<Self>) {
        let scoped = !self.state.borrow().date_scope.is_all();
        self.peek_btn.set_visible(scoped);
        if !scoped {
            self.peek_future.set(false);
        }
        let vcal = self.clone();
        let pop = crate::ui::overlays::build_calendar_popover(
            self.state.clone(),
            Rc::new(move |day| vcal.load_messages_for_day(day)),
        );
        self.cal_btn.set_popover(Some(&pop));

        if !self.thread_search.text().trim().is_empty() {
            self.left_stack.set_visible_child_name("search");
            self.run_unified_dm_search();
        } else {
            self.left_stack.set_visible_child_name("threads");
            self.refresh_threads();
        }

        if self.active_thread.borrow().is_some() {
            self.reload_active_messages(true);
            if self.drawer_open.get() {
                self.render_drawer();
            }
        } else {
            self.chat_stack.set_visible_child_name("empty");
        }
    }

    pub fn refresh_threads(&self) {
        let cat = self.cat_filter.borrow().clone();
        let list = {
            let mut st = self.state.borrow_mut();
            let t0 = std::time::Instant::now();
            let res = st
                .reader
                .as_ref()
                .map(|c| {
                    queries::load_threads_scoped(
                        c,
                        Some(&cat),
                        "",
                        self.sort_by_count.get(),
                        self.only_media.get(),
                        self.only_audio.get(),
                        self.only_groups.get(),
                        st.date_scope,
                        1000,
                    )
                })
                .unwrap_or_default();
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;
            res
        };
        let old = self.thread_store.n_items();
        let ph: Vec<String> = (0..list.len()).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = ph.iter().map(|s| s.as_str()).collect();
        self.thread_count_lbl.set_text(&list.len().to_string());
        self.threads.replace(list);
        self.thread_store.splice(0, old, &refs);
    }

    pub fn apply_scale(&self, scale: f64) {
        self.left_pane.set_width_request(crate::ui::theme::px(404, scale).min(460));
        self.drawer.set_width_request(crate::ui::theme::px(310, scale));
        self.chat_search.set_width_request(crate::ui::theme::px(168, scale));
    }

    /// Direct unified Instagram-style DM search: matches BOTH fuzzy Conversations AND Hybrid FTS5+Fuzzy Message Content!
    fn run_unified_dm_search(self: &Rc<Self>) {
        let q = self.thread_search.text().trim().to_string();
        while let Some(c) = self.search_results_box.first_child() {
            self.search_results_box.remove(&c);
        }
        if q.is_empty() {
            return;
        }
        let qf = self.dm_quick_filter.borrow().clone();
        let fz = self.dm_fuzzy_mode.get();
        let extra = SearchFilter {
            has_media: qf == "media",
            has_audio: qf == "audio",
            has_link: qf == "link",
            direction: if qf == "sent" { DirectionFilter::Sent } else { DirectionFilter::All },
            fuzzy_mode: fz,
            ..Default::default()
        };
        let (matching_threads, msg_hits, fuzzy_exps, dur_ms) = {
            let mut st = self.state.borrow_mut();
            let scope = st.date_scope;
            let Some(ref conn) = st.reader else { return };
            let ths = queries::load_threads_scoped(
                conn,
                Some(&self.cat_filter.borrow()),
                &q,
                self.sort_by_count.get(),
                self.only_media.get(),
                self.only_audio.get(),
                self.only_groups.get(),
                scope,
                25,
            );
            let (hits, exps, ms) = crate::db::search_engine::search_dm_unified(
                conn, &q, scope, fz, &extra, 90,
            );
            st.last_query_ms = ms;
            (ths, hits, exps, ms)
        };

        self.thread_count_lbl.set_text(&format!(
            "{}+{}",
            matching_threads.len(),
            msg_hits.len()
        ));

        if !fuzzy_exps.is_empty() {
            let f_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            f_row.set_margin_start(10);
            f_row.set_margin_end(10);
            let note = gtk4::Label::new(Some("Fuzzy:"));
            note.add_css_class("ig-muted");
            f_row.append(&note);
            for (typed, corr) in fuzzy_exps.iter().take(3) {
                let b = gtk4::Button::with_label(&format!("{typed}→{corr}"));
                b.add_css_class("search-fuzzy-btn");
                let vc = self.clone();
                let ts = typed.clone();
                let cs = corr.clone();
                b.connect_clicked(move |_| {
                    let cur = vc.thread_search.text().to_string();
                    vc.thread_search.set_text(&cur.replace(&ts, &cs));
                });
                f_row.append(&b);
            }
            self.search_results_box.append(&f_row);
        }

        // Section 1: Matching Conversations
        let s1 = gtk4::Label::new(Some(&format!("CONVERSATIONS ({})", matching_threads.len())));
        s1.add_css_class("dm-search-section");
        s1.set_xalign(0.0);
        self.search_results_box.append(&s1);

        for t in matching_threads.into_iter().take(12) {
            let btn = gtk4::Button::new();
            btn.add_css_class("dm-thread-row");
            btn.set_has_frame(false);
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row.append(&make_avatar_monogram(&t.title, 34));
            let mid = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
            mid.set_hexpand(true);
            let nm = gtk4::Label::new(Some(&t.title));
            nm.set_xalign(0.0);
            nm.add_css_class("heading");
            nm.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let sub = gtk4::Label::new(Some(&format!("{} msgs · {}", format_compact(t.message_count), day_int_to_short(t.last_day))));
            sub.set_xalign(0.0);
            sub.add_css_class("ig-muted");
            mid.append(&nm);
            mid.append(&sub);
            row.append(&mid);
            btn.set_child(Some(&row));

            let vc = self.clone();
            btn.connect_clicked(move |_| vc.open_thread(t.clone(), None));
            self.search_results_box.append(&btn);
        }

        // Section 2: Matching Message Content across ALL 619K+ messages!
        let s2 = gtk4::Label::new(Some(&format!(
            "MESSAGES ({}) · {:.1} ms",
            msg_hits.len(),
            dur_ms
        )));
        s2.add_css_class("dm-search-section");
        s2.set_xalign(0.0);
        self.search_results_box.append(&s2);

        if msg_hits.is_empty() {
            let e = gtk4::Label::new(Some("No messages match this query in the active interval."));
            e.add_css_class("ig-muted");
            e.set_margin_start(14);
            e.set_margin_top(6);
            e.set_xalign(0.0);
            e.set_wrap(true);
            self.search_results_box.append(&e);
            return;
        }

        let dark = self.state.borrow().config.dark_theme;
        let (hl_bg, hl_fg) = if dark {
            ("rgba(10, 132, 255, 0.34)", "#ffffff")
        } else {
            ("rgba(0, 122, 255, 0.20)", "#0a3f8f")
        };

        for h in msg_hits {
            let btn = gtk4::Button::new();
            btn.add_css_class("dm-hit-row");
            btn.set_has_frame(false);
            let row = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let tl = gtk4::Label::new(Some(&h.thread_title));
            tl.set_xalign(0.0);
            tl.set_hexpand(true);
            tl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            tl.add_css_class("heading");
            if h.match_kind == SearchMatchKind::Fuzzy {
                let fb = gtk4::Label::new(Some(&format!("~{:.0}%", h.score * 100.0)));
                fb.add_css_class("badge-fuzzy");
                top.append(&fb);
            }
            let dl = gtk4::Label::new(Some(&day_int_to_short(h.day_int)));
            dl.add_css_class("ig-muted");
            dl.add_css_class("tabular");
            top.append(&tl);
            top.append(&dl);

            let who = if h.is_me { "You" } else { h.sender.as_str() };
            let snip = gtk4::Label::new(None);
            let hl_snip = crate::db::search_engine::highlight_snippet_markup(
                &h.snippet,
                &h.matched_terms,
                hl_bg,
                hl_fg,
            );
            snip.set_markup(&format!(
                "<b>{}:</b> {}",
                crate::db::search_engine::escape_markup(who),
                hl_snip
            ));
            snip.set_xalign(0.0);
            snip.set_wrap(true);
            snip.set_lines(2);
            snip.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            snip.add_css_class("ig-subtitle");

            row.append(&top);
            row.append(&snip);
            btn.set_child(Some(&row));

            let vc = self.clone();
            btn.connect_clicked(move |_| {
                vc.open_thread_at_message(h.thread_id, h.msg_id, h.ts_sec);
            });
            self.search_results_box.append(&btn);
        }
    }

    pub fn open_thread_at_message(self: &Rc<Self>, thread_id: i64, msg_id: i64, ts_sec: i64) {
        self.open_thread_by_id(thread_id, None);
        self.highlighted_msg_id.set(Some(msg_id));
        let rows = {
            let st = self.state.borrow();
            let root_s = st.archive_root.to_string_lossy().to_string();
            st.reader
                .as_ref()
                .map(|c| queries::load_messages_context(c, &root_s, thread_id, msg_id, ts_sec, 45, 45))
                .unwrap_or_default()
        };
        let target_pos = rows.iter().position(|r| r.id == msg_id).unwrap_or(rows.len() / 2);
        let len = rows.len().max(1);
        self.replace_messages_no_scroll(rows);

        let sc = self.msg_scroll.clone();
        let mode = self.state.borrow().motion_mode();
        let frac = target_pos as f64 / len as f64;
        glib::idle_add_local_once(move || {
            let vadj = sc.vadjustment();
            let y = (vadj.upper() * frac - vadj.page_size() * 0.45).max(0.0);
            spring_scroll_to(&sc, y, mode);
        });
    }

    pub fn open_thread_by_id(self: &Rc<Self>, thread_id: i64, day_int: Option<i32>) {
        let found = self.threads.borrow().iter().find(|t| t.id == thread_id).cloned();
        let th = found.or_else(|| {
            let st = self.state.borrow();
            let conn = st.reader.as_ref()?;
            conn.query_row(
                "SELECT id, folder_key, category, title, is_group, participants_json,
                        message_count, media_count, audio_count, link_count,
                        first_ts, last_ts, first_day, last_day, last_preview, last_sender
                 FROM threads WHERE id = ?1",
                rusqlite::params![thread_id],
                |r| {
                    let pj: String = r.get(5)?;
                    Ok(ThreadSummary {
                        id: r.get(0)?,
                        folder_key: r.get(1)?,
                        category: r.get(2)?,
                        title: r.get(3)?,
                        is_group: r.get::<_, i64>(4)? != 0,
                        participants: serde_json::from_str(&pj).unwrap_or_default(),
                        message_count: r.get(6)?,
                        media_count: r.get(7)?,
                        audio_count: r.get(8)?,
                        link_count: r.get(9)?,
                        first_ts: r.get(10)?,
                        last_ts: r.get(11)?,
                        first_day: r.get(12)?,
                        last_day: r.get(13)?,
                        last_preview: r.get(14)?,
                        last_sender: r.get(15)?,
                        is_pinned: false,
                    })
                },
            )
            .ok()
        });
        if let Some(t) = th {
            self.open_thread(t, day_int);
        }
    }

    pub fn open_thread(self: &Rc<Self>, th: ThreadSummary, jump_day: Option<i32>) {
        self.chat_stack.set_visible_child_name("chat");
        self.chat_title_lbl.set_text(&th.title);
        let msg_word = if th.message_count == 1 { "msg" } else { "msgs" };
        let date_span = if th.first_day == th.last_day || th.first_day <= 0 {
            day_int_to_short(th.last_day)
        } else {
            format!("{} – {}", day_int_to_short(th.first_day), day_int_to_short(th.last_day))
        };
        self.chat_sub_lbl.set_text(&format!(
            "{} {msg_word} · {} media · {} voice · {date_span}",
            format_compact(th.message_count),
            th.media_count,
            th.audio_count,
        ));
        self.highlighted_msg_id.set(None);
        self.match_hits.borrow_mut().clear();
        self.match_lbl.set_visible(false);
        self.match_prev_btn.set_visible(false);
        self.match_next_btn.set_visible(false);
        self.active_thread.replace(Some(th));
        if let Some(d) = jump_day {
            self.load_messages_for_day(d);
        } else {
            self.reload_active_messages(true);
        }
        if self.drawer_open.get() {
            self.render_drawer();
        }
    }

    fn run_in_chat_search(self: &Rc<Self>) {
        let q = self.chat_search.text().trim().to_string();
        if q.is_empty() {
            self.match_hits.borrow_mut().clear();
            self.match_lbl.set_visible(false);
            self.match_prev_btn.set_visible(false);
            self.match_next_btn.set_visible(false);
            self.highlighted_msg_id.set(None);
            self.reload_active_messages(true);
            return;
        }
        let Some(tid) = self.active_thread.borrow().as_ref().map(|t| t.id) else {
            return;
        };
        let hits = {
            let st = self.state.borrow();
            let scope = if self.peek_future.get() { DateScope::AllHistory } else { st.date_scope };
            let fz = self.dm_fuzzy_mode.get();
            st.reader
                .as_ref()
                .map(|c| crate::db::search_engine::search_in_thread_hybrid(c, tid, &q, scope, fz, 250))
                .unwrap_or_default()
        };
        let n = hits.len();
        self.match_hits.replace(hits);
        self.match_idx.set(0);
        self.match_lbl.set_visible(true);
        self.match_prev_btn.set_visible(n > 1);
        self.match_next_btn.set_visible(n > 1);
        if n == 0 {
            self.match_lbl.set_text("0 hits");
        } else {
            self.match_lbl.set_text(&format!("1 / {n}"));
            let (mid, ts) = self.match_hits.borrow()[0];
            self.open_thread_at_message(tid, mid, ts);
        }
    }

    fn step_in_chat_match(self: &Rc<Self>, delta: isize) {
        let len = self.match_hits.borrow().len();
        if len == 0 {
            return;
        }
        let next = (self.match_idx.get() as isize + delta).rem_euclid(len as isize) as usize;
        self.match_idx.set(next);
        self.match_lbl.set_text(&format!("{} / {len}", next + 1));
        if let Some(tid) = self.active_thread.borrow().as_ref().map(|t| t.id) {
            let (mid, ts) = self.match_hits.borrow()[next];
            self.open_thread_at_message(tid, mid, ts);
        }
    }

    fn load_messages_for_day(&self, day_int: i32) {
        let Some(tid) = self.active_thread.borrow().as_ref().map(|t| t.id) else {
            return;
        };
        let rows = {
            let st = self.state.borrow();
            let root_s = st.archive_root.to_string_lossy().to_string();
            st.reader
                .as_ref()
                .map(|c| queries::load_messages_around_day(c, &root_s, tid, day_int, MSG_PAGE))
                .unwrap_or_default()
        };
        self.replace_messages(rows);
    }

    fn reload_active_messages(&self, reset: bool) {
        let Some(tid) = self.active_thread.borrow().as_ref().map(|t| t.id) else {
            return;
        };
        let kf = self.msg_kind_filter.borrow().clone();
        let rows = {
            let mut st = self.state.borrow_mut();
            let t0 = std::time::Instant::now();
            let root_s = st.archive_root.to_string_lossy().to_string();
            let scope = if self.peek_future.get() { DateScope::AllHistory } else { st.date_scope };
            let res = st
                .reader
                .as_ref()
                .map(|c| {
                    queries::load_messages_page_scoped(c, &root_s, tid, None, Some(&kf), "", scope, MSG_PAGE)
                })
                .unwrap_or_default();
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;
            res
        };
        if reset {
            self.replace_messages(rows);
        }
    }

    fn load_older_messages(&self) {
        let Some(tid) = self.active_thread.borrow().as_ref().map(|t| t.id) else {
            return;
        };
        let cursor = self.messages.borrow().first().map(|m| (m.ts_sec, m.id));
        let Some(cur) = cursor else { return };
        let kf = self.msg_kind_filter.borrow().clone();
        let older = {
            let st = self.state.borrow();
            let root_s = st.archive_root.to_string_lossy().to_string();
            st.reader
                .as_ref()
                .map(|c| {
                    queries::load_messages_page_scoped(
                        c, &root_s, tid, Some(cur), Some(&kf), "", DateScope::AllHistory, MSG_PAGE,
                    )
                })
                .unwrap_or_default()
        };
        if older.is_empty() {
            self.load_older_btn.set_visible(false);
            return;
        }
        let added = older.len();
        self.load_older_btn.set_visible(added >= MSG_PAGE as usize);
        let mut cur_msgs = self.messages.borrow_mut();
        let mut combined = older;
        combined.append(&mut *cur_msgs);
        *cur_msgs = combined;
        drop(cur_msgs);
        let ph: Vec<String> = (0..added).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = ph.iter().map(|s| s.as_str()).collect();
        self.msg_store.splice(0, 0, &refs);
    }

    fn replace_messages_no_scroll(&self, rows: Vec<MessageRow>) {
        let old = self.msg_store.n_items();
        let has_more = rows.len() >= 40;
        let ph: Vec<String> = (0..rows.len()).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = ph.iter().map(|s| s.as_str()).collect();
        self.messages.replace(rows);
        self.msg_store.splice(0, old, &refs);
        self.load_older_btn.set_visible(has_more);
    }

    fn replace_messages(&self, rows: Vec<MessageRow>) {
        self.replace_messages_no_scroll(rows);
        let vadj = self.msg_scroll.vadjustment();
        glib::idle_add_local_once(move || {
            vadj.set_value((vadj.upper() - vadj.page_size()).max(0.0));
        });
    }

    /// Render the authentic Instagram `ⓘ` Chat Details / Shared Media Drawer.
    fn render_drawer(self: &Rc<Self>) {
        while let Some(c) = self.drawer_content.first_child() {
            self.drawer_content.remove(&c);
        }
        let Some(th) = self.active_thread.borrow().clone() else {
            return;
        };
        let (stats, note, thumbs, root_s) = {
            let st = self.state.borrow();
            let Some(ref conn) = st.reader else { return };
            (
                queries::load_thread_stats(conn, th.id),
                queries::get_thread_note(conn, th.id),
                st.thumbs.clone(),
                st.archive_root.to_string_lossy().to_string(),
            )
        };

        // Header avatar + title
        let top = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        top.set_halign(gtk4::Align::Center);
        top.append(&make_avatar_monogram(&th.title, 64));
        let tl = gtk4::Label::new(Some(&th.title));
        tl.add_css_class("heading");
        tl.set_wrap(true);
        tl.set_justify(gtk4::Justification::Center);
        let sub = gtk4::Label::new(Some(&format!(
            "{} participants · {} msgs",
            th.participants.len(),
            format_compact(stats.total_msgs)
        )));
        sub.add_css_class("ig-muted");
        top.append(&tl);
        top.append(&sub);
        self.drawer_content.append(&top);

        // Sent vs Received Ratio Card
        let stat_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        stat_card.add_css_class("ig-card");
        let total = stats.total_msgs.max(1) as f64;
        let sent_lbl = gtk4::Label::new(Some(&format!(
            "You: {} ({:.0}%)  ·  Them: {} ({:.0}%)",
            format_compact(stats.sent_msgs),
            stats.sent_msgs as f64 / total * 100.0,
            format_compact(stats.recv_msgs),
            stats.recv_msgs as f64 / total * 100.0,
        )));
        sent_lbl.add_css_class("ig-muted");
        sent_lbl.add_css_class("tabular");
        sent_lbl.set_xalign(0.0);
        let pb = gtk4::ProgressBar::new();
        pb.set_fraction((stats.sent_msgs as f64 / total).clamp(0.0, 1.0));
        stat_card.append(&sent_lbl);
        stat_card.append(&pb);

        let extra = gtk4::Label::new(Some(&format!(
            "{} media · {} voice · {} links · {} calls",
            stats.media_msgs, stats.audio_msgs, stats.share_msgs, stats.call_msgs
        )));
        extra.add_css_class("ig-subtitle");
        extra.set_xalign(0.0);
        stat_card.append(&extra);

        if stats.peak_day > 0 {
            let pk = gtk4::Button::with_label(&format!(
                "Peak day: {} ({} msgs)",
                day_int_to_pretty(stats.peak_day),
                stats.peak_day_count
            ));
            pk.add_css_class("ig-secondary-btn");
            let jd = self.on_jump_day.clone();
            let pd = stats.peak_day;
            pk.connect_clicked(move |_| jd(pd));
            stat_card.append(&pk);
        }

        if !stats.top_reactions.is_empty() {
            let rx_s = stats
                .top_reactions
                .iter()
                .map(|(e, c)| format!("{e} {c}"))
                .collect::<Vec<_>>()
                .join("  ");
            let rl = gtk4::Label::new(Some(&rx_s));
            rl.set_xalign(0.0);
            rl.set_wrap(true);
            stat_card.append(&rl);
        }
        self.drawer_content.append(&stat_card);

        // Personal Note (local SQLite overlay)
        let note_lbl = gtk4::Label::new(Some("Note"));
        note_lbl.add_css_class("ig-muted");
        note_lbl.set_xalign(0.0);
        let note_entry = gtk4::Entry::new();
        note_entry.add_css_class("ig-search");
        note_entry.set_placeholder_text(Some("Add a private note about this chat..."));
        note_entry.set_text(&note);
        let st_n = self.state.clone();
        let tid_n = th.id;
        note_entry.connect_activate(move |e| {
            if let Some(ref conn) = st_n.borrow().reader {
                let _ = queries::set_thread_note(conn, tid_n, &e.text());
            }
        });
        self.drawer_content.append(&note_lbl);
        self.drawer_content.append(&note_entry);

        // Shared Content Tabs
        let dt_tabs = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let cur_tab = self.drawer_tab.borrow().clone();
        for (k, lbl) in [("media", "Media"), ("audio", "Voice"), ("share", "Links"), ("file", "Files")] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("chip-btn");
            if cur_tab == k { b.add_css_class("chip-active"); }
            let vc = self.clone();
            let ks = k.to_string();
            b.connect_clicked(move |_| {
                *vc.drawer_tab.borrow_mut() = ks.clone();
                vc.render_drawer();
            });
            dt_tabs.append(&b);
        }
        self.drawer_content.append(&dt_tabs);

        let items = self
            .state
            .borrow()
            .reader
            .as_ref()
            .map(|c| queries::load_thread_media(c, &root_s, th.id, &cur_tab, 60))
            .unwrap_or_default();

        if items.is_empty() {
            let e = gtk4::Label::new(Some("No items in this tab."));
            e.add_css_class("ig-muted");
            e.set_xalign(0.0);
            self.drawer_content.append(&e);
        } else if cur_tab == "media" {
            let grid = gtk4::FlowBox::new();
            grid.set_selection_mode(gtk4::SelectionMode::None);
            grid.set_max_children_per_line(3);
            grid.set_column_spacing(4);
            grid.set_row_spacing(4);
            for m in items {
                let ov = gtk4::Overlay::new();
                ov.add_css_class("media-tile");
                ov.set_overflow(gtk4::Overflow::Hidden);
                let pic = gtk4::Picture::new();
                pic.set_width_request(86);
                pic.set_height_request(86);
                pic.set_can_shrink(true);
                pic.set_content_fit(gtk4::ContentFit::Cover);
                if let Some(ref tc) = thumbs {
                    let pc = pic.clone();
                    tc.request(&m.media_path, m.msg_kind == "video", 160, move |tex| {
                        if let Some(t) = tex {
                            pc.set_paintable(Some(&t));
                        }
                    });
                }
                ov.set_child(Some(&pic));
                if m.msg_kind == "video" {
                    let vb = gtk4::Label::new(Some("▶"));
                    vb.add_css_class("media-badge");
                    vb.set_halign(gtk4::Align::End);
                    vb.set_valign(gtk4::Align::Start);
                    vb.set_margin_top(4);
                    vb.set_margin_end(4);
                    ov.add_overlay(&vb);
                }
                let clk = gtk4::GestureClick::new();
                let par = self.parent.clone();
                let st_c = self.state.clone();
                let jd = self.on_jump_day.clone();
                clk.connect_released(move |_, _, _, _| {
                    show_lightbox(
                        &par,
                        st_c.clone(),
                        LightboxItem {
                            abs_path: m.media_path.clone(),
                            media_kind: if m.msg_kind == "video" { "video".into() } else { "image".into() },
                            title: format!("{} — {}", m.thread_title, m.sender),
                            subtitle: format_ts(m.ts_sec),
                            caption: m.text.clone(),
                            meta_lines: vec![("Date".into(), format_ts(m.ts_sec))],
                            day_int: m.day_int,
                            entity_type: "message".into(),
                            entity_id: m.id,
                            is_bookmarked: m.is_bookmarked,
                            external_url: String::new(),
                        },
                        jd.clone(),
                    );
                });
                ov.add_controller(clk);
                grid.insert(&ov, -1);
            }
            self.drawer_content.append(&grid);
        } else {
            for m in items {
                let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                card.add_css_class("ig-card");
                let lbl = gtk4::Label::new(Some(&if !m.share_title.is_empty() {
                    m.share_title.clone()
                } else if !m.media_path.is_empty() {
                    day_int_to_pretty(m.day_int)
                } else {
                    m.msg_kind.clone()
                }));
                lbl.set_xalign(0.0);
                lbl.set_hexpand(true);
                lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                card.append(&lbl);
                if cur_tab == "audio" && !m.media_path.is_empty() {
                    let pb = gtk4::Button::with_label("▶");
                    pb.add_css_class("ig-secondary-btn");
                    let pr = self.state.borrow().player.clone();
                    let ap = m.media_path.clone();
                    pb.connect_clicked(move |_| {
                        MediaPlayer::play_media(&pr, &ap, None, true, false, None);
                    });
                    card.append(&pb);
                } else if !m.share_url.is_empty() {
                    let ub = gtk4::Button::with_label("↗");
                    ub.add_css_class("ig-secondary-btn");
                    let u = m.share_url.clone();
                    ub.connect_clicked(move |_| open_url(&u));
                    card.append(&ub);
                }
                self.drawer_content.append(&card);
            }
        }
    }
}
