use crate::db::gallery;
use crate::models::*;
use crate::ui::motion::spring_view_swap;
use crate::ui::overlays::LightboxItem;
use crate::ui::theme::{make_avatar_monogram, px};
use crate::ui::AppState;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const PAGE_SIZE: i64 = 180;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GalleryMode {
    Library,
    Albums,
    People,
    Capture,
    Detail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GridDensity {
    Small,
    Medium,
    Large,
}

impl GridDensity {
    fn base_px(self) -> i32 {
        match self {
            GridDensity::Small => 118,
            GridDensity::Medium => 168,
            GridDensity::Large => 226,
        }
    }

    fn max_cols(self) -> u32 {
        match self {
            GridDensity::Small => 12,
            GridDensity::Medium => 8,
            GridDensity::Large => 6,
        }
    }
}

#[derive(Clone)]
struct MediaGridHandles {
    grid: gtk4::GridView,
    scroll: gtk4::ScrolledWindow,
    store: gtk4::StringList,
    items: Rc<RefCell<Vec<GalleryItem>>>,
    total_avail: Rc<Cell<i64>>,
    load_more_btn: gtk4::Button,
}

#[derive(Clone, Copy)]
struct ChipSpec {
    sub_filter: &'static str,
    label: &'static str,
    is_story_split: bool,
}

const LIBRARY_CHIPS: &[ChipSpec] = &[
    ChipSpec { sub_filter: "all", label: "All", is_story_split: false },
    ChipSpec { sub_filter: "photos", label: "Photos", is_story_split: false },
    ChipSpec { sub_filter: "videos", label: "Videos", is_story_split: false },
    ChipSpec { sub_filter: "audio", label: "Voice", is_story_split: false },
    ChipSpec { sub_filter: "posts", label: "Posts", is_story_split: false },
    ChipSpec { sub_filter: "stories", label: "Stories", is_story_split: false },
    ChipSpec { sub_filter: "archived", label: "Archived", is_story_split: false },
    ChipSpec { sub_filter: "ig_cam", label: "IG Camera", is_story_split: true },
    ChipSpec { sub_filter: "uploaded", label: "Uploaded", is_story_split: true },
    ChipSpec { sub_filter: "fx", label: "App FX", is_story_split: true },
    ChipSpec { sub_filter: "reshare", label: "Reshares", is_story_split: true },
    ChipSpec { sub_filter: "unlinked", label: "Unlinked", is_story_split: false },
    ChipSpec { sub_filter: "extless", label: "No-Ext", is_story_split: false },
    ChipSpec { sub_filter: "saved", label: "★ Saved", is_story_split: false },
];

const DETAIL_CHIPS_CAPTURE: &[(&str, &str)] = &[
    ("all", "All"),
    ("photos", "Photos"),
    ("videos", "Videos"),
    ("audio", "Voice"),
    ("ig_cam", "IG Cam"),
    ("uploaded", "Uploaded"),
    ("fx", "App FX"),
    ("reshare", "Reshare"),
];

const DETAIL_CHIPS_PERSON: &[(&str, &str)] = &[
    ("all", "All"),
    ("photos", "Photos"),
    ("videos", "Videos"),
    ("audio", "Voice"),
];

pub struct ExploreView {
    pub root: gtk4::Box,
    #[allow(dead_code)]
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    #[allow(dead_code)]
    on_jump_day: Rc<dyn Fn(i32)>,

    mode: Rc<Cell<GalleryMode>>,
    last_top_mode: Rc<Cell<GalleryMode>>,
    density: Rc<Cell<GridDensity>>,
    tile_px: Rc<Cell<i32>>,
    year_filter: Rc<Cell<Option<i32>>>,
    lib_chip_key: Rc<RefCell<String>>,

    detail_album: Rc<RefCell<GalleryAlbumKind>>,
    detail_title_text: Rc<RefCell<String>>,
    detail_sub_text: Rc<RefCell<String>>,
    detail_sub_filter: Rc<RefCell<String>>,
    detail_back_mode: Rc<Cell<GalleryMode>>,

    search_entry: gtk4::SearchEntry,
    count_lbl: gtk4::Label,
    year_drop: gtk4::DropDown,
    density_box: gtk4::Box,
    seg_buttons: Vec<(GalleryMode, gtk4::Button)>,
    density_buttons: Vec<(GridDensity, gtk4::Button)>,
    lib_chip_buttons: Vec<(&'static str, gtk4::Button)>,

    stack: gtk4::Stack,
    lib_page: gtk4::Box,
    albums_page: gtk4::ScrolledWindow,
    people_page: gtk4::ScrolledWindow,
    capture_page: gtk4::ScrolledWindow,
    detail_page: gtk4::Box,

    lib_grid: MediaGridHandles,
    detail_grid: MediaGridHandles,

    albums_inner: gtk4::Box,
    people_flow: gtk4::FlowBox,
    people_empty_lbl: gtk4::Label,
    capture_inner: gtk4::Box,

    detail_back_btn: gtk4::Button,
    detail_title_lbl: gtk4::Label,
    detail_sub_lbl: gtk4::Label,
    detail_count_lbl: gtk4::Label,
    detail_chips_box: gtk4::Box,

    cover_gen: Rc<Cell<u64>>,
    albums_dirty: Rc<Cell<bool>>,
    people_dirty: Rc<Cell<bool>>,
    capture_dirty: Rc<Cell<bool>>,
    lib_dirty: Rc<Cell<bool>>,
}

fn build_media_grid(
    parent: gtk4::Window,
    state: Rc<RefCell<AppState>>,
    on_jump_day: Rc<dyn Fn(i32)>,
    tile_px: Rc<Cell<i32>>,
    initial_density: GridDensity,
) -> MediaGridHandles {
    let items: Rc<RefCell<Vec<GalleryItem>>> = Rc::new(RefCell::new(Vec::new()));
    let store = gtk4::StringList::new(&[]);
    let total_avail = Rc::new(Cell::new(0i64));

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

        let stack_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        stack_box.set_width_request(sz);
        stack_box.set_height_request(sz);

        let pic = gtk4::Picture::new();
        pic.set_can_shrink(true);
        pic.set_content_fit(gtk4::ContentFit::Cover);
        pic.set_width_request(sz);
        pic.set_height_request(sz);
        pic.set_hexpand(true);
        pic.set_vexpand(true);

        let fallback = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        fallback.add_css_class("ios-audio-tile");
        fallback.set_halign(gtk4::Align::Fill);
        fallback.set_valign(gtk4::Align::Fill);
        fallback.set_hexpand(true);
        fallback.set_vexpand(true);
        let fb_spacer_t = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        fb_spacer_t.set_vexpand(true);
        let fb_icon = gtk4::Image::from_icon_name("audio-input-microphone-symbolic");
        fb_icon.set_pixel_size(26);
        fb_icon.add_css_class("ig-muted");
        let fb_lbl = gtk4::Label::new(None);
        fb_lbl.add_css_class("ig-muted");
        fb_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        fb_lbl.set_max_width_chars(14);
        fb_lbl.set_halign(gtk4::Align::Center);
        let fb_spacer_b = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        fb_spacer_b.set_vexpand(true);
        fallback.append(&fb_spacer_t);
        fallback.append(&fb_icon);
        fallback.append(&fb_lbl);
        fallback.append(&fb_spacer_b);
        fallback.set_visible(false);

        stack_box.append(&pic);
        stack_box.append(&fallback);
        overlay.set_child(Some(&stack_box));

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
        let Some(stack_box) = ov.child().and_downcast::<gtk4::Box>() else {
            return;
        };
        let Some(pic) = stack_box.first_child().and_downcast::<gtk4::Picture>() else {
            return;
        };
        let fallback = pic.next_sibling().and_downcast::<gtk4::Box>();
        let sz = tp_bind.get();
        ov.set_width_request(sz);
        ov.set_height_request(sz);
        stack_box.set_width_request(sz);
        stack_box.set_height_request(sz);
        pic.set_width_request(sz);
        pic.set_height_request(sz);

        let badge = stack_box.next_sibling().and_downcast::<gtk4::Label>();
        let date_lbl = badge
            .as_ref()
            .and_then(|b| b.next_sibling())
            .and_downcast::<gtk4::Label>();

        let list = items_bind.borrow();
        let Some(gi) = list.get(pos) else {
            pic.set_paintable(gtk4::gdk::Paintable::NONE);
            return;
        };
        let m = &gi.media;

        if let Some(ref b) = badge {
            for cls in [
                "media-badge",
                "media-badge-vault",
                "media-badge-cam",
                "media-badge-upload",
                "media-badge-fx",
                "media-badge-reshare",
            ] {
                b.remove_css_class(cls);
            }
            if !m.is_linked {
                b.add_css_class("media-badge-vault");
                b.set_text(if m.is_extless { "VAULT·NOEXT" } else { "VAULT" });
                b.set_visible(true);
            } else {
                let is_vid = m.media_kind == "video";
                match gi.provenance {
                    MediaProvenance::IgCamera => {
                        b.add_css_class("media-badge-cam");
                        b.set_text(if is_vid { "▶ IG CAM" } else { "IG CAM" });
                        b.set_visible(true);
                    }
                    MediaProvenance::Uploaded => {
                        b.add_css_class("media-badge-upload");
                        b.set_text(if is_vid { "▶ UPLOAD" } else { "UPLOAD" });
                        b.set_visible(true);
                    }
                    MediaProvenance::AppEffects => {
                        b.add_css_class("media-badge-fx");
                        b.set_text(if is_vid { "▶ FX" } else { "FX" });
                        b.set_visible(true);
                    }
                    MediaProvenance::Reshare => {
                        b.add_css_class("media-badge-reshare");
                        b.set_text(if is_vid { "▶ RESHARE" } else { "RESHARE" });
                        b.set_visible(true);
                    }
                    _ => {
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
            }
        }
        if let Some(ref d) = date_lbl {
            if sz >= 112 {
                d.set_text(&day_int_to_string(m.day_int));
                d.set_visible(true);
            } else {
                d.set_visible(false);
            }
        }

        let is_non_visual = m.media_kind == "audio" || m.media_kind == "pdf";
        if let Some(ref fb) = fallback {
            fb.set_visible(is_non_visual);
            if is_non_visual
                && let Some(icon) = fb
                    .first_child()
                    .and_then(|c| c.next_sibling())
                    .and_downcast::<gtk4::Image>()
            {
                icon.set_icon_name(Some(if m.media_kind == "pdf" {
                    "x-office-document-symbolic"
                } else {
                    "audio-input-microphone-symbolic"
                }));
                if let Some(lbl) = icon.next_sibling().and_downcast::<gtk4::Label>() {
                    lbl.set_text(&m.basename);
                }
            }
        }
        pic.set_visible(!is_non_visual);
        pic.set_paintable(gtk4::gdk::Paintable::NONE);
        if is_non_visual {
            return;
        }

        let expected_path = m.abs_path.clone();
        let expected_pos = pos as u32;
        let item_weak = item.downgrade();
        let req_px = (sz as f64 * 1.4).clamp(180.0, 340.0) as u32;
        if let Some(tc) = st_bind.borrow().thumbs.clone() {
            tc.request(&expected_path, m.media_kind == "video", req_px, move |tex| {
                if let (Some(t), Some(li)) = (tex, item_weak.upgrade())
                    && li.position() == expected_pos
                    && let Some(o) = li.child().and_downcast::<gtk4::Overlay>()
                    && let Some(sb) = o.child().and_downcast::<gtk4::Box>()
                    && let Some(p) = sb.first_child().and_downcast::<gtk4::Picture>()
                {
                    p.set_paintable(Some(&t));
                }
            });
        }
    });

    let sel = gtk4::NoSelection::new(Some(store.clone()));
    let grid = gtk4::GridView::new(Some(sel), Some(factory));
    grid.add_css_class("ig-clean-grid");
    grid.set_max_columns(initial_density.max_cols());
    grid.set_min_columns(2);
    grid.set_single_click_activate(true);

    let items_act = items.clone();
    let par_act = parent;
    let st_act = state;
    let jd_act = on_jump_day;
    grid.connect_activate(move |_, pos| {
        let gallery: Vec<LightboxItem> = items_act
            .borrow()
            .iter()
            .map(|gi| {
                let m = &gi.media;
                let sender_display = if gi.is_me {
                    "You".to_string()
                } else if !gi.sender.is_empty() {
                    gi.sender.clone()
                } else if matches!(m.source_cat.as_str(), "story" | "post" | "archived_post" | "profile_photo" | "other_content" | "instant") {
                    "You".to_string()
                } else {
                    String::new()
                };
                let mut meta_lines = vec![
                    ("Provenance".into(), gi.provenance.label().into()),
                    ("Source Type".into(), if gi.source_type.is_empty() { m.source_cat.clone() } else { gi.source_type.clone() }),
                    ("Date".into(), format_ts(m.ts_sec)),
                ];
                if !sender_display.is_empty() {
                    meta_lines.push(("Sender".into(), sender_display));
                }
                if !gi.thread_title.is_empty() {
                    meta_lines.push(("Thread".into(), gi.thread_title.clone()));
                }
                meta_lines.push((
                    "Status".into(),
                    if m.is_linked {
                        "Linked in archive export".into()
                    } else {
                        "Unreferenced / Vault file on disk".into()
                    },
                ));
                meta_lines.push(("MIME".into(), m.mime.clone()));
                if m.is_extless {
                    meta_lines.push(("Extensionless".into(), "Yes (detected via magic bytes)".into()));
                }
                if !m.camera_pos.is_empty() {
                    meta_lines.push(("Camera".into(), m.camera_pos.clone()));
                }
                if !m.device_id.is_empty() {
                    meta_lines.push(("Device".into(), m.device_id.clone()));
                }
                if m.reactions_count > 0 {
                    meta_lines.push(("Reactions".into(), m.reactions_count.to_string()));
                }
                meta_lines.push(("Relative Path".into(), m.rel_path.clone()));

                LightboxItem {
                    abs_path: m.abs_path.clone(),
                    media_kind: m.media_kind.clone(),
                    title: m.basename.clone(),
                    subtitle: format!(
                        "{} · {} · {}",
                        gi.provenance.short_badge().if_empty_else(&m.source_cat),
                        m.media_kind,
                        format_bytes(m.size_bytes)
                    ),
                    caption: m.caption.clone(),
                    meta_lines,
                    day_int: m.day_int,
                    entity_type: "media".into(),
                    entity_id: m.id,
                    is_bookmarked: m.is_bookmarked,
                    external_url: String::new(),
                }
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

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    scroll.set_child(Some(&grid));

    let load_more_btn = gtk4::Button::with_label("Load More Media");
    load_more_btn.add_css_class("ig-secondary-btn");
    load_more_btn.set_halign(gtk4::Align::Center);
    load_more_btn.set_visible(false);

    MediaGridHandles {
        grid,
        scroll,
        store,
        items,
        total_avail,
        load_more_btn,
    }
}

trait StrFallback {
    fn if_empty_else<'a>(&'a self, fallback: &'a str) -> &'a str;
}

impl StrFallback for str {
    fn if_empty_else<'a>(&'a self, fallback: &'a str) -> &'a str {
        if self.is_empty() { fallback } else { self }
    }
}

fn library_selection_to_query(key: &str) -> (GalleryAlbumKind, &'static str) {
    match key {
        "photos" => (GalleryAlbumKind::Photos, "all"),
        "videos" => (GalleryAlbumKind::Videos, "all"),
        "audio" => (GalleryAlbumKind::VoiceNotes, "all"),
        "posts" => (GalleryAlbumKind::Posts, "all"),
        "stories" => (GalleryAlbumKind::Stories, "all"),
        "archived" => (GalleryAlbumKind::Archived, "all"),
        "ig_cam" => (GalleryAlbumKind::YourAll, "ig_cam"),
        "uploaded" => (GalleryAlbumKind::YourAll, "uploaded"),
        "fx" => (GalleryAlbumKind::YourAll, "fx"),
        "reshare" => (GalleryAlbumKind::ResharedStories, "all"),
        "unlinked" => (GalleryAlbumKind::UnlinkedVault, "all"),
        "extless" => (GalleryAlbumKind::Extless, "all"),
        "saved" => (GalleryAlbumKind::Favorites, "all"),
        _ => (GalleryAlbumKind::AllMedia, "all"),
    }
}

fn album_subtitle_for_kind(kind: &GalleryAlbumKind) -> &'static str {
    match kind {
        GalleryAlbumKind::YourIgCameraVideos => "Recorded in-app with the Instagram Camera",
        GalleryAlbumKind::YourUploadedVideos => "Uploaded from your phone gallery or share sheet",
        GalleryAlbumKind::YourIgCameraPhotos => "Shot directly with the Instagram Camera",
        GalleryAlbumKind::YourUploadedPhotos => "Uploaded from your phone gallery, library, or share sheet",
        GalleryAlbumKind::YourAppEffectsVideos => "Created with an Instagram creative tool or camera effect",
        GalleryAlbumKind::YourDmSentVideos => "Sent by you in Direct Messages — Meta omits camera vs upload tags on DM exports",
        GalleryAlbumKind::YourDmSentPhotos => "Sent by you in Direct Messages — Meta omits camera vs upload tags on DM exports",
        GalleryAlbumKind::YourAll => "All stories, posts, archived posts, and sent DM media",
        GalleryAlbumKind::ResharedStories => "Posts & reels reshared to your stories",
        GalleryAlbumKind::UnlinkedVault => "Files present on disk but not referenced by export HTML/JSON",
        GalleryAlbumKind::Extless => "Files without extensions identified by magic bytes",
        GalleryAlbumKind::Favorites => "Media items you bookmarked or starred",
        GalleryAlbumKind::Person { is_me: true, .. } => "Stories, posts, archived content, and media sent by you",
        GalleryAlbumKind::Person { is_me: false, .. } => "Photos, videos, GIFs, and voice notes sent in Direct Messages",
        GalleryAlbumKind::Year(_) => "All media captured or shared during this year",
        _ => "Curated smart album from your archive",
    }
}

fn draw_segmented_bar(
    cr: &gtk4::cairo::Context,
    width: f64,
    height: f64,
    segments: &[(i64, (f64, f64, f64))],
    is_dark: bool,
) {
    let total: i64 = segments.iter().map(|(v, _)| (*v).max(0)).sum();
    let r = (height * 0.5).min(8.0);

    // Clip to rounded pill track
    cr.new_sub_path();
    cr.arc(width - r, r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(width - r, height - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(r, height - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    cr.arc(r, r, r, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2);
    cr.close_path();
    cr.clip();

    if is_dark {
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.08);
    } else {
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.07);
    }
    let _ = cr.paint();

    if total <= 0 {
        return;
    }

    let gap = 2.5;
    let non_zero = segments.iter().filter(|(v, _)| *v > 0).count();
    let avail = (width - gap * (non_zero.saturating_sub(1) as f64)).max(1.0);
    let mut x = 0.0;
    for (val, (cr_r, cr_g, cr_b)) in segments {
        if *val <= 0 {
            continue;
        }
        let seg_w = ((*val as f64 / total as f64) * avail).max(4.0);
        cr.set_source_rgb(*cr_r, *cr_g, *cr_b);
        cr.rectangle(x, 0.0, seg_w, height);
        let _ = cr.fill();
        x += seg_w + gap;
    }
}

impl ExploreView {
    pub fn new(
        parent: gtk4::Window,
        state: Rc<RefCell<AppState>>,
        on_jump_day: Rc<dyn Fn(i32)>,
    ) -> Rc<Self> {
        let initial_scale = state.borrow().ui_scale;
        let initial_density = GridDensity::Medium;
        let tile_px = Rc::new(Cell::new(px(initial_density.base_px(), initial_scale)));

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        root.set_margin_start(16);
        root.set_margin_end(16);
        root.set_margin_top(12);
        root.set_margin_bottom(12);

        // Top Chrome Bar: iOS segmented switcher + Search + Year + Density + Count
        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);

        let seg_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        seg_bar.add_css_class("ios-seg-bar");
        let seg_specs: &[(GalleryMode, &str)] = &[
            (GalleryMode::Library, "Library"),
            (GalleryMode::Albums, "Albums"),
            (GalleryMode::People, "People"),
            (GalleryMode::Capture, "Your Capture"),
        ];
        let mut seg_buttons = Vec::new();
        for &(m, label) in seg_specs {
            let b = gtk4::Button::with_label(label);
            b.add_css_class("ios-seg-btn");
            if m == GalleryMode::Library {
                b.add_css_class("ios-seg-active");
            }
            seg_bar.append(&b);
            seg_buttons.push((m, b));
        }

        let search_entry = gtk4::SearchEntry::new();
        search_entry.add_css_class("ig-search");
        search_entry.set_placeholder_text(Some("Filter filenames, captions, folders..."));
        search_entry.set_width_chars(10);
        search_entry.set_hexpand(true);

        let year_labels: Vec<String> = std::iter::once("All Years".to_string())
            .chain((2015..=2026).rev().map(|y| y.to_string()))
            .collect();
        let year_refs: Vec<&str> = year_labels.iter().map(|s| s.as_str()).collect();
        let year_drop = gtk4::DropDown::from_strings(&year_refs);
        year_drop.set_selected(0);

        let density_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        density_box.add_css_class("ios-seg-bar");
        let mut density_buttons = Vec::new();
        for (d, lbl) in [
            (GridDensity::Small, "S"),
            (GridDensity::Medium, "M"),
            (GridDensity::Large, "L"),
        ] {
            let b = gtk4::Button::with_label(lbl);
            b.add_css_class("ios-seg-btn");
            b.add_css_class("ios-density-btn");
            b.set_tooltip_text(Some(match d {
                GridDensity::Small => "Compact mosaic density",
                GridDensity::Medium => "Balanced grid density",
                GridDensity::Large => "Large preview density",
            }));
            if d == initial_density {
                b.add_css_class("ios-seg-active");
            }
            density_box.append(&b);
            density_buttons.push((d, b));
        }

        let count_lbl = gtk4::Label::new(Some("0 items"));
        count_lbl.add_css_class("ig-pill");
        count_lbl.add_css_class("ios-tabular");

        top.append(&seg_bar);
        top.append(&search_entry);
        top.append(&year_drop);
        top.append(&density_box);
        top.append(&count_lbl);
        root.append(&top);

        // Main stack holding all 5 gallery views
        let stack = gtk4::Stack::new();
        stack.set_vexpand(true);
        stack.set_hexpand(true);
        stack.set_transition_type(gtk4::StackTransitionType::None);

        // 1. Library page
        let lib_page = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        let chip_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        chip_sc.set_child(Some(&chips_box));
        lib_page.append(&chip_sc);

        let mut lib_chip_buttons = Vec::new();
        for spec in LIBRARY_CHIPS {
            let b = gtk4::Button::with_label(spec.label);
            b.add_css_class("chip-btn");
            if spec.sub_filter == "all" {
                b.add_css_class("chip-active");
            }
            if spec.is_story_split {
                b.set_tooltip_text(Some("Exact provenance filter from Instagram stories/posts metadata"));
            }
            chips_box.append(&b);
            lib_chip_buttons.push((spec.sub_filter, b));
        }

        let lib_grid = build_media_grid(
            parent.clone(),
            state.clone(),
            on_jump_day.clone(),
            tile_px.clone(),
            initial_density,
        );
        lib_page.append(&lib_grid.scroll);
        lib_page.append(&lib_grid.load_more_btn);
        stack.add_named(&lib_page, Some("library"));

        // 2. Albums page
        let albums_page = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let albums_inner = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
        albums_inner.set_margin_top(6);
        albums_inner.set_margin_bottom(24);
        albums_page.set_child(Some(&albums_inner));
        stack.add_named(&albums_page, Some("albums"));

        // 3. People page
        let people_page = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let people_wrap = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
        people_wrap.set_margin_top(6);
        people_wrap.set_margin_bottom(24);
        let people_hdr = gtk4::Label::new(Some("People & Senders"));
        people_hdr.add_css_class("ios-section-title");
        people_hdr.set_halign(gtk4::Align::Start);
        let people_sub = gtk4::Label::new(Some(
            "\"You\" aggregates your stories, posts, and sent DM media. Other avatars group Direct Message media sent by each contact.",
        ));
        people_sub.add_css_class("ig-muted");
        people_sub.set_wrap(true);
        people_sub.set_xalign(0.0);
        let people_flow = gtk4::FlowBox::new();
        people_flow.set_selection_mode(gtk4::SelectionMode::None);
        people_flow.set_activate_on_single_click(false);
        people_flow.set_row_spacing(14);
        people_flow.set_column_spacing(14);
        people_flow.set_min_children_per_line(2);
        people_flow.set_max_children_per_line(10);
        people_flow.set_homogeneous(true);
        let people_empty_lbl = gtk4::Label::new(Some("No matching people found for the active date scope."));
        people_empty_lbl.add_css_class("ig-muted");
        people_empty_lbl.set_visible(false);
        people_empty_lbl.set_margin_top(28);
        people_wrap.append(&people_hdr);
        people_wrap.append(&people_sub);
        people_wrap.append(&people_flow);
        people_wrap.append(&people_empty_lbl);
        people_page.set_child(Some(&people_wrap));
        stack.add_named(&people_page, Some("people"));

        // 4. Your Capture page
        let capture_page = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let capture_inner = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
        capture_inner.set_margin_top(6);
        capture_inner.set_margin_bottom(24);
        capture_page.set_child(Some(&capture_inner));
        stack.add_named(&capture_page, Some("capture"));

        // 5. Album / Person Detail page
        let detail_page = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        let detail_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        detail_hdr.add_css_class("ios-detail-header");

        let detail_back_btn = gtk4::Button::with_label("‹ Albums");
        detail_back_btn.add_css_class("ig-secondary-btn");
        detail_back_btn.set_valign(gtk4::Align::Center);

        let detail_titles = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        detail_titles.set_hexpand(true);
        let detail_title_lbl = gtk4::Label::new(Some("Album"));
        detail_title_lbl.add_css_class("ios-section-title");
        detail_title_lbl.set_xalign(0.0);
        detail_title_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let detail_sub_lbl = gtk4::Label::new(None);
        detail_sub_lbl.add_css_class("ig-muted");
        detail_sub_lbl.set_xalign(0.0);
        detail_sub_lbl.set_wrap(true);
        detail_titles.append(&detail_title_lbl);
        detail_titles.append(&detail_sub_lbl);

        let detail_count_lbl = gtk4::Label::new(Some("0 items"));
        detail_count_lbl.add_css_class("ig-pill");
        detail_count_lbl.add_css_class("ios-tabular");
        detail_count_lbl.set_valign(gtk4::Align::Center);

        detail_hdr.append(&detail_back_btn);
        detail_hdr.append(&detail_titles);
        detail_hdr.append(&detail_count_lbl);
        detail_page.append(&detail_hdr);

        let detail_chip_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let detail_chips_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        detail_chip_sc.set_child(Some(&detail_chips_box));
        detail_page.append(&detail_chip_sc);

        let detail_grid = build_media_grid(
            parent.clone(),
            state.clone(),
            on_jump_day.clone(),
            tile_px.clone(),
            initial_density,
        );
        detail_page.append(&detail_grid.scroll);
        detail_page.append(&detail_grid.load_more_btn);
        stack.add_named(&detail_page, Some("detail"));

        root.append(&stack);

        let view = Rc::new(Self {
            root,
            parent,
            state,
            on_jump_day,
            mode: Rc::new(Cell::new(GalleryMode::Library)),
            last_top_mode: Rc::new(Cell::new(GalleryMode::Library)),
            density: Rc::new(Cell::new(initial_density)),
            tile_px,
            year_filter: Rc::new(Cell::new(None)),
            lib_chip_key: Rc::new(RefCell::new("all".to_string())),
            detail_album: Rc::new(RefCell::new(GalleryAlbumKind::AllMedia)),
            detail_title_text: Rc::new(RefCell::new(String::new())),
            detail_sub_text: Rc::new(RefCell::new(String::new())),
            detail_sub_filter: Rc::new(RefCell::new("all".to_string())),
            detail_back_mode: Rc::new(Cell::new(GalleryMode::Albums)),
            search_entry,
            count_lbl,
            year_drop,
            density_box,
            seg_buttons,
            density_buttons,
            lib_chip_buttons,
            stack,
            lib_page,
            albums_page,
            people_page,
            capture_page,
            detail_page,
            lib_grid,
            detail_grid,
            albums_inner,
            people_flow,
            people_empty_lbl,
            capture_inner,
            detail_back_btn,
            detail_title_lbl,
            detail_sub_lbl,
            detail_count_lbl,
            detail_chips_box,
            cover_gen: Rc::new(Cell::new(0)),
            albums_dirty: Rc::new(Cell::new(true)),
            people_dirty: Rc::new(Cell::new(true)),
            capture_dirty: Rc::new(Cell::new(true)),
            lib_dirty: Rc::new(Cell::new(true)),
        });

        // Wire segmented switcher
        for (m, btn) in &view.seg_buttons {
            let v_c = view.clone();
            let mode_c = *m;
            btn.connect_clicked(move |_| {
                v_c.switch_mode(mode_c, true);
            });
        }

        // Wire density buttons
        for (d, btn) in &view.density_buttons {
            let v_c = view.clone();
            let d_c = *d;
            btn.connect_clicked(move |_| {
                v_c.set_density(d_c);
            });
        }

        // Wire library filter chips
        for (key, btn) in &view.lib_chip_buttons {
            let v_c = view.clone();
            let key_c = *key;
            btn.connect_clicked(move |_| {
                v_c.lib_chip_key.replace(key_c.to_string());
                for (k, b) in &v_c.lib_chip_buttons {
                    if *k == key_c {
                        b.add_css_class("chip-active");
                    } else {
                        b.remove_css_class("chip-active");
                    }
                }
                v_c.load_grid_page(false, true);
            });
        }

        // Wire year dropdown
        {
            let v_y = view.clone();
            let yl_c = year_labels.clone();
            view.year_drop.connect_selected_notify(move |dd| {
                let idx = dd.selected() as usize;
                let yr = if idx == 0 {
                    None
                } else {
                    yl_c.get(idx).and_then(|s| s.parse::<i32>().ok())
                };
                v_y.year_filter.set(yr);
                match v_y.mode.get() {
                    GalleryMode::Library => v_y.load_grid_page(false, true),
                    GalleryMode::Detail => v_y.load_grid_page(true, true),
                    _ => v_y.lib_dirty.set(true),
                }
            });
        }

        // Wire search entry
        {
            let v_s = view.clone();
            view.search_entry.connect_search_changed(move |_| {
                match v_s.mode.get() {
                    GalleryMode::Library => v_s.load_grid_page(false, true),
                    GalleryMode::Detail => v_s.load_grid_page(true, true),
                    GalleryMode::People => v_s.load_people(),
                    GalleryMode::Albums => v_s.load_albums(),
                    GalleryMode::Capture => {}
                }
            });
        }
        {
            let v_act = view.clone();
            view.search_entry.connect_activate(move |se| {
                if v_act.mode.get() == GalleryMode::Capture && !se.text().trim().is_empty() {
                    v_act.switch_mode(GalleryMode::Library, true);
                }
            });
        }

        // Wire back button on detail view
        {
            let v_b = view.clone();
            view.detail_back_btn.connect_clicked(move |_| {
                let back = v_b.detail_back_mode.get();
                v_b.switch_mode(back, true);
            });
        }

        // Wire Load More & infinite scroll for both grids
        for (is_detail, gh) in [(false, &view.lib_grid), (true, &view.detail_grid)] {
            let v_lm = view.clone();
            gh.load_more_btn.connect_clicked(move |_| {
                v_lm.load_grid_page(is_detail, false);
            });
            let v_inf = view.clone();
            let items_c = gh.items.clone();
            let total_c = gh.total_avail.clone();
            gh.scroll.connect_edge_reached(move |_, pos| {
                if pos == gtk4::PositionType::Bottom
                    && (items_c.borrow().len() as i64) < total_c.get()
                {
                    v_inf.load_grid_page(is_detail, false);
                }
            });
        }

        // Optional direct-start tab env var for automated Wayland QA screenshots
        if let Ok(tab) = std::env::var("CHRONOGRAM_GALLERY_TAB") {
            match tab.trim().to_ascii_lowercase().as_str() {
                "albums" => view.switch_mode(GalleryMode::Albums, false),
                "people" => view.switch_mode(GalleryMode::People, false),
                "capture" => view.switch_mode(GalleryMode::Capture, false),
                "ig_cam_videos" => view.open_album(
                    GalleryAlbumKind::YourIgCameraVideos,
                    "IG Camera Videos",
                    GalleryMode::Capture,
                ),
                "uploaded_videos" => view.open_album(
                    GalleryAlbumKind::YourUploadedVideos,
                    "Uploaded Videos",
                    GalleryMode::Capture,
                ),
                _ => {}
            }
        }

        view
    }

    pub fn apply_scale(self: &Rc<Self>, scale: f64) {
        self.tile_px.set(px(self.density.get().base_px(), scale));
        self.splice_redraw(&self.lib_grid);
        self.splice_redraw(&self.detail_grid);
        if self.mode.get() == GalleryMode::Albums {
            self.load_albums();
        } else if self.mode.get() == GalleryMode::People {
            self.load_people();
        } else {
            self.albums_dirty.set(true);
            self.people_dirty.set(true);
        }
    }

    pub fn refresh(self: &Rc<Self>) {
        self.albums_dirty.set(true);
        self.people_dirty.set(true);
        self.capture_dirty.set(true);
        self.lib_dirty.set(true);
        match self.mode.get() {
            GalleryMode::Library => self.load_grid_page(false, true),
            GalleryMode::Albums => self.load_albums(),
            GalleryMode::People => self.load_people(),
            GalleryMode::Capture => self.load_capture(),
            GalleryMode::Detail => self.load_grid_page(true, true),
        }
    }

    fn splice_redraw(&self, gh: &MediaGridHandles) {
        let n = gh.store.n_items();
        if n > 0 {
            let len = gh.items.borrow().len();
            let labels: Vec<String> = (0..len).map(|i| i.to_string()).collect();
            let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            gh.store.splice(0, n, &refs);
        }
    }

    fn set_density(&self, d: GridDensity) {
        self.density.set(d);
        let scale = self.state.borrow().ui_scale;
        self.tile_px.set(px(d.base_px(), scale));
        for (k, b) in &self.density_buttons {
            if *k == d {
                b.add_css_class("ios-seg-active");
            } else {
                b.remove_css_class("ios-seg-active");
            }
        }
        self.lib_grid.grid.set_max_columns(d.max_cols());
        self.detail_grid.grid.set_max_columns(d.max_cols());
        self.splice_redraw(&self.lib_grid);
        self.splice_redraw(&self.detail_grid);
    }

    fn switch_mode(self: &Rc<Self>, target: GalleryMode, animate: bool) {
        self.mode.set(target);
        if target != GalleryMode::Detail {
            self.last_top_mode.set(target);
        }
        let active_seg = if target == GalleryMode::Detail {
            self.detail_back_mode.get()
        } else {
            target
        };
        for (m, b) in &self.seg_buttons {
            if *m == active_seg {
                b.add_css_class("ios-seg-active");
            } else {
                b.remove_css_class("ios-seg-active");
            }
        }

        let is_grid = matches!(target, GalleryMode::Library | GalleryMode::Detail);
        self.density_box.set_visible(is_grid);
        self.year_drop.set_visible(matches!(target, GalleryMode::Library));
        self.count_lbl.set_visible(target != GalleryMode::Detail);

        match target {
            GalleryMode::Library => {
                self.search_entry.set_placeholder_text(Some("Filter filenames, captions, folders..."));
                self.stack.set_visible_child_name("library");
                if self.lib_dirty.get() || self.lib_grid.store.n_items() == 0 {
                    self.load_grid_page(false, true);
                } else {
                    let loaded = self.lib_grid.items.borrow().len() as i64;
                    let total = self.lib_grid.total_avail.get();
                    self.count_lbl.set_text(&format!("{} / {}", format_compact(loaded), format_compact(total)));
                }
                if animate {
                    spring_view_swap(&self.lib_page, self.state.borrow().motion_mode());
                }
            }
            GalleryMode::Albums => {
                self.search_entry.set_placeholder_text(Some("Filter albums..."));
                self.stack.set_visible_child_name("albums");
                if self.albums_dirty.get() {
                    self.load_albums();
                }
                if animate {
                    spring_view_swap(&self.albums_page, self.state.borrow().motion_mode());
                }
            }
            GalleryMode::People => {
                self.search_entry.set_placeholder_text(Some("Filter people by name..."));
                self.stack.set_visible_child_name("people");
                if self.people_dirty.get() {
                    self.load_people();
                }
                if animate {
                    spring_view_swap(&self.people_page, self.state.borrow().motion_mode());
                }
            }
            GalleryMode::Capture => {
                self.search_entry.set_placeholder_text(Some("Search all media (press Enter)..."));
                self.stack.set_visible_child_name("capture");
                if self.capture_dirty.get() {
                    self.load_capture();
                }
                if animate {
                    spring_view_swap(&self.capture_page, self.state.borrow().motion_mode());
                }
            }
            GalleryMode::Detail => {
                self.search_entry.set_placeholder_text(Some("Filter within this album..."));
                self.stack.set_visible_child_name("detail");
                if animate {
                    spring_view_swap(&self.detail_page, self.state.borrow().motion_mode());
                }
            }
        }
    }

    fn open_album(self: &Rc<Self>, kind: GalleryAlbumKind, title: &str, back_to: GalleryMode) {
        let sub = album_subtitle_for_kind(&kind).to_string();
        self.detail_album.replace(kind.clone());
        self.detail_title_text.replace(title.to_string());
        self.detail_sub_text.replace(sub.clone());
        self.detail_sub_filter.replace("all".to_string());
        self.detail_back_mode.set(back_to);

        self.detail_back_btn.set_label(match back_to {
            GalleryMode::People => "‹ People",
            GalleryMode::Capture => "‹ Your Capture",
            GalleryMode::Library => "‹ Library",
            _ => "‹ Albums",
        });
        self.detail_title_lbl.set_text(title);
        self.detail_sub_lbl.set_text(&sub);

        // Rebuild sub-filter chips tailored to album type
        while let Some(ch) = self.detail_chips_box.first_child() {
            self.detail_chips_box.remove(&ch);
        }
        let chip_specs = match kind {
            GalleryAlbumKind::Person { is_me: false, .. } => DETAIL_CHIPS_PERSON,
            _ => DETAIL_CHIPS_CAPTURE,
        };
        let chip_btns: Rc<RefCell<Vec<(&'static str, gtk4::Button)>>> =
            Rc::new(RefCell::new(Vec::new()));
        for &(key, label) in chip_specs {
            let b = gtk4::Button::with_label(label);
            b.add_css_class("chip-btn");
            if key == "all" {
                b.add_css_class("chip-active");
            }
            let v_c = self.clone();
            let cb_c = chip_btns.clone();
            b.connect_clicked(move |_| {
                v_c.detail_sub_filter.replace(key.to_string());
                for (k, btn) in cb_c.borrow().iter() {
                    if *k == key {
                        btn.add_css_class("chip-active");
                    } else {
                        btn.remove_css_class("chip-active");
                    }
                }
                v_c.load_grid_page(true, true);
            });
            self.detail_chips_box.append(&b);
            chip_btns.borrow_mut().push((key, b));
        }

        // Clear search filter if user was filtering People names or Album titles
        if !self.search_entry.text().is_empty() {
            self.search_entry.set_text("");
        }
        self.switch_mode(GalleryMode::Detail, true);
        self.load_grid_page(true, true);
    }

    fn load_grid_page(&self, is_detail: bool, reset: bool) {
        let gh = if is_detail { &self.detail_grid } else { &self.lib_grid };
        let offset = if reset {
            0
        } else {
            gh.items.borrow().len() as i64
        };
        let q = self.search_entry.text().to_string();
        let (album, sub_filter, yr_opt) = if is_detail {
            (
                self.detail_album.borrow().clone(),
                self.detail_sub_filter.borrow().clone(),
                None,
            )
        } else {
            let key = self.lib_chip_key.borrow().clone();
            let (a, sf) = library_selection_to_query(&key);
            (a, sf.to_string(), self.year_filter.get())
        };

        let (rows, total) = {
            let mut st = self.state.borrow_mut();
            let t0 = std::time::Instant::now();
            let root_s = st.archive_root.to_string_lossy().to_string();
            let res = st
                .reader
                .as_ref()
                .map(|c| {
                    gallery::load_gallery_page(
                        c,
                        &root_s,
                        &album,
                        &sub_filter,
                        &q,
                        st.date_scope,
                        yr_opt,
                        PAGE_SIZE,
                        offset,
                    )
                })
                .unwrap_or_default();
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;
            res
        };

        gh.total_avail.set(total);
        if reset {
            if let Some(ref tc) = self.state.borrow().thumbs {
                tc.bump_generation();
            }
            let old_len = gh.store.n_items();
            let placeholders: Vec<String> = (0..rows.len()).map(|i| i.to_string()).collect();
            let refs: Vec<&str> = placeholders.iter().map(|s| s.as_str()).collect();
            gh.items.replace(rows);
            gh.store.splice(0, old_len, &refs);
            if !is_detail {
                self.lib_dirty.set(false);
            }
        } else {
            let base = gh.items.borrow().len();
            let placeholders: Vec<String> = (0..rows.len()).map(|i| (base + i).to_string()).collect();
            let refs: Vec<&str> = placeholders.iter().map(|s| s.as_str()).collect();
            gh.items.borrow_mut().extend(rows);
            gh.store.splice(base as u32, 0, &refs);
        }

        let loaded = gh.items.borrow().len() as i64;
        let pill_text = format!("{} / {}", format_compact(loaded), format_compact(total));
        self.count_lbl.set_text(&pill_text);
        if is_detail {
            self.detail_count_lbl.set_text(&pill_text);
        }
        gh.load_more_btn.set_visible(loaded < total);
    }

    fn load_albums(self: &Rc<Self>) {
        let cover_gen_id = self.cover_gen.get().wrapping_add(1);
        self.cover_gen.set(cover_gen_id);

        let (media_types, your_capture, year_albums) = {
            let mut st = self.state.borrow_mut();
            let t0 = std::time::Instant::now();
            let root_s = st.archive_root.to_string_lossy().to_string();
            let scope = st.date_scope;
            let res = st
                .reader
                .as_ref()
                .map(|c| gallery::load_album_summaries(c, &root_s, scope))
                .unwrap_or_default();
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;
            res
        };
        self.albums_dirty.set(false);

        while let Some(ch) = self.albums_inner.first_child() {
            self.albums_inner.remove(&ch);
        }

        let q = self.search_entry.text().trim().to_lowercase();
        let match_q = |a: &GalleryAlbumSummary| {
            q.is_empty()
                || a.title.to_lowercase().contains(&q)
                || a.subtitle.to_lowercase().contains(&q)
        };

        let mt_f: Vec<_> = media_types.into_iter().filter(match_q).collect();
        let yc_f: Vec<_> = your_capture.into_iter().filter(match_q).collect();
        let yr_f: Vec<_> = year_albums.into_iter().filter(match_q).collect();

        let total_albums = mt_f.len() + yc_f.len() + yr_f.len();
        self.count_lbl.set_text(&format!("{} albums", total_albums));

        let scale = self.state.borrow().ui_scale;
        let card_w = px(208, scale);
        let card_h = px(152, scale);
        let thumbs = self.state.borrow().thumbs.clone();

        let build_section = |title: &str, subtitle: &str, list: Vec<GalleryAlbumSummary>, back_to: GalleryMode| {
            if list.is_empty() {
                return;
            }
            let hdr_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            let h = gtk4::Label::new(Some(title));
            h.add_css_class("ios-section-title");
            h.set_xalign(0.0);
            let s = gtk4::Label::new(Some(subtitle));
            s.add_css_class("ig-muted");
            s.set_xalign(0.0);
            hdr_box.append(&h);
            hdr_box.append(&s);
            self.albums_inner.append(&hdr_box);

            let flow = gtk4::FlowBox::new();
            flow.set_selection_mode(gtk4::SelectionMode::None);
            flow.set_activate_on_single_click(false);
            flow.set_row_spacing(12);
            flow.set_column_spacing(12);
            flow.set_min_children_per_line(2);
            flow.set_max_children_per_line(7);
            flow.set_homogeneous(true);

            for a in list {
                let btn = gtk4::Button::new();
                btn.add_css_class("ios-album-card");
                btn.set_width_request(card_w);
                btn.set_height_request(card_h);
                btn.set_overflow(gtk4::Overflow::Hidden);

                let ov = gtk4::Overlay::new();
                ov.set_overflow(gtk4::Overflow::Hidden);
                ov.set_width_request(card_w);
                ov.set_height_request(card_h);

                if !a.cover_path.is_empty() {
                    let pic = gtk4::Picture::new();
                    pic.set_can_shrink(true);
                    pic.set_content_fit(gtk4::ContentFit::Cover);
                    pic.set_width_request(card_w);
                    pic.set_height_request(card_h);
                    ov.set_child(Some(&pic));
                    if let Some(ref tc) = thumbs {
                        let p_weak = pic.downgrade();
                        let gen_ref = self.cover_gen.clone();
                        tc.request(&a.cover_path, a.cover_is_video, 320, move |tex| {
                            if gen_ref.get() == cover_gen_id
                                && let (Some(t), Some(p)) = (tex, p_weak.upgrade())
                            {
                                p.set_paintable(Some(&t));
                            }
                        });
                    }
                } else {
                    let empty_bg = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                    empty_bg.add_css_class("ios-album-empty");
                    empty_bg.set_width_request(card_w);
                    empty_bg.set_height_request(card_h);
                    let icon = gtk4::Image::from_icon_name(match a.kind {
                        GalleryAlbumKind::VoiceNotes => "audio-input-microphone-symbolic",
                        GalleryAlbumKind::Favorites => "starred-symbolic",
                        GalleryAlbumKind::YourIgCameraVideos | GalleryAlbumKind::YourIgCameraPhotos => "camera-photo-symbolic",
                        GalleryAlbumKind::YourUploadedVideos | GalleryAlbumKind::YourUploadedPhotos => "folder-pictures-symbolic",
                        _ => "image-x-generic-symbolic",
                    });
                    icon.set_pixel_size(32);
                    icon.add_css_class("ig-muted");
                    icon.set_vexpand(true);
                    icon.set_valign(gtk4::Align::Center);
                    empty_bg.append(&icon);
                    ov.set_child(Some(&empty_bg));
                }

                // Accent pill on capture-split albums
                let pill_info: Option<(&str, &str)> = match a.kind {
                    GalleryAlbumKind::YourIgCameraVideos | GalleryAlbumKind::YourIgCameraPhotos => Some(("IG CAM", "media-badge-cam")),
                    GalleryAlbumKind::YourUploadedVideos | GalleryAlbumKind::YourUploadedPhotos => Some(("UPLOAD", "media-badge-upload")),
                    GalleryAlbumKind::YourAppEffectsVideos => Some(("FX", "media-badge-fx")),
                    GalleryAlbumKind::ResharedStories => Some(("RESHARE", "media-badge-reshare")),
                    GalleryAlbumKind::UnlinkedVault => Some(("VAULT", "media-badge-vault")),
                    _ => None,
                };
                if let Some((txt, cls)) = pill_info {
                    let b = gtk4::Label::new(Some(txt));
                    b.add_css_class(cls);
                    b.set_halign(gtk4::Align::End);
                    b.set_valign(gtk4::Align::Start);
                    b.set_margin_top(8);
                    b.set_margin_end(8);
                    ov.add_overlay(&b);
                }

                let scrim = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
                scrim.add_css_class("ios-album-scrim");
                scrim.set_valign(gtk4::Align::End);
                scrim.set_hexpand(true);
                let t_lbl = gtk4::Label::new(Some(&a.title));
                t_lbl.add_css_class("ios-album-title");
                t_lbl.set_xalign(0.0);
                t_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                let c_lbl = gtk4::Label::new(Some(&format!(
                    "{} · {}",
                    format_compact(a.count),
                    format_bytes(a.bytes)
                )));
                c_lbl.add_css_class("ios-album-count");
                c_lbl.set_xalign(0.0);
                scrim.append(&t_lbl);
                scrim.append(&c_lbl);
                ov.add_overlay(&scrim);

                btn.set_child(Some(&ov));
                let v_c = self.clone();
                let kind_c = a.kind.clone();
                let title_c = a.title.clone();
                btn.connect_clicked(move |_| {
                    v_c.open_album(kind_c.clone(), &title_c, back_to);
                });
                flow.insert(&btn, -1);
            }
            self.albums_inner.append(&flow);
        };

        build_section(
            "Your Media & Capture Source",
            "Split by Instagram in-app camera vs gallery uploads (DM sent files grouped separately because Meta strips camera tags)",
            yc_f,
            GalleryMode::Albums,
        );
        build_section(
            "Media Types",
            "Smart collections automatically grouped from your archive",
            mt_f,
            GalleryMode::Albums,
        );
        build_section(
            "Years",
            "Chronological year albums across your archive history",
            yr_f,
            GalleryMode::Albums,
        );
    }

    fn load_people(self: &Rc<Self>) {
        let cover_gen_id = self.cover_gen.get().wrapping_add(1);
        self.cover_gen.set(cover_gen_id);

        let q = self.search_entry.text().to_string();
        let people = {
            let mut st = self.state.borrow_mut();
            let t0 = std::time::Instant::now();
            let root_s = st.archive_root.to_string_lossy().to_string();
            let scope = st.date_scope;
            let res = st
                .reader
                .as_ref()
                .map(|c| gallery::load_people_media(c, &root_s, scope, &q))
                .unwrap_or_default();
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;
            res
        };
        self.people_dirty.set(false);

        while let Some(ch) = self.people_flow.first_child() {
            self.people_flow.remove(&ch);
        }
        self.people_empty_lbl.set_visible(people.is_empty());
        self.count_lbl.set_text(&format!("{} people", people.len()));

        let scale = self.state.borrow().ui_scale;
        let av_sz = px(82, scale);
        let thumbs = self.state.borrow().thumbs.clone();

        for p in people {
            let btn = gtk4::Button::new();
            btn.add_css_class("ios-person-btn");
            btn.set_focus_on_click(false);

            let col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            col.set_halign(gtk4::Align::Center);
            col.set_valign(gtk4::Align::Start);

            let ring_outer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            ring_outer.add_css_class(if p.is_me {
                "ios-person-ring-me"
            } else {
                "ios-person-ring"
            });
            ring_outer.set_halign(gtk4::Align::Center);
            ring_outer.set_valign(gtk4::Align::Center);
            ring_outer.set_hexpand(false);
            ring_outer.set_vexpand(false);

            let ring_inner = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            ring_inner.add_css_class("story-ring-inner");
            ring_inner.set_halign(gtk4::Align::Center);
            ring_inner.set_valign(gtk4::Align::Center);
            ring_inner.set_hexpand(false);
            ring_inner.set_vexpand(false);
            ring_inner.set_overflow(gtk4::Overflow::Hidden);

            // Overlay with fixed av_sz x av_sz spacer child guarantees exact 1:1 circle measure
            // (overlays default to measure_overlay=false so image aspect ratio never stretches the ring!)
            let circle_ov = gtk4::Overlay::new();
            circle_ov.set_halign(gtk4::Align::Center);
            circle_ov.set_valign(gtk4::Align::Center);
            circle_ov.set_hexpand(false);
            circle_ov.set_vexpand(false);
            circle_ov.add_css_class("story-avatar-round");
            circle_ov.set_overflow(gtk4::Overflow::Hidden);
            let spacer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            spacer.set_size_request(av_sz, av_sz);
            circle_ov.set_child(Some(&spacer));

            if !p.cover_path.is_empty() && p.photos + p.videos > 0 {
                let pic = gtk4::Picture::new();
                pic.set_content_fit(gtk4::ContentFit::Cover);
                pic.set_can_shrink(true);
                pic.set_halign(gtk4::Align::Fill);
                pic.set_valign(gtk4::Align::Fill);
                pic.add_css_class("story-avatar-round");
                pic.set_overflow(gtk4::Overflow::Hidden);
                circle_ov.add_overlay(&pic);
                if let Some(ref tc) = thumbs {
                    let p_weak = pic.downgrade();
                    let gen_ref = self.cover_gen.clone();
                    tc.request(&p.cover_path, p.cover_is_video, 180, move |tex| {
                        if gen_ref.get() == cover_gen_id
                            && let (Some(t), Some(pc)) = (tex, p_weak.upgrade())
                        {
                            pc.set_paintable(Some(&t));
                        }
                    });
                }
            } else {
                let mono = make_avatar_monogram(&p.sender, av_sz);
                mono.set_halign(gtk4::Align::Fill);
                mono.set_valign(gtk4::Align::Fill);
                circle_ov.add_overlay(&mono);
            }
            ring_inner.append(&circle_ov);
            ring_outer.append(&ring_inner);

            let name_lbl = gtk4::Label::new(Some(if p.is_me { "You" } else { &p.sender }));
            name_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            name_lbl.set_max_width_chars(14);
            name_lbl.set_halign(gtk4::Align::Center);
            name_lbl.add_css_class("ig-bold");

            let sub_text = if p.audio > 0 {
                format!(
                    "{} · {}p {}v {}a",
                    format_compact(p.total),
                    format_compact(p.photos),
                    format_compact(p.videos),
                    format_compact(p.audio)
                )
            } else {
                format!(
                    "{} · {}p {}v",
                    format_compact(p.total),
                    format_compact(p.photos),
                    format_compact(p.videos)
                )
            };
            let meta_lbl = gtk4::Label::new(Some(&sub_text));
            meta_lbl.add_css_class("ig-muted");
            meta_lbl.add_css_class("ios-tabular");
            meta_lbl.set_halign(gtk4::Align::Center);

            col.append(&ring_outer);
            col.append(&name_lbl);
            col.append(&meta_lbl);
            btn.set_child(Some(&col));

            let v_c = self.clone();
            let sender_c = p.sender.clone();
            let is_me = p.is_me;
            btn.connect_clicked(move |_| {
                let title = if is_me {
                    "You — All Your Media".to_string()
                } else {
                    sender_c.clone()
                };
                v_c.open_album(
                    GalleryAlbumKind::Person {
                        sender: sender_c.clone(),
                        is_me,
                    },
                    &title,
                    GalleryMode::People,
                );
            });
            self.people_flow.insert(&btn, -1);
        }
    }

    fn load_capture(self: &Rc<Self>) {
        let (bd, is_dark) = {
            let mut st = self.state.borrow_mut();
            let t0 = std::time::Instant::now();
            let scope = st.date_scope;
            let bd = st
                .reader
                .as_ref()
                .map(|c| gallery::load_user_capture_breakdown(c, scope))
                .unwrap_or_default();
            st.last_query_ms = t0.elapsed().as_secs_f64() * 1000.0;
            (bd, st.config.dark_theme)
        };
        self.capture_dirty.set(false);
        self.count_lbl
            .set_text(&format!("{} yours", format_compact(bd.total_user_items)));

        while let Some(ch) = self.capture_inner.first_child() {
            self.capture_inner.remove(&ch);
        }

        // Hero card explaining exact provenance + honest Meta DM limitation
        let hero = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        hero.add_css_class("ios-capture-hero");

        let hero_top = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        let ht_text = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
        ht_text.set_hexpand(true);
        let title = gtk4::Label::new(Some("Your Media — In-App Camera vs Uploaded"));
        title.add_css_class("ios-section-title");
        title.set_xalign(0.0);
        title.set_wrap(true);
        let tagged_vids = bd.ig_cam_videos + bd.uploaded_videos + bd.app_effect_videos;
        let desc_str = format!(
            "{} story/post videos carry exact Meta capture tags ({} Instagram Camera · {} Uploaded · {} App FX). {} sent DM videos are separated because Meta strips camera vs upload tags from DM exports.",
            format_compact(tagged_vids),
            format_compact(bd.ig_cam_videos),
            format_compact(bd.uploaded_videos),
            format_compact(bd.app_effect_videos),
            format_compact(bd.dm_sent_videos),
        );
        let desc = gtk4::Label::new(Some(&desc_str));
        desc.add_css_class("ig-muted");
        desc.set_wrap(true);
        desc.set_xalign(0.0);
        ht_text.append(&title);
        ht_text.append(&desc);

        let all_btn = gtk4::Button::with_label(&format!(
            "Browse All {} ›",
            format_compact(bd.total_user_items)
        ));
        all_btn.add_css_class("ig-primary-btn");
        all_btn.set_valign(gtk4::Align::Center);
        {
            let v_c = self.clone();
            all_btn.connect_clicked(move |_| {
                v_c.open_album(GalleryAlbumKind::YourAll, "All Your Media", GalleryMode::Capture);
            });
        }

        hero_top.append(&ht_text);
        hero_top.append(&all_btn);
        hero.append(&hero_top);

        // Video segmented bar
        let vid_bar_hdr = gtk4::Label::new(Some("Videos by Capture Origin"));
        vid_bar_hdr.add_css_class("ig-bold");
        vid_bar_hdr.set_xalign(0.0);
        vid_bar_hdr.set_margin_top(4);
        let vid_bar = gtk4::DrawingArea::new();
        vid_bar.set_content_height(16);
        vid_bar.set_hexpand(true);
        let v_segs = vec![
            (bd.ig_cam_videos, (1.0, 0.624, 0.039)),    // #ff9f0a
            (bd.uploaded_videos, (0.039, 0.518, 1.0)),  // #0a84ff
            (bd.app_effect_videos, (0.749, 0.353, 0.949)), // #bf5af2
            (bd.reshared_stories, (1.0, 0.216, 0.373)), // #ff375f
            (bd.dm_sent_videos, (0.188, 0.820, 0.345)), // #30d158
        ];
        {
            let segs_c = v_segs.clone();
            vid_bar.set_draw_func(move |_, cr, w, h| {
                draw_segmented_bar(cr, w as f64, h as f64, &segs_c, is_dark);
            });
        }
        hero.append(&vid_bar_hdr);
        hero.append(&vid_bar);

        // Legend row
        let legend = gtk4::FlowBox::new();
        legend.set_selection_mode(gtk4::SelectionMode::None);
        legend.set_row_spacing(6);
        legend.set_column_spacing(14);
        legend.set_max_children_per_line(6);
        for (dot_cls, lbl_txt) in [
            ("ios-dot-cam", format!("IG Camera ({})", format_compact(bd.ig_cam_videos))),
            ("ios-dot-upload", format!("Uploaded ({})", format_compact(bd.uploaded_videos))),
            ("ios-dot-fx", format!("App FX ({})", format_compact(bd.app_effect_videos))),
            ("ios-dot-reshare", format!("Reshares ({})", format_compact(bd.reshared_stories))),
            ("ios-dot-dm", format!("DM Sent, no tag ({})", format_compact(bd.dm_sent_videos))),
        ] {
            let item = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let dot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            dot.add_css_class("ios-capture-dot");
            dot.add_css_class(dot_cls);
            dot.set_valign(gtk4::Align::Center);
            let l = gtk4::Label::new(Some(&lbl_txt));
            l.add_css_class("ig-muted");
            l.add_css_class("ios-tabular");
            item.append(&dot);
            item.append(&l);
            legend.insert(&item, -1);
        }
        hero.append(&legend);

        // Photo segmented bar
        let pho_bar_hdr = gtk4::Label::new(Some("Photos by Capture Origin"));
        pho_bar_hdr.add_css_class("ig-bold");
        pho_bar_hdr.set_xalign(0.0);
        pho_bar_hdr.set_margin_top(6);
        let pho_bar = gtk4::DrawingArea::new();
        pho_bar.set_content_height(14);
        pho_bar.set_hexpand(true);
        let p_segs = vec![
            (bd.ig_cam_photos, (1.0, 0.624, 0.039)),
            (bd.uploaded_photos, (0.039, 0.518, 1.0)),
            (bd.dm_sent_photos, (0.188, 0.820, 0.345)),
        ];
        {
            let segs_c = p_segs;
            pho_bar.set_draw_func(move |_, cr, w, h| {
                draw_segmented_bar(cr, w as f64, h as f64, &segs_c, is_dark);
            });
        }
        hero.append(&pho_bar_hdr);
        hero.append(&pho_bar);

        let pho_legend = gtk4::FlowBox::new();
        pho_legend.set_selection_mode(gtk4::SelectionMode::None);
        pho_legend.set_row_spacing(6);
        pho_legend.set_column_spacing(14);
        pho_legend.set_max_children_per_line(6);
        for (dot_cls, lbl_txt) in [
            ("ios-dot-cam", format!("IG Camera ({})", format_compact(bd.ig_cam_photos))),
            ("ios-dot-upload", format!("Uploaded ({})", format_compact(bd.uploaded_photos))),
            ("ios-dot-dm", format!("DM Sent, no tag ({})", format_compact(bd.dm_sent_photos))),
        ] {
            let item = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let dot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            dot.add_css_class("ios-capture-dot");
            dot.add_css_class(dot_cls);
            dot.set_valign(gtk4::Align::Center);
            let l = gtk4::Label::new(Some(&lbl_txt));
            l.add_css_class("ig-muted");
            l.add_css_class("ios-tabular");
            item.append(&dot);
            item.append(&l);
            pho_legend.insert(&item, -1);
        }
        hero.append(&pho_legend);
        self.capture_inner.append(&hero);

        // Stat card helper
        let vid_total = (bd.ig_cam_videos
            + bd.uploaded_videos
            + bd.app_effect_videos
            + bd.reshared_stories
            + bd.dm_sent_videos)
            .max(1);
        let pho_total = (bd.ig_cam_photos + bd.uploaded_photos + bd.dm_sent_photos).max(1);

        let make_section = |heading: &str, max_cols: u32, cards: Vec<(GalleryAlbumKind, &str, &str, i64, i64, &str)>| {
            let h = gtk4::Label::new(Some(heading));
            h.add_css_class("ios-section-title");
            h.set_xalign(0.0);
            self.capture_inner.append(&h);

            let grid = gtk4::Grid::new();
            grid.set_column_homogeneous(true);
            grid.set_row_spacing(12);
            grid.set_column_spacing(12);
            grid.set_hexpand(true);

            for (idx, (kind, title, sub, count, denom, dot_cls)) in cards.into_iter().enumerate() {
                let btn = gtk4::Button::new();
                btn.add_css_class("ios-capture-stat");
                btn.set_focus_on_click(false);
                btn.set_hexpand(true);
                let v = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

                let top_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let dot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                dot.add_css_class("ios-capture-dot");
                dot.add_css_class(dot_cls);
                dot.set_valign(gtk4::Align::Center);
                let t = gtk4::Label::new(Some(title));
                t.add_css_class("ig-bold");
                t.set_xalign(0.0);
                t.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                t.set_hexpand(true);
                let pct = gtk4::Label::new(Some(&format!("{:.1}%", (count as f64 / denom as f64) * 100.0)));
                pct.add_css_class("ig-pill");
                pct.add_css_class("ios-tabular");
                top_row.append(&dot);
                top_row.append(&t);
                top_row.append(&pct);

                let num = gtk4::Label::new(Some(&format_compact(count)));
                num.add_css_class("profile-stat-num");
                num.set_xalign(0.0);

                let s = gtk4::Label::new(Some(sub));
                s.add_css_class("ig-muted");
                s.set_xalign(0.0);
                s.set_wrap(true);
                s.set_max_width_chars(28);

                v.append(&top_row);
                v.append(&num);
                v.append(&s);
                btn.set_child(Some(&v));

                let v_c = self.clone();
                let title_s = title.to_string();
                btn.connect_clicked(move |_| {
                    v_c.open_album(kind.clone(), &title_s, GalleryMode::Capture);
                });
                let col = (idx as i32) % (max_cols as i32);
                let row = (idx as i32) / (max_cols as i32);
                grid.attach(&btn, col, row, 1, 1);
            }
            self.capture_inner.append(&grid);
        };

        make_section(
            "Videos — Instagram App Camera vs Uploaded",
            3,
            vec![
                (
                    GalleryAlbumKind::YourIgCameraVideos,
                    "IG Camera Videos",
                    "Recorded in-app with the Instagram Camera",
                    bd.ig_cam_videos,
                    vid_total,
                    "ios-dot-cam",
                ),
                (
                    GalleryAlbumKind::YourUploadedVideos,
                    "Uploaded Videos",
                    "Uploaded from your phone gallery or share sheet",
                    bd.uploaded_videos,
                    vid_total,
                    "ios-dot-upload",
                ),
                (
                    GalleryAlbumKind::YourAppEffectsVideos,
                    "App Effect Videos",
                    "Created with Instagram creative tools & effects",
                    bd.app_effect_videos,
                    vid_total,
                    "ios-dot-fx",
                ),
                (
                    GalleryAlbumKind::ResharedStories,
                    "Reshared Stories",
                    "Feed posts & reels reshared into stories",
                    bd.reshared_stories,
                    vid_total,
                    "ios-dot-reshare",
                ),
                (
                    GalleryAlbumKind::YourDmSentVideos,
                    "DM Sent Videos",
                    "Sent by you in DMs (Meta omits camera vs upload tag)",
                    bd.dm_sent_videos,
                    vid_total,
                    "ios-dot-dm",
                ),
            ],
        );

        make_section(
            "Photos — Instagram App Camera vs Uploaded",
            3,
            vec![
                (
                    GalleryAlbumKind::YourIgCameraPhotos,
                    "IG Camera Photos",
                    "Shot directly with the Instagram Camera",
                    bd.ig_cam_photos,
                    pho_total,
                    "ios-dot-cam",
                ),
                (
                    GalleryAlbumKind::YourUploadedPhotos,
                    "Uploaded Photos",
                    "Uploaded from your phone gallery or share sheet",
                    bd.uploaded_photos,
                    pho_total,
                    "ios-dot-upload",
                ),
                (
                    GalleryAlbumKind::YourDmSentPhotos,
                    "DM Sent Photos",
                    "Sent by you in DMs (Meta omits camera vs upload tag)",
                    bd.dm_sent_photos,
                    pho_total,
                    "ios-dot-dm",
                ),
            ],
        );
    }
}
