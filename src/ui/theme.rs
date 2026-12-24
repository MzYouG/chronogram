use gtk4::gdk;
use gtk4::prelude::*;

pub const STYLE_CSS: &str = include_str!("../../assets/style.css");

pub fn install_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(STYLE_CSS);
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

pub fn apply_window_classes(win: &impl IsA<gtk4::Widget>, dark: bool, turbo: bool, tm: bool) {
    let sm = libadwaita::StyleManager::default();
    sm.set_color_scheme(if dark {
        libadwaita::ColorScheme::ForceDark
    } else {
        libadwaita::ColorScheme::ForceLight
    });
    if dark {
        win.add_css_class("ig-dark");
        win.remove_css_class("ig-light");
    } else {
        win.add_css_class("ig-light");
        win.remove_css_class("ig-dark");
    }
    if turbo {
        win.add_css_class("mode-turbo");
    } else {
        win.remove_css_class("mode-turbo");
    }
    if tm {
        win.add_css_class("mode-timemachine");
    } else {
        win.remove_css_class("mode-timemachine");
    }
}

pub fn avatar_color_index(seed: &str) -> usize {
    let hash = seed
        .bytes()
        .fold(5381u64, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u64));
    (hash as usize) % 12
}

pub fn make_avatar_monogram(name: &str, size: i32) -> gtk4::Label {
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());
    let lbl = gtk4::Label::new(Some(&initial));
    lbl.set_width_request(size);
    lbl.set_height_request(size);
    lbl.set_halign(gtk4::Align::Center);
    lbl.set_valign(gtk4::Align::Center);
    lbl.add_css_class("avatar-circle");
    lbl.add_css_class(&format!("av-c{}", avatar_color_index(name)));
    let sz_cls = if size >= 90 {
        "av-sz-xl"
    } else if size >= 52 {
        "av-sz-lg"
    } else if size >= 34 {
        "av-sz-md"
    } else {
        "av-sz-sm"
    };
    lbl.add_css_class(sz_cls);
    lbl
}
