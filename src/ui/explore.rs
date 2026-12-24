use crate::db::queries;
use crate::models::*;
use crate::ui::AppState;
use crate::ui::overlays::LightboxItem;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const PAGE_SIZE: i64 = 180;

pub struct ExploreView {
    pub root: gtk4::Box,
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    filter: Rc<Cell<MediaFilter>>,
    year_filter: Rc<Cell<Option<i32>>>,
    search_entry: gtk4::SearchEntry,
    count_lbl: gtk4::Label,
    items: Rc<RefCell<Vec<MediaItem>>>,
    store: gtk4::StringList,
    total_avail: Rc<Cell<i64>>,
    load_more_btn: gtk4::Button,
    chip_buttons: Rc<RefCell<Vec<(MediaFilter, gtk4::Button)>>>,
    tile_px: Rc<std::cell::Cell<i32>>,
    on_jump_day: Rc<dyn Fn(i32)>,
}

impl ExploreView {
    pub fn new(
        parent: gtk4::Window,
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
    ) -> Rc<Self> {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        root.set_margin_start(16);
        root.set_margin_end(16);
        root.set_margin_top(12);
        root.set_margin_bottom(12);

        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let search_entry = gtk4::SearchEntry::new();
        search_entry.add_css_class("ig-search");
        search_entry.set_placeholder_text(Some("Filter filenames, captions, folders..."));
        search_entry.set_hexpand(true);

        let count_lbl = gtk4::Label::new(Some("0 items"));
        count_lbl.add_css_class("ig-pill");

        let year_labels: Vec<String> = std::iter::once("All Years".to_string())
            .chain((2016..=2026).rev().map(|y| y.to_string()))
            .collect();
        let year_refs: Vec<&str> = year_labels.iter().map(|s| s.as_str()).collect();
        let year_drop = gtk4::DropDown::from_strings(&year_refs);
        year_drop.set_selected(0);

        top.append(&search_entry);
        top.append(&year_drop);
        top.append(&count_lbl);
        root.append(&top);

        // Multi-facet filter chips
        let chip_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        chip_sc.set_child(Some(&chips_box));
        root.append(&chip_sc);

        let filter = Rc::new(Cell::new(MediaFilter::All));
        let year_filter = Rc::new(Cell::new(None));
        let items: Rc<RefCell<Vec<MediaItem>>> = Rc::new(RefCell::new(Vec::new()));
        let store = gtk4::StringList::new(&[]);
        let total_avail = Rc::new(Cell::new(0i64));
        let chip_buttons: Rc<RefCell<Vec<(MediaFilter, gtk4::Button)>>> =
            Rc::new(RefCell::new(Vec::new()));

        let specs: &[(MediaFilter, &str)] = &[
            (MediaFilter::All, "All Media"),
            (MediaFilter::Posts, "Posts"),
            (MediaFilter::Stories, "Stories"),
            (MediaFilter::Archived, "Archived"),
            (MediaFilter::DmPhotos, "DM Photos"),
            (MediaFilter::DmVideos, "DM Videos"),
            (MediaFilter::DmAudio, "Voice Notes"),
            (MediaFilter::VaultUnlinked, "Unlinked Vault"),
            (MediaFilter::Extless, "No-Ext Photos"),
            (MediaFilter::ImagesOnly, "Images"),
            (MediaFilter::VideosOnly, "Videos"),
            (MediaFilter::Bookmarked, "★ Saved"),
        ];
        for &(mf, label) in specs {
            let b = gtk4::Button::with_label(label);
            b.add_css_class("chip-btn");
            if mf == MediaFilter::All {
                b.add_css_class("chip-active");
            }
            chips_box.append(&b);
            chip_buttons.borrow_mut().push((mf, b));
        }

        let tile_px = Rc::new(Cell::new(crate::ui::theme::px(186, state.borrow().ui_scale)));
        // Virtualized GtkGridView!
        let factory = gtk4::SignalListItemFactory::new();
        let tp_setup = tile_px.clone();
        factory.connect_setup(move |_, obj| {
            let item = obj.downcast_ref::<gtk4::ListItem>().unwrap();
            let sz = tp_setup.get();
            let overlay = gtk4::Overlay::new();
            overlay.add_css_class("media-tile");
            overlay.set_overflow(gtk4::Overflow::Hidden);
            overlay.set_width_request(sz);
            overlay.set_height_request(sz);
            let pic = gtk4::Picture::new();
            pic.set_can_shrink(true);
            pic.set_content_fit(gtk4::ContentFit::Cover);
            pic.set_width_request(sz);
            pic.set_height_request(sz);
            overlay.set_child(Some(&pic));

            let badge = gtk4::Label::new(None);
            badge.add_css_class("media-badge");
            badge.set_halign(gtk4::Align::End);
            badge.set_valign(gtk4::Align::Start);
            badge.set_margin_top(6);
            badge.set_margin_end(6);
            overlay.add_overlay(&badge);

            let date_lbl = gtk4::Label::new(None);
            date_lbl.add_css_class("media-badge");
            date_lbl.set_halign(gtk4::Align::Start);
            date_lbl.set_valign(gtk4::Align::End);
            date_lbl.set_margin_bottom(6);
            date_lbl.set_margin_start(6);
            overlay.add_overlay(&date_lbl);

            item.set_child(Some(&overlay));
        });

        let items_bind = items.clone();
        let st_bind = state.clone();
        let tp_bind = tile_px.clone();
        factory.connect_bind(move |_, obj| {
            let item = obj.downcast_ref::<gtk4::ListItem>().unwrap();
            let pos = item.position() as usize;
            let Some(ov) = item.child().and_downcast::<gtk4::Overlay>() else {
                return;
            };
            let Some(pic) = ov.child().and_downcast::<gtk4::Picture>() else {
                return;
            };
            let sz = tp_bind.get();
            ov.set_width_request(sz);
            ov.set_height_request(sz);
            pic.set_width_request(sz);
            pic.set_height_request(sz);
            let badge = pic.next_sibling().and_downcast::<gtk4::Label>();
            let date_lbl = badge.as_ref().and_then(|b| b.next_sibling()).and_downcast::<gtk4::Label>();

            let list = items_bind.borrow();
            let Some(m) = list.get(pos) else {
                pic.set_paintable(gtk4::gdk::Paintable::NONE);
                return;
            };

            if let Some(ref b) = badge {
                if !m.is_linked {
                    b.remove_css_class("media-badge");
                    b.add_css_class("media-badge-vault");
                    b.set_text(if m.is_extless { "VAULT·NOEXT" } else { "VAULT" });
                } else {
                    b.remove_css_class("media-badge-vault");
                    b.add_css_class("media-badge");
                    let t = match m.media_kind.as_str() {
                        "video" => "▶ VID",
                        "audio" => "🎙 AUD",
                        "gif" => "GIF",
                        "pdf" => "PDF",
                        _ if m.source_cat == "story" => "STORY",
                        _ if m.source_cat == "archived_post" => "ARCH",
                        _ => "",
                    };
                    b.set_text(t);
                    b.set_visible(!t.is_empty());
                }
            }
            if let Some(ref d) = date_lbl {
                d.set_text(&day_int_to_string(m.day_int));
            }

            pic.set_paintable(gtk4::gdk::Paintable::NONE);
            if m.media_kind == "audio" || m.media_kind == "pdf" {
                return;
            }
            let expected_path = m.abs_path.clone();
            let expected_pos = pos as u32;
            let item_weak = item.downgrade();
            if let Some(tc) = st_bind.borrow().thumbs.clone() {
                tc.request(&expected_path, m.media_kind == "video", 260, move |tex| {
                    if let (Some(t), Some(li)) = (tex, item_weak.upgrade())
                        && li.position() == expected_pos
                        && let Some(o) = li.child().and_downcast::<gtk4::Overlay>()
                        && let Some(p) = o.child().and_downcast::<gtk4::Picture>()
                    {
                        p.set_paintable(Some(&t));
                    }
                });
            }
        });

        let sel = gtk4::NoSelection::new(Some(store.clone()));
        let grid = gtk4::GridView::new(Some(sel), Some(factory));
        grid.add_css_class("ig-clean-grid");
        grid.set_max_columns(6);
        grid.set_min_columns(2);
        grid.set_single_click_activate(true);

        let items_act = items.clone();
        let par_act = parent.clone();
        let st_act = state.clone();
        let jd_act = on_jump_day.clone();
        grid.connect_activate(move |_, pos| {
            let gallery: Vec<LightboxItem> = items_act
                .borrow()
                .iter()
                .map(|m| LightboxItem {
                    abs_path: m.abs_path.clone(),
                    media_kind: m.media_kind.clone(),
                    title: m.basename.clone(),
                    subtitle: format!("{} · {} · {}", m.source_cat, m.media_kind, format_bytes(m.size_bytes)),
                    caption: m.caption.clone(),
                    meta_lines: vec![
                        ("Date".into(), format_ts(m.ts_sec)),
                        ("Status".into(), if m.is_linked { "Linked in export HTML".into() } else { "Unreferenced / Vault file on disk".into() }),
                        ("MIME".into(), m.mime.clone()),
                        ("Extensionless".into(), if m.is_extless { "Yes (detected via magic bytes)".into() } else { "No".into() }),
                        ("Device".into(), m.device_id.clone()),
                        ("Camera".into(), m.camera_pos.clone()),
                        ("Reactions".into(), if m.reactions_count > 0 { m.reactions_count.to_string() } else { String::new() }),
                        ("Relative Path".into(), m.rel_path.clone()),
                    ],
                    day_int: m.day_int,
                    entity_type: "media".into(),
                    entity_id: m.id,
                    is_bookmarked: m.is_bookmarked,
                    external_url: String::new(),
                })
                .collect();
            crate::ui::overlays::show_lightbox_gallery(
                &par_act,
                st_act.clone(),
                gallery,
                pos as usize,
                jd_act.clone(),
            );
        });

        let sc = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .build();
        sc.set_child(Some(&grid));
        root.append(&sc);

        let load_more_btn = gtk4::Button::with_label("Load More Media");
        load_more_btn.add_css_class("ig-secondary-btn");
        load_more_btn.set_halign(gtk4::Align::Center);
        load_more_btn.set_visible(false);
        root.append(&load_more_btn);

        let view = Rc::new(Self {
            root,
            parent,
            state,
            filter,
            year_filter,
            search_entry,
            count_lbl,
            items,
            store,
            total_avail,
            load_more_btn,
            chip_buttons,
            tile_px,
            on_jump_day,
        });

        // Wire chips
        for (mf, btn) in view.chip_buttons.borrow().iter() {
            let v_c = view.clone();
            let mf_c = *mf;
            btn.connect_clicked(move |_| {
                v_c.filter.set(mf_c);
                for (k, b) in v_c.chip_buttons.borrow().iter() {
                    if *k == mf_c {
                        b.add_css_class("chip-active");
                    } else {
                        b.remove_css_class("chip-active");
                    }
                }
                v_c.refresh();
            });
        }

        let v_y = view.clone();
        let yl_c = year_labels.clone();
        year_drop.connect_selected_notify(move |dd| {
            let idx = dd.selected() as usize;
            let yr = if idx == 0 {
                None
            } else {
                yl_c.get(idx).and_then(|s| s.parse::<i32>().ok())
            };
            v_y.year_filter.set(yr);
            v_y.refresh();
        });

        let v_s = view.clone();
        view.search_entry.connect_search_changed(move |_| {
            v_s.refresh();
        });

        let v_lm = view.clone();
        view.load_more_btn.connect_clicked(move |_| {
            v_lm.load_page(false);
        });

        // Smooth infinite scroll: auto-fetch next virtualized page near bottom
        let v_inf = view.clone();
        sc.connect_edge_reached(move |_, pos| {
            if pos == gtk4::PositionType::Bottom
                && (v_inf.items.borrow().len() as i64) < v_inf.total_avail.get()
            {
                v_inf.load_page(false);
            }
        });

        let _ = (&view.parent, &view.on_jump_day);
        view
    }

    pub fn apply_scale(&self, scale: f64) {
        self.tile_px.set(crate::ui::theme::px(186, scale));
        let n = self.store.n_items();
        if n > 0 {
            let copy = self.items.borrow().clone();
            let labels: Vec<String> = (0..copy.len()).map(|i| i.to_string()).collect();
            let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            self.store.splice(0, n, &refs);
        }
    }

    pub fn refresh(&self) {
        self.load_page(true);
    }

    fn load_page(&self, reset: bool) {
        let offset = if reset {
            0
        } else {
            self.items.borrow().len() as i64
        };
        let q = self.search_entry.text().to_string();
        let (rows, total) = {
            let mut st = self.state.borrow_mut();
            let t0 = std::time::Instant::now();
            let root_s = st.archive_root.to_string_lossy().to_string();
            let res = st
                .reader
                .as_ref()
                .map(|c| {
                    queries::load_media_page_scoped(
                        c,
                        &root_s,
                        self.filter.get(),
                        &q,
                        st.date_scope,
                        self.year_filter.get(),
                        PAGE_SIZE,
                        offset,
                    )
                })
                .unwrap_or_default();
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;
            res
        };

        self.total_avail.set(total);
        if reset {
            if let Some(ref tc) = self.state.borrow().thumbs {
                tc.bump_generation();
            }
            let old_len = self.store.n_items();
            let placeholders: Vec<String> = (0..rows.len()).map(|i| i.to_string()).collect();
            let refs: Vec<&str> = placeholders.iter().map(|s| s.as_str()).collect();
            self.items.replace(rows);
            self.store.splice(0, old_len, &refs);
        } else {
            let base = self.items.borrow().len();
            let placeholders: Vec<String> = (0..rows.len()).map(|i| (base + i).to_string()).collect();
            let refs: Vec<&str> = placeholders.iter().map(|s| s.as_str()).collect();
            self.items.borrow_mut().extend(rows);
            self.store.splice(base as u32, 0, &refs);
        }

        let loaded = self.items.borrow().len() as i64;
        self.count_lbl.set_text(&format!("{} / {}", format_compact(loaded), format_compact(total)));
        self.load_more_btn.set_visible(loaded < total);
    }
}
