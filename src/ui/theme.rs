use gtk4::gdk;
use gtk4::prelude::*;
use std::cell::RefCell;

pub const STYLE_CSS: &str = include_str!("../../assets/style.css");

thread_local! {
    static APP_CSS_PROVIDER: RefCell<Option<gtk4::CssProvider>> = const { RefCell::new(None) };
}

/// Scale logical pixel measurements inside CSS cleanly:
/// - Keeps crisp hairlines (`<= 2px`) sharp
/// - Keeps pill radii (`>= 240px`, e.g. `999px`) untouched
/// - Scales typography, spacing, padding, border-radius, and widget min-sizes smoothly.
pub fn scale_css(base_css: &str, scale: f64) -> String {
    let s = scale.clamp(0.75, 1.75);
    if (s - 1.0).abs() < 0.005 {
        return base_css.to_string();
    }
    let mut out = String::with_capacity(base_css.len() + 64);
    let bytes = base_css.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        let ch = bytes[i] as char;
        if ch.is_ascii_digit() {
            let start = i;
            let mut has_dot = false;
            while i < n {
                let c = bytes[i] as char;
                if c.is_ascii_digit() {
                    i += 1;
                } else if c == '.' && !has_dot {
                    has_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            if i + 1 < n
                && bytes[i] == b'p'
                && bytes[i + 1] == b'x'
                && (i + 2 == n || !bytes[i + 2].is_ascii_alphanumeric())
            {
                // Avoid corrupting identifiers ending in digits before `px`
                let prev_ok = start == 0
                    || !matches!(bytes[start - 1], b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'-' | b'#');
                if prev_ok && let Ok(val) = base_css[start..i].parse::<f64>() {
                    if val >= 2.5 && val < 240.0 {
                        let scaled = (val * s * 2.0).round() / 2.0;
                        if (scaled.fract()).abs() < 0.01 {
                            out.push_str(&format!("{scaled:.0}px"));
                        } else {
                            out.push_str(&format!("{scaled:.1}px"));
                        }
                    } else {
                        out.push_str(&base_css[start..i + 2]);
                    }
                    i += 2;
                    continue;
                }
            }
            out.push_str(&base_css[start..i]);
        } else {
            // Preserve UTF-8 multi-byte characters safely
            let ch_utf = base_css[i..].chars().next().unwrap();
            out.push(ch_utf);
            i += ch_utf.len_utf8();
        }
    }
    out
}

pub fn px(base: i32, scale: f64) -> i32 {
    ((base as f64) * scale.clamp(0.75, 1.75)).round().max(1.0) as i32
}

pub fn install_css(initial_scale: f64) {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&scale_css(STYLE_CSS, initial_scale));
    if let Some(display) = gdk::Display::default() {
        // Use USER + 1 so desktop GTK4 theme overrides (e.g. KDE Plasma's gtk-4.0/gtk.css at USER=800)
        // cannot flatten Chronogram's buttons, chips, segmented controls, and window controls.
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER + 1,
        );
    }
    APP_CSS_PROVIDER.with(|slot| *slot.borrow_mut() = Some(provider));
    apply_system_font_dpi(initial_scale);
}

pub fn apply_ui_scale(scale: f64) {
    let s = crate::config::clamp_ui_scale(scale);
    APP_CSS_PROVIDER.with(|slot| {
        if let Some(ref provider) = *slot.borrow() {
            provider.load_from_string(&scale_css(STYLE_CSS, s));
        }
    });
    apply_system_font_dpi(s);
}

fn apply_system_font_dpi(scale: f64) {
    // GTK4 CSS `px` values are unaffected by `gtk-xft-dpi` (only Pango `pt` / default system fonts use it),
    // so coordinating both scales app chrome AND native dialogs/popovers uniformly without double-scaling.
    if let Some(settings) = gtk4::Settings::default() {
        let dpi_x_1024 = ((96.0 * scale.clamp(0.75, 1.75)).round() * 1024.0) as i32;
        settings.set_gtk_xft_dpi(dpi_x_1024);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_css_preserves_hairlines_and_pills() {
        let css = ".card { border: 1px solid red; border-radius: 999px; font-size: 14px; padding: 8px 12px; }";
        let scaled = scale_css(css, 1.25);
        assert!(scaled.contains("1px solid red"));
        assert!(scaled.contains("999px"));
        assert!(scaled.contains("17.5px"));
        assert!(scaled.contains("10px 15px"));
    }

    #[test]
    fn scale_css_handles_utf8_comments() {
        let css = "/* Chronogram — Apple · 14px */\n.a { font-size: 12px; }";
        let scaled = scale_css(css, 1.5);
        assert!(scaled.contains("18px"));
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
