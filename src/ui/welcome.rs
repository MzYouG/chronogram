use crate::models::IngestProgress;
use gtk4::prelude::*;

pub struct WelcomeView {
    pub root: gtk4::Box,
    pub pick_btn: gtk4::Button,
    pub default_btn: gtk4::Button,
    pub progress_box: gtk4::Box,
    pub stage_lbl: gtk4::Label,
    pub detail_lbl: gtk4::Label,
    pub progress_bar: gtk4::ProgressBar,
}

pub fn build_welcome_view(has_default_insta: bool) -> WelcomeView {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
    root.set_halign(gtk4::Align::Center);
    root.set_valign(gtk4::Align::Center);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.set_margin_start(32);
    root.set_margin_end(32);

    let logo = gtk4::Label::new(Some("C"));
    logo.add_css_class("ig-brand-dot");
    logo.set_width_request(64);
    logo.set_height_request(64);
    logo.set_halign(gtk4::Align::Center);
    root.append(&logo);

    let title = gtk4::Label::new(Some("Chronogram"));
    title.add_css_class("title-1");
    root.append(&title);

    let sub = gtk4::Label::new(Some(
        "Ultra-fast Linux native Instagram Archive & Time Machine.\nHandles 10+ years of daily data smoothly on modest laptops.",
    ));
    sub.set_justify(gtk4::Justification::Center);
    sub.add_css_class("ig-subtitle");
    root.append(&sub);

    let btn_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    btn_box.set_halign(gtk4::Align::Center);
    let pick_btn = gtk4::Button::with_label("Open Instagram Export Folder...");
    pick_btn.add_css_class("ig-primary-btn");
    let default_btn = gtk4::Button::with_label("Open /home/youg/Insta");
    default_btn.add_css_class("ig-secondary-btn");
    default_btn.set_visible(has_default_insta);
    btn_box.append(&pick_btn);
    btn_box.append(&default_btn);
    root.append(&btn_box);

    let progress_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    progress_box.set_width_request(460);
    progress_box.add_css_class("ig-card");
    progress_box.set_visible(false);

    let stage_lbl = gtk4::Label::new(Some("Preparing..."));
    stage_lbl.set_xalign(0.0);
    stage_lbl.add_css_class("heading");
    let progress_bar = gtk4::ProgressBar::new();
    progress_bar.set_show_text(true);
    let detail_lbl = gtk4::Label::new(Some(""));
    detail_lbl.set_xalign(0.0);
    detail_lbl.add_css_class("ig-muted");
    detail_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);

    progress_box.append(&stage_lbl);
    progress_box.append(&progress_bar);
    progress_box.append(&detail_lbl);
    root.append(&progress_box);

    let note = gtk4::Label::new(Some(
        "Read-only: your export folder is never modified. Index & cache live in ~/.local/share/chronogram.",
    ));
    note.add_css_class("ig-muted");
    root.append(&note);

    WelcomeView {
        root,
        pick_btn,
        default_btn,
        progress_box,
        stage_lbl,
        detail_lbl,
        progress_bar,
    }
}

impl WelcomeView {
    pub fn set_progress(&self, p: &IngestProgress) {
        self.progress_box.set_visible(true);
        self.pick_btn.set_sensitive(false);
        self.default_btn.set_sensitive(false);
        self.stage_lbl.set_text(&p.stage);
        let frac = if p.total > 0 {
            (p.current as f64 / p.total as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.progress_bar.set_fraction(frac);
        self.progress_bar.set_text(Some(&format!("{:.0}%", frac * 100.0)));
        self.detail_lbl.set_text(&p.detail);
    }

    pub fn set_idle(&self) {
        self.progress_box.set_visible(false);
        self.pick_btn.set_sensitive(true);
        self.default_btn.set_sensitive(true);
    }
}
