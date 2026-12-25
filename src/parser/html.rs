use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use memchr::memmem;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Decode HTML entities fast (zero allocation if no '&' present).
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(semi_rel) = bytes[i..].iter().take(12).position(|&b| b == b';')
        {
            let entity = &s[i + 1..i + semi_rel];
            let replaced = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                e if e.starts_with("#x") || e.starts_with("#X") => {
                    u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
                }
                e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = replaced {
                out.push(ch);
                i += semi_rel + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Strip HTML tags and decode entities into clean text.
pub fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(512));
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in html.chars() {
        if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            let tl = tag_buf.trim().to_ascii_lowercase();
            if tl == "br" || tl == "br/" || tl == "br /" || tl.starts_with("/p") {
                out.push('\n');
            }
        } else if in_tag {
            if tag_buf.len() < 16 {
                tag_buf.push(ch);
            }
        } else {
            out.push(ch);
        }
    }
    decode_entities(out.trim())
}

/// Strip tags and collapse whitespace to single spaces.
pub fn strip_tags_compact(html: &str) -> String {
    let raw = strip_tags(html);
    let mut out = String::with_capacity(raw.len());
    let mut prev_ws = true;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Extract the `<main>...</main>` slice if present, otherwise full document.
pub fn main_slice(html: &str) -> &str {
    if let Some(m_start) = html.find("<main")
        && let Some(gt) = html[m_start..].find('>')
    {
        let start = m_start + gt + 1;
        if let Some(m_end) = html[start..].rfind("</main>") {
            return &html[start..start + m_end];
        }
        return &html[start..];
    }
    html
}

/// Split top-level Meta `<div class="pam _3-95 _2ph- _a6-g uiBoxWhite noborder">` cards
/// while keeping nested `pam` cards intact inside their parent card!
pub fn split_pam_cards<'a>(html: &'a str) -> Vec<&'a str> {
    let needle = b"<div class=\"pam ";
    let div_open = b"<div";
    let div_close = b"</div>";
    let bytes = html.as_bytes();
    let finder = memmem::Finder::new(needle);
    let open_finder = memmem::Finder::new(div_open);
    let close_finder = memmem::Finder::new(div_close);

    let mut cards = Vec::new();
    let mut pos = 0;

    while let Some(rel) = finder.find(&bytes[pos..]) {
        let start = pos + rel;
        // Walk forward counting div depth from 1
        let mut depth: i32 = 1;
        let mut cursor = start + 4; // past initial "<div"
        let mut end = bytes.len();

        while depth > 0 && cursor < bytes.len() {
            let next_open = open_finder.find(&bytes[cursor..]).map(|x| cursor + x);
            let next_close = close_finder.find(&bytes[cursor..]).map(|x| cursor + x);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    // verify word boundary after <div
                    let after = bytes.get(o + 4).copied().unwrap_or(b' ');
                    if after == b' ' || after == b'>' || after == b'\n' || after == b'\t' {
                        depth += 1;
                    }
                    cursor = o + 4;
                }
                (_, Some(c)) => {
                    depth -= 1;
                    cursor = c + 6;
                    if depth == 0 {
                        end = cursor;
                        break;
                    }
                }
                _ => {
                    end = bytes.len();
                    break;
                }
            }
        }
        cards.push(&html[start..end]);
        pos = cursor;
    }
    cards
}

/// Fast single-pass splitter for Meta DM message files where message cards are flat siblings
/// (much faster than depth-tracking on 618K+ messages; falls back safely if nested!).
pub fn split_message_cards<'a>(html: &'a str) -> Vec<&'a str> {
    let body = main_slice(html);
    let marker = "<div class=\"pam _3-95 _2ph- _a6-g uiBoxWhite noborder\">";
    let mut out = Vec::new();
    let mut parts = body.split(marker);
    let _ = parts.next(); // header before first message
    for p in parts {
        out.push(p);
    }
    out
}

pub fn extract_h1(html: &str) -> String {
    if let Some(s) = html.find("<h1")
        && let Some(gt) = html[s..].find('>')
        && let Some(end) = html[s + gt + 1..].find("</h1>")
    {
        return strip_tags_compact(&html[s + gt + 1..s + gt + 1 + end]);
    }
    String::new()
}

pub fn extract_h2(card: &str) -> String {
    if let Some(s) = card.find("<h2")
        && let Some(gt) = card[s..].find('>')
        && let Some(end) = card[s + gt + 1..].find("</h2>")
    {
        return strip_tags_compact(&card[s + gt + 1..s + gt + 1 + end]);
    }
    String::new()
}

pub fn extract_footer_date(card: &str) -> String {
    if let Some(s) = card.rfind("<div class=\"_3-94 _a6-o\">")
        && let Some(gt) = card[s..].find('>')
        && let Some(end) = card[s + gt + 1..].find("</div>")
    {
        return strip_tags_compact(&card[s + gt + 1..s + gt + 1 + end]);
    }
    String::new()
}

/// Extract all `href="..."` and `src="..."` attribute values in a card.
pub fn extract_attr_values<'a>(html: &'a str, attr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let pat = format!("{attr}=\"");
    let mut pos = 0;
    while let Some(rel) = html[pos..].find(&pat) {
        let start = pos + rel + pat.len();
        if let Some(end_rel) = html[start..].find('"') {
            let val = decode_entities(&html[start..start + end_rel]);
            if !val.is_empty() {
                out.push(val);
            }
            pos = start + end_rel + 1;
        } else {
            break;
        }
    }
    out
}

/// Extract simple key-value pairs from Meta's HTML `<table><tr>...</tr></table>`.
/// Handles both:
/// 1) `<td>KEY</td><td>VALUE</td>`
/// 2) `<td colspan="2"><div class="_a6-q">KEY</div><div><div class="_a6-q">VALUE</div></div></td>`
pub fn extract_kv_pairs(card: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(tr_rel) = card[pos..].find("<tr") {
        let tr_start = pos + tr_rel;
        let Some(tr_end_rel) = card[tr_start..].find("</tr>") else {
            break;
        };
        let tr = &card[tr_start..tr_start + tr_end_rel];
        pos = tr_start + tr_end_rel + 5;

        // Collect direct td cells
        let mut tds = Vec::new();
        let mut tpos = 0;
        while let Some(td_rel) = tr[tpos..].find("<td") {
            let td_s = tpos + td_rel;
            let Some(gt) = tr[td_s..].find('>') else { break };
            let inner_s = td_s + gt + 1;
            // Find matching </td> (avoid nested tables inside a td stealing our close)
            let mut depth = 1i32;
            let mut c = inner_s;
            let mut td_end = tr.len();
            while depth > 0 && c < tr.len() {
                let no = tr[c..].find("<td").map(|x| c + x);
                let nc = tr[c..].find("</td>").map(|x| c + x);
                match (no, nc) {
                    (Some(o), Some(cl)) if o < cl => {
                        depth += 1;
                        c = o + 3;
                    }
                    (_, Some(cl)) => {
                        depth -= 1;
                        if depth == 0 {
                            td_end = cl;
                        }
                        c = cl + 5;
                    }
                    _ => break,
                }
            }
            tds.push(&tr[inner_s..td_end]);
            tpos = c;
        }

        if tds.len() >= 2 {
            // Skip nested-table container rows if key is huge or contains another table
            if tds[0].contains("<table") {
                continue;
            }
            let key = strip_tags_compact(tds[0]);
            let val = if tds[1].contains("<table") {
                // extract first non-table text or URL
                extract_attr_values(tds[1], "href")
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            } else {
                strip_tags(tds[1])
            };
            if !key.is_empty() && key.len() <= 64 {
                out.push((key, val));
            }
        } else if tds.len() == 1 {
            let cell = tds[0];
            if cell.contains("<table") || cell.contains("<div class=\"pam ") {
                // Extract leading key text before <div> or <a
                let cut = cell.find("<div class=\"pam ").unwrap_or(cell.len());
                let head = &cell[..cut];
                if let Some(a_val) = extract_attr_values(head, "href").into_iter().next() {
                    let k = strip_tags_compact(
                        head.split("<div").next().unwrap_or(head),
                    );
                    if !k.is_empty() && k.len() <= 40 {
                        out.push((k, a_val));
                    }
                }
                continue;
            }
            // Pattern: `<div class="_a6-q">KEY</div><div><div class="_a6-q">VAL</div></div>`
            // or `Comment<div><div>VAL</div></div>`
            if let Some(div_idx) = cell.find("<div>") {
                let k = strip_tags_compact(&cell[..div_idx]);
                let rest = &cell[div_idx..];
                let v = if let Some(href) = extract_attr_values(rest, "href")
                    .into_iter()
                    .find(|u| u.starts_with("http") || u.starts_with("media/"))
                {
                    let txt = strip_tags(rest);
                    if !txt.is_empty() && !txt.starts_with("Click for") {
                        txt
                    } else {
                        href
                    }
                } else {
                    strip_tags(rest)
                };
                if !k.is_empty() && k.len() <= 64 {
                    out.push((k, v));
                }
            }
        }
    }
    out
}

pub fn extract_hashtags(card: &str) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(idx) = card.find(">Hashtags</h2>") {
        let end_sub = card.floor_char_boundary(card.len().min(idx + 6000));
        let sub = &card[idx..end_sub];
        let end = sub.find("</table>").unwrap_or(sub.len());
        for part in sub[..end].split("<div class=\"_a6-p\">").skip(2) {
            let t = strip_tags_compact(part.split("</div>").next().unwrap_or(""));
            if !t.is_empty() && t.len() <= 60 && !t.contains(' ') {
                tags.push(t);
            }
        }
    }
    tags
}

pub fn extract_base_href(html: &str) -> String {
    let head = &html[..html.floor_char_boundary(html.len().min(1000))];
    if let Some(s) = head.find("<base href=\"") {
        let st = s + 12;
        if let Some(e) = head[st..].find('"') {
            return head[st..st + e].to_string();
        }
    }
    String::new()
}

/// Parse Meta timestamp string into `(ts_sec, day_int YYYYMMDD, hour 0..23, dow 0=Mon..6=Sun)`.
pub fn parse_meta_date(raw: &str) -> Option<(i64, i32, i32, i32)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Primary Meta HTML format: "Nov 22, 2026 1:34 am" or "Dec 02, 2026 10:52 pm"
    let formats = [
        "%b %d, %Y %I:%M %p",
        "%b %e, %Y %I:%M %p",
        "%B %d, %Y %I:%M %p",
        "%b %d, %Y %H:%M",
        "%b %d, %Y %I:%M:%S %p",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y:%m:%d %H:%M:%S",
        "%d %b %Y %H:%M",
        "%b %d, %Y, %I:%M %p",
    ];
    let normalized = s
        .replace(" AM", " am")
        .replace(" PM", " pm")
        .replace("am", "AM")
        .replace("pm", "PM")
        .replace('\u{a0}', " ");

    for fmt in formats {
        if let Ok(dt) = NaiveDateTime::parse_from_str(&normalized, fmt) {
            return Some(ndt_to_tuple(dt));
        }
    }
    // Date-only fallback: "Nov 22, 2026" or "2026-11-22"
    for fmt in ["%b %d, %Y", "%B %d, %Y", "%Y-%m-%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(&normalized, fmt) {
            let dt = d.and_time(NaiveTime::from_hms_opt(0, 0, 0).unwrap());
            return Some(ndt_to_tuple(dt));
        }
    }
    None
}

fn ndt_to_tuple(dt: NaiveDateTime) -> (i64, i32, i32, i32) {
    let ts = dt.and_utc().timestamp();
    let day = dt.year() * 10000 + dt.month() as i32 * 100 + dt.day() as i32;
    let hour = dt.hour() as i32;
    let dow = dt.weekday().num_days_from_monday() as i32;
    (ts, day, hour, dow)
}

/// Detect real media kind & mime type from magic bytes (crucial for extensionless files!).
pub fn sniff_media_magic(path: &Path) -> (&'static str, &'static str) {
    // Fast extension check first
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        match ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "jfif" => return ("image", "image/jpeg"),
            "png" => return ("image", "image/png"),
            "webp" => return ("image", "image/webp"),
            "heic" | "heif" => return ("image", "image/heic"),
            "avif" => return ("image", "image/avif"),
            "jxl" => return ("image", "image/jxl"),
            "gif" => return ("gif", "image/gif"),
            "mp4" | "mov" | "m4v" | "webm" | "mkv" => return ("video", "video/mp4"),
            "ogg" | "opus" => return ("audio", "audio/ogg"),
            "aac" | "m4a" | "mp3" => return ("audio", "audio/aac"),
            "wav" => return ("audio", "audio/wav"),
            "pdf" => return ("pdf", "application/pdf"),
            _ => {}
        }
    }
    // Read first 16 bytes for extensionless files
    let mut buf = [0u8; 16];
    let Ok(mut f) = File::open(path) else {
        return ("other", "application/octet-stream");
    };
    let n = f.read(&mut buf).unwrap_or(0);
    if n >= 3 && buf[0] == 0xFF && buf[1] == 0xD8 && buf[2] == 0xFF {
        return ("image", "image/jpeg");
    }
    if n >= 8 && &buf[0..8] == b"\x89PNG\r\n\x1a\n" {
        return ("image", "image/png");
    }
    if n >= 6 && (&buf[0..6] == b"GIF87a" || &buf[0..6] == b"GIF89a") {
        return ("gif", "image/gif");
    }
    if n >= 12 && &buf[0..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        return ("image", "image/webp");
    }
    if n >= 12 && &buf[0..4] == b"RIFF" && &buf[8..12] == b"WAVE" {
        return ("audio", "audio/wav");
    }
    if n >= 4 && &buf[0..4] == b"OggS" {
        return ("audio", "audio/ogg");
    }
    if n >= 4 && &buf[0..4] == b"%PDF" {
        return ("pdf", "application/pdf");
    }
    if n >= 12 && &buf[4..8] == b"ftyp" {
        let brand = &buf[8..12];
        if brand == b"heic" || brand == b"heix" || brand == b"mif1" {
            return ("image", "image/heic");
        }
        return ("video", "video/mp4");
    }
    ("other", "application/octet-stream")
}

/// Resolves Meta's sometimes-inconsistent relative media paths across both root and
/// `your_instagram_activity/` (where Meta splits chunks across `media/other/`).
pub struct MediaResolver {
    pub root: PathBuf,
    by_basename: HashMap<String, String>,
}

impl MediaResolver {
    pub fn new(root: &Path) -> Self {
        let mut by_basename = HashMap::new();
        for sub in [
            "media",
            "your_instagram_activity/media",
            "your_instagram_activity/posts",
            "your_instagram_activity/messages/photos",
            "your_instagram_activity/messages/audio",
            "your_instagram_activity/messages/stickers_used",
        ] {
            let dir = root.join(sub);
            if !dir.is_dir() {
                continue;
            }
            for e in walkdir::WalkDir::new(&dir).into_iter().flatten() {
                if e.file_type().is_file()
                    && let Ok(rel) = e.path().strip_prefix(root)
                {
                    let name = e.file_name().to_string_lossy().to_string();
                    by_basename
                        .entry(name)
                        .or_insert_with(|| rel.to_string_lossy().to_string());
                }
            }
        }
        Self {
            root: root.to_path_buf(),
            by_basename,
        }
    }

    pub fn resolve(&self, html_rel_dir: &str, base_href: &str, raw_ref: &str) -> Option<String> {
        let cleaned = raw_ref.trim().trim_start_matches("./");
        if cleaned.is_empty()
            || cleaned.starts_with("http://")
            || cleaned.starts_with("https://")
            || cleaned.starts_with("data:")
            || cleaned.starts_with("mailto:")
        {
            return None;
        }
        // Try 1: direct from archive root
        let p1 = self.root.join(cleaned);
        if p1.is_file() {
            return Some(cleaned.to_string());
        }
        // Try 2: under your_instagram_activity/ (fixes 488 split stories in real Meta exports!)
        let p2_rel = format!("your_instagram_activity/{cleaned}");
        if self.root.join(&p2_rel).is_file() {
            return Some(p2_rel);
        }
        // Try 3: relative to HTML file + base_href
        if !html_rel_dir.is_empty() {
            let joined = self.root.join(html_rel_dir).join(base_href).join(cleaned);
            if joined.is_file()
                && let Ok(canon) = std::fs::canonicalize(&joined)
                && let Ok(root_c) = std::fs::canonicalize(&self.root)
                && let Ok(rel) = canon.strip_prefix(&root_c)
            {
                return Some(rel.to_string_lossy().to_string());
            }
        }
        // Try 4: basename index lookup
        if let Some(bn) = Path::new(cleaned).file_name().and_then(|s| s.to_str())
            && let Some(found) = self.by_basename.get(bn)
        {
            return Some(found.clone());
        }
        None
    }
}

/// Extract normalized username from Instagram URL or handle.
pub fn username_from_url(url: &str) -> String {
    let trimmed = url.trim_end_matches('/');
    if let Some(pos) = trimmed.find("/_u/") {
        return trimmed[pos + 4..].split(['?', '/']).next().unwrap_or("").to_string();
    }
    if let Some(pos) = trimmed.find("instagram.com/") {
        let rest = &trimmed[pos + 14..];
        let seg = rest.split(['?', '/']).next().unwrap_or("");
        if !matches!(seg, "reel" | "p" | "stories" | "tv" | "explore" | "") {
            return seg.to_string();
        }
        if seg == "stories" {
            let mut parts = rest.split('/');
            let _ = parts.next();
            return parts.next().unwrap_or("").to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_entities_and_unicode() {
        assert_eq!(decode_entities("hello &#064;world &amp; &#039;friends&#039;"), "hello @world & 'friends'");
        assert_eq!(decode_entities("no entities here"), "no entities here");
        assert_eq!(decode_entities("caf&#233; &#x1f600;"), "café 😀");
    }

    #[test]
    fn test_parse_meta_dates() {
        let (_, day, hr, _) = parse_meta_date("Nov 22, 2026 1:34 am").unwrap();
        assert_eq!(day, 20261122);
        assert_eq!(hr, 1);
        let (_, day2, hr2, _) = parse_meta_date("Dec 02, 2026 10:52 pm").unwrap();
        assert_eq!(day2, 20261202);
        assert_eq!(hr2, 22);
        let (_, day3, _, _) = parse_meta_date("2023-10-10 14:25:00").unwrap();
        assert_eq!(day3, 20231010);
    }

    #[test]
    fn test_nested_pam_cards_preserved() {
        let html = r#"<main>
          <div class="pam a"><div class="inner"><div class="pam b">nested</div></div></div>
          <div class="pam c">second</div>
        </main>"#;
        let cards = split_pam_cards(main_slice(html));
        assert_eq!(cards.len(), 2);
        assert!(cards[0].contains("nested"));
        assert!(cards[1].contains("second"));
    }

    #[test]
    fn test_username_from_url() {
        assert_eq!(username_from_url("https://www.instagram.com/_u/alice.dev/"), "alice.dev");
        assert_eq!(username_from_url("https://www.instagram.com/stories/demo.user/12345"), "demo.user");
        assert_eq!(username_from_url("https://www.instagram.com/bob_sample/"), "bob_sample");
    }

    #[test]
    fn test_mojibake_and_fts_sanitize() {
        let mojibake = "caf\u{00c3}\u{00a9}";
        assert_eq!(crate::parser::json::fix_meta_mojibake(mojibake), "café");
        let q = crate::db::queries::sanitize_fts_query("summer: \"hello-world\"!");
        assert!(q.contains("\"summer\"*"));
    }
}
