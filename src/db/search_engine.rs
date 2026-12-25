use crate::models::*;
use chrono::{Datelike, Days, Utc};
use rusqlite::{Connection, params_from_iter};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

fn resolve_abs(archive_root: &str, rel_or_abs: &str) -> String {
    if rel_or_abs.is_empty() {
        return String::new();
    }
    let p = Path::new(rel_or_abs);
    if p.is_absolute() {
        rel_or_abs.to_string()
    } else {
        Path::new(archive_root).join(rel_or_abs).to_string_lossy().to_string()
    }
}

/// Fold Unicode text to lowercase ASCII-friendly form matching SQLite `unicode61 remove_diacritics 2`.
pub fn fold_text(input: &str) -> String {
    if input.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars().flat_map(|c| c.to_lowercase()) {
        let mapped = match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' | 'đ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
            'ğ' | 'ĝ' | 'ģ' => 'g',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
            'ĺ' | 'ľ' | 'ł' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
            'ŕ' | 'ř' => 'r',
            'ś' | 'ş' | 'š' | 'ș' => 's',
            'ť' | 'ț' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
            'ý' | 'ÿ' | 'ŷ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            'æ' => {
                out.push_str("ae");
                continue;
            }
            'œ' => {
                out.push_str("oe");
                continue;
            }
            'ß' => {
                out.push_str("ss");
                continue;
            }
            other => other,
        };
        out.push(mapped);
    }
    out
}

/// Squeeze runs of 3+ identical characters (`"heyyy"` -> `"hey"`, `"goooood"` -> `"good"` -> keep max 1 when >=3).
pub fn squeeze_repeats(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev: Option<char> = None;
    let mut run = 0usize;
    for ch in s.chars() {
        if prev == Some(ch) {
            run += 1;
            if run <= 2 {
                out.push(ch);
            }
        } else {
            prev = Some(ch);
            run = 1;
            out.push(ch);
        }
    }
    out
}

/// Bounded optimal-string-alignment Damerau-Levenshtein distance (char-safe, early exit).
pub fn damerau_levenshtein_bounded(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    if a == b {
        return Some(0);
    }
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    let na = ca.len();
    let nb = cb.len();
    if na.abs_diff(nb) > max_dist {
        return None;
    }
    if na == 0 {
        return (nb <= max_dist).then_some(nb);
    }
    if nb == 0 {
        return (na <= max_dist).then_some(na);
    }

    let mut prev2 = vec![0usize; nb + 1];
    let mut prev = (0..=nb).collect::<Vec<_>>();
    let mut curr = vec![0usize; nb + 1];

    for i in 1..=na {
        curr[0] = i;
        let mut row_min = curr[0];
        for j in 1..=nb {
            let cost = usize::from(ca[i - 1] != cb[j - 1]);
            let mut val = (prev[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev[j - 1] + cost);
            if i > 1 && j > 1 && ca[i - 1] == cb[j - 2] && ca[i - 2] == cb[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_dist {
            return None;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut curr);
    }
    (prev[nb] <= max_dist).then_some(prev[nb])
}

/// Jaro-Winkler similarity `[0.0, 1.0]` tuned for names, usernames, and prefix typos.
pub fn jaro_winkler(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    let la = ca.len();
    let lb = cb.len();
    if la == 0 || lb == 0 {
        return 0.0;
    }
    let match_dist = (la.max(lb) / 2).saturating_sub(1);
    let mut ma = vec![false; la];
    let mut mb = vec![false; lb];
    let mut matches = 0usize;

    for i in 0..la {
        let lo = i.saturating_sub(match_dist);
        let hi = (i + match_dist + 1).min(lb);
        for j in lo..hi {
            if !mb[j] && ca[i] == cb[j] {
                ma[i] = true;
                mb[j] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }
    let mut t = 0usize;
    let mut k = 0usize;
    for i in 0..la {
        if ma[i] {
            while !mb[k] {
                k += 1;
            }
            if ca[i] != cb[k] {
                t += 1;
            }
            k += 1;
        }
    }
    let m = matches as f64;
    let jaro = (m / la as f64 + m / lb as f64 + (m - (t as f64) / 2.0) / m) / 3.0;
    let mut prefix = 0usize;
    for i in 0..la.min(lb).min(4) {
        if ca[i] == cb[i] {
            prefix += 1;
        } else {
            break;
        }
    }
    jaro + (prefix as f64) * 0.1 * (1.0 - jaro)
}

/// Character trigram Dice similarity `[0.0, 1.0]`.
pub fn trigram_dice(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    if ca.len() < 3 || cb.len() < 3 {
        return if a.contains(b) || b.contains(a) { 0.7 } else { 0.0 };
    }
    let ga: HashSet<[char; 3]> = ca.windows(3).map(|w| [w[0], w[1], w[2]]).collect();
    let gb: HashSet<[char; 3]> = cb.windows(3).map(|w| [w[0], w[1], w[2]]).collect();
    if ga.is_empty() || gb.is_empty() {
        return 0.0;
    }
    let inter = ga.intersection(&gb).count() as f64;
    (2.0 * inter) / (ga.len() + gb.len()) as f64
}

/// Score a single folded query term against a folded candidate word/token.
pub fn fuzzy_term_score(q_raw: &str, cand_raw: &str, mode: SearchFuzzyMode) -> Option<(f32, SearchMatchKind)> {
    let q = fold_text(q_raw);
    let cand = fold_text(cand_raw);
    if q.is_empty() || cand.is_empty() {
        return None;
    }
    if q == cand {
        return Some((1.0, SearchMatchKind::Exact));
    }
    if cand.starts_with(&q) && q.chars().count() >= 2 {
        let ratio = (q.chars().count() as f32 / cand.chars().count().max(1) as f32).clamp(0.45, 0.96);
        return Some((0.82 + 0.14 * ratio, SearchMatchKind::Prefix));
    }
    if cand.contains(&q) && q.chars().count() >= 3 {
        return Some((0.76, SearchMatchKind::Prefix));
    }
    if mode == SearchFuzzyMode::Strict {
        return None;
    }

    let q_sq = squeeze_repeats(&q);
    let c_sq = squeeze_repeats(&cand);
    if q_sq == c_sq && q_sq.chars().count() >= 2 {
        return Some((0.91, SearchMatchKind::Fuzzy));
    }

    let q_len = q.chars().count();
    let max_dist = match (mode, q_len) {
        (SearchFuzzyMode::Hybrid, 0..=2) => return None,
        (SearchFuzzyMode::Hybrid, 3..=5) => 1,
        (SearchFuzzyMode::Hybrid, 6..=9) => 2,
        (SearchFuzzyMode::Hybrid, _) => 3,
        (SearchFuzzyMode::Fuzzy, 0..=2) => return None,
        (SearchFuzzyMode::Fuzzy, 3..=4) => 1,
        (SearchFuzzyMode::Fuzzy, 5..=8) => 2,
        (SearchFuzzyMode::Fuzzy, _) => 3,
        (SearchFuzzyMode::Strict, _) => return None,
    };

    if let Some(d) = damerau_levenshtein_bounded(&q, &cand, max_dist) {
        let norm = 1.0 - (d as f32 / (q_len.max(cand.chars().count()).max(1) as f32));
        let score = (0.52 + 0.40 * norm).clamp(0.48, 0.90);
        return Some((score, SearchMatchKind::Fuzzy));
    }

    let jw = jaro_winkler(&q, &cand);
    let dice = trigram_dice(&q, &cand);
    let min_jw = if mode == SearchFuzzyMode::Fuzzy { 0.78 } else { 0.85 };
    let min_dice = if mode == SearchFuzzyMode::Fuzzy { 0.46 } else { 0.56 };
    if jw >= min_jw || dice >= min_dice {
        let combined = (0.65 * jw + 0.35 * dice) as f32;
        return Some(((0.45 + 0.42 * combined).clamp(0.45, 0.86), SearchMatchKind::Fuzzy));
    }
    None
}

/// Fuzzy score a query string against a multi-word entity title (e.g. thread title, username, story title).
pub fn fuzzy_text_score(query: &str, text: &str, mode: SearchFuzzyMode) -> Option<(f32, SearchMatchKind)> {
    let q = fold_text(query.trim());
    let t = fold_text(text.trim());
    if q.is_empty() || t.is_empty() {
        return None;
    }
    if t == q {
        return Some((1.0, SearchMatchKind::Exact));
    }
    if t.contains(&q) {
        let boost = if t.starts_with(&q) { 0.96 } else { 0.89 };
        return Some((boost, SearchMatchKind::Phrase));
    }
    let q_terms: Vec<&str> = q.split_whitespace().filter(|w| !w.is_empty()).collect();
    if q_terms.is_empty() {
        return None;
    }
    let c_words: Vec<&str> = t
        .split(|c: char| !c.is_alphanumeric() && c != '@')
        .filter(|w| !w.is_empty())
        .collect();
    if c_words.is_empty() {
        return None;
    }
    let mut sum = 0.0f32;
    let mut worst_kind = SearchMatchKind::Exact;
    for qt in &q_terms {
        let ql = qt.chars().count();
        let mut best: Option<(f32, SearchMatchKind)> = None;
        for cw in &c_words {
            let cl = cw.chars().count();
            if mode != SearchFuzzyMode::Fuzzy && ql.abs_diff(cl) > 3 && !cw.contains(qt) {
                continue;
            }
            if let Some(sc) = fuzzy_term_score(qt, cw, mode) {
                let better = best.is_none_or(|b| sc.0 > b.0);
                if better {
                    best = Some(sc);
                    if sc.1 == SearchMatchKind::Exact {
                        break;
                    }
                }
            }
        }
        let (s, k) = best?;
        sum += s;
        if k.rank() < worst_kind.rank() {
            worst_kind = k;
        }
    }
    Some((sum / q_terms.len() as f32, worst_kind))
}

#[derive(Debug, Clone, Default)]
pub struct ParsedQuery {
    pub terms: Vec<String>,
    pub fuzzy_terms: Vec<String>,
    pub phrases: Vec<String>,
    pub excludes: Vec<String>,
    pub scope_override: Option<String>,
    pub sender: Option<String>,
    pub thread_query: Option<String>,
    pub direction: Option<DirectionFilter>,
    pub msg_kind: Option<String>,
    pub has_media: bool,
    pub has_audio: bool,
    pub has_link: bool,
    pub has_reaction: bool,
    pub bookmarked_only: bool,
    pub archived_only: bool,
    pub groups_only: bool,
    pub day_from: Option<i32>,
    pub day_to: Option<i32>,
    pub exact_day: Option<i32>,
    pub time_of_day: Option<TimeOfDayFilter>,
    pub chips: Vec<String>,
}

impl ParsedQuery {
    pub fn has_text_query(&self) -> bool {
        !self.terms.is_empty() || !self.fuzzy_terms.is_empty() || !self.phrases.is_empty()
    }

    pub fn has_any_constraint(&self) -> bool {
        self.has_text_query()
            || !self.excludes.is_empty()
            || self.sender.is_some()
            || self.thread_query.is_some()
            || self.direction.is_some()
            || self.msg_kind.is_some()
            || self.has_media
            || self.has_audio
            || self.has_link
            || self.has_reaction
            || self.bookmarked_only
            || self.archived_only
            || self.groups_only
            || self.day_from.is_some()
            || self.day_to.is_some()
            || self.exact_day.is_some()
            || self.time_of_day.is_some()
    }

    pub fn positive_display_terms(&self) -> Vec<String> {
        let mut out = Vec::new();
        for p in &self.phrases {
            out.push(p.clone());
        }
        for t in &self.terms {
            out.push(t.clone());
        }
        for t in &self.fuzzy_terms {
            out.push(t.clone());
        }
        out
    }
}

pub fn parse_flexible_date_bound(s: &str, is_end: bool) -> Option<i32> {
    let low = s.trim().to_ascii_lowercase();
    let today = Utc::now().date_naive();
    let date_to_int = |d: chrono::NaiveDate| d.year() * 10000 + d.month() as i32 * 100 + d.day() as i32;
    match low.as_str() {
        "today" => return Some(date_to_int(today)),
        "yesterday" => return Some(date_to_int(today.checked_sub_days(Days::new(1))?)),
        "last7d" | "7d" => return Some(date_to_int(today.checked_sub_days(Days::new(7))?)),
        "last30d" | "30d" => return Some(date_to_int(today.checked_sub_days(Days::new(30))?)),
        "last90d" | "90d" => return Some(date_to_int(today.checked_sub_days(Days::new(90))?)),
        "thisyear" => {
            let y = today.year();
            return Some(if is_end { y * 10000 + 1231 } else { y * 10000 + 101 });
        }
        _ => {}
    }

    let digits: String = low.chars().filter(|c| c.is_ascii_digit()).collect();
    match digits.len() {
        4 => {
            let y = digits.parse::<i32>().ok()?;
            if !(2000..=2100).contains(&y) {
                return None;
            }
            Some(if is_end { y * 10000 + 1231 } else { y * 10000 + 101 })
        }
        6 => {
            let y = digits[0..4].parse::<i32>().ok()?;
            let m = digits[4..6].parse::<u32>().ok()?;
            if !(2000..=2100).contains(&y) || !(1..=12).contains(&m) {
                return None;
            }
            let day = if is_end { last_day_of_month(y, m) } else { 1 };
            Some(y * 10000 + m as i32 * 100 + day as i32)
        }
        8 => {
            let d = digits.parse::<i32>().ok()?;
            let y = d / 10000;
            let m = (d / 100) % 100;
            let day = d % 100;
            if (2000..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&day) {
                Some(d)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn last_day_of_month(y: i32, m: u32) -> u32 {
    let next_m = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    chrono::NaiveDate::from_ymd_opt(next_m.0, next_m.1, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(28)
}

fn tokenize_raw(raw: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut phrase = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                phrase.push(c);
            }
            let trimmed = phrase.trim().to_string();
            if !trimmed.is_empty() {
                out.push((trimmed, true));
            }
        } else {
            let mut tok = String::new();
            let mut in_quotes = false;
            while let Some(&c) = chars.peek() {
                if c == '"' {
                    in_quotes = !in_quotes;
                    tok.push(c);
                    chars.next();
                    continue;
                }
                if c.is_whitespace() && !in_quotes {
                    break;
                }
                tok.push(c);
                chars.next();
            }
            if !tok.is_empty() {
                out.push((tok, false));
            }
        }
    }
    out
}

pub fn parse_query(raw: &str) -> ParsedQuery {
    let mut pq = ParsedQuery::default();

    for (tok, is_phrase) in tokenize_raw(raw) {
        if is_phrase {
            pq.phrases.push(tok.clone());
            pq.chips.push(format!("\"{tok}\""));
            continue;
        }
        if let Some(neg) = tok.strip_prefix('-')
            && !neg.is_empty()
            && !neg.contains(':')
        {
            pq.excludes.push(fold_text(neg));
            pq.chips.push(format!("−{neg}"));
            continue;
        }
        if let Some(fz) = tok.strip_prefix('~')
            && !fz.is_empty()
        {
            pq.fuzzy_terms.push(fz.to_string());
            pq.chips.push(format!("~{fz}"));
            continue;
        }
        if let Some((k, v)) = tok.split_once(':') {
            let key = k.to_ascii_lowercase();
            let val = v.trim_matches('"').trim();
            if !val.is_empty() {
                match key.as_str() {
                    "from" | "sender" | "by" => {
                        let vl = val.to_ascii_lowercase();
                        if vl == "me" || vl == "self" {
                            pq.direction = Some(DirectionFilter::Sent);
                            pq.chips.push("from:me".into());
                        } else {
                            pq.sender = Some(val.to_string());
                            pq.chips.push(format!("from:{val}"));
                        }
                        continue;
                    }
                    "to" => {
                        let vl = val.to_ascii_lowercase();
                        if vl == "me" {
                            pq.direction = Some(DirectionFilter::Received);
                            pq.chips.push("to:me".into());
                        } else {
                            pq.thread_query = Some(val.to_string());
                            pq.chips.push(format!("to:{val}"));
                        }
                        continue;
                    }
                    "in" | "chat" | "thread" => {
                        pq.thread_query = Some(val.to_string());
                        pq.chips.push(format!("in:{val}"));
                        continue;
                    }
                    "has" => {
                        match val.to_ascii_lowercase().as_str() {
                            "media" | "attachment" => pq.has_media = true,
                            "photo" | "image" | "img" => {
                                pq.has_media = true;
                                pq.msg_kind = Some("photo".into());
                            }
                            "video" | "vid" => {
                                pq.has_media = true;
                                pq.msg_kind = Some("video".into());
                            }
                            "audio" | "voice" | "voicenote" => pq.has_audio = true,
                            "link" | "url" | "share" => pq.has_link = true,
                            "reaction" | "reactions" | "react" => pq.has_reaction = true,
                            "call" | "calls" => pq.msg_kind = Some("call".into()),
                            _ => {}
                        }
                        pq.chips.push(format!("has:{val}"));
                        continue;
                    }
                    "is" => {
                        match val.to_ascii_lowercase().as_str() {
                            "me" | "sent" => pq.direction = Some(DirectionFilter::Sent),
                            "recv" | "received" | "other" => pq.direction = Some(DirectionFilter::Received),
                            "saved" | "starred" | "bookmark" | "bookmarked" => pq.bookmarked_only = true,
                            "archived" => pq.archived_only = true,
                            "group" => pq.groups_only = true,
                            _ => {}
                        }
                        pq.chips.push(format!("is:{val}"));
                        continue;
                    }
                    "type" | "scope" => {
                        let mapped = match val.to_ascii_lowercase().as_str() {
                            "msg" | "msgs" | "message" | "messages" | "dm" | "dms" => Some("messages"),
                            "post" | "posts" => Some("posts"),
                            "story" | "stories" => Some("stories"),
                            "act" | "activity" | "comment" | "comments" => Some("activity"),
                            "user" | "users" | "conn" | "connection" | "connections" | "people" => Some("connections"),
                            "media" | "file" | "files" | "vault" => Some("media"),
                            _ => None,
                        };
                        if let Some(m) = mapped {
                            pq.scope_override = Some(m.to_string());
                            pq.chips.push(format!("type:{m}"));
                            continue;
                        }
                    }
                    "after" | "since" | "from_date" => {
                        if let Some(d) = parse_flexible_date_bound(val, false) {
                            pq.day_from = Some(d);
                            pq.chips.push(format!("after:{}", day_int_to_string(d)));
                            continue;
                        }
                    }
                    "before" | "until" | "to_date" => {
                        if let Some(d) = parse_flexible_date_bound(val, true) {
                            pq.day_to = Some(d);
                            pq.chips.push(format!("before:{}", day_int_to_string(d)));
                            continue;
                        }
                    }
                    "on" | "date" | "day" => {
                        if let Some(d) = parse_flexible_date_bound(val, false) {
                            pq.exact_day = Some(d);
                            pq.chips.push(format!("on:{}", day_int_to_string(d)));
                            continue;
                        }
                    }
                    "year" => {
                        if let (Some(a), Some(b)) = (
                            parse_flexible_date_bound(val, false),
                            parse_flexible_date_bound(val, true),
                        ) {
                            pq.day_from = Some(a);
                            pq.day_to = Some(b);
                            pq.chips.push(format!("year:{val}"));
                            continue;
                        }
                    }
                    "month" => {
                        if let (Some(a), Some(b)) = (
                            parse_flexible_date_bound(val, false),
                            parse_flexible_date_bound(val, true),
                        ) {
                            pq.day_from = Some(a);
                            pq.day_to = Some(b);
                            pq.chips.push(format!("month:{val}"));
                            continue;
                        }
                    }
                    "tod" | "time" => {
                        let tod = match val.to_ascii_lowercase().as_str() {
                            "night" => Some(TimeOfDayFilter::Night),
                            "morning" => Some(TimeOfDayFilter::Morning),
                            "afternoon" => Some(TimeOfDayFilter::Afternoon),
                            "evening" => Some(TimeOfDayFilter::Evening),
                            _ => None,
                        };
                        if let Some(t) = tod {
                            pq.time_of_day = Some(t);
                            pq.chips.push(format!("time:{val}"));
                            continue;
                        }
                    }
                    _ => {}
                }
            }
        }
        pq.terms.push(tok);
    }
    pq
}

pub fn build_fts_match(tokens: &[String], phrases: &[String], use_or: bool) -> String {
    let mut parts = Vec::new();
    for ph in phrases {
        let safe = ph.replace('"', " ").trim().to_string();
        if !safe.is_empty() {
            parts.push(format!("\"{safe}\""));
        }
    }
    for tok in tokens {
        let cleaned: String = tok
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '\'' || *c == '@')
            .collect();
        if !cleaned.is_empty() {
            parts.push(format!("\"{}\"*", cleaned.replace('"', "")));
        }
    }
    if use_or {
        parts.join(" OR ")
    } else {
        parts.join(" AND ")
    }
}

fn ensure_temp_vocab(conn: &Connection) -> bool {
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS temp.messages_vocab USING fts5vocab(main, messages_fts, row);",
    )
    .is_ok()
}

/// Find top-K typo-corrected terms from SQLite's zero-bloat FTS5 vocabulary (`temp.messages_vocab`).
fn expand_term_via_vocab(
    conn: &Connection,
    term: &str,
    mode: SearchFuzzyMode,
    max_expansions: usize,
) -> Vec<(String, f32)> {
    let q = fold_text(term);
    let q_clean: String = q
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    let q_len = q_clean.chars().count();
    if mode == SearchFuzzyMode::Strict || q_len < 3 {
        return Vec::new();
    }
    if !ensure_temp_vocab(conn) {
        return Vec::new();
    }

    let chars: Vec<char> = q_clean.chars().collect();
    let min_l = q_len.saturating_sub(2).max(2) as i64;
    let max_l = (q_len + 2) as i64;

    let score_cands = |items: &[(String, i64)], scored: &mut HashMap<String, (f32, i64)>| {
        for (cand, doc) in items {
            if cand == &q_clean {
                continue;
            }
            if let Some((sc, _)) = fuzzy_term_score(&q_clean, cand, mode) {
                let entry = scored.entry(cand.clone()).or_insert((0.0, 0));
                if sc > entry.0 || (sc == entry.0 && *doc > entry.1) {
                    *entry = (sc, *doc);
                }
            }
        }
    };

    let run_prefix = |prefix_len: usize, row_limit: i64, scored: &mut HashMap<String, (f32, i64)>| {
        if q_len < prefix_len {
            return;
        }
        let pref: String = chars.iter().take(prefix_len).collect();
        let pref_end = format!("{pref}\u{FFFF}");
        let sql = "SELECT term, doc FROM temp.messages_vocab
                   WHERE term >= ?1 AND term < ?2
                     AND length(term) BETWEEN ?3 AND ?4
                   LIMIT ?5";
        let mut batch: Vec<(String, i64)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(sql)
            && let Ok(rows) = stmt.query_map(
                rusqlite::params![pref, pref_end, min_l, max_l, row_limit],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
        {
            batch.extend(rows.flatten());
        }
        score_cands(&batch, scored);
    };

    let mut scored: HashMap<String, (f32, i64)> = HashMap::new();
    // Pass 1: 4-char prefix (e.g. "bonj" -> finds "bonjour" immediately before "bonbon"/"bond"!)
    if q_len >= 5 {
        run_prefix(4, 300, &mut scored);
    }
    // Pass 2: 3-char prefix (e.g. "bon" -> catches 4th-char typos like "bonsoar" / "bonkour")
    if scored.len() < 3 && q_len >= 3 {
        run_prefix(3, 500, &mut scored);
    }
    // Pass 3: 2-char prefix only if still sparse (e.g. 3rd-char typos like "bunjour")
    if scored.len() < 2 {
        run_prefix(2, 500, &mut scored);
    }
    // Pass 4: 2nd-char window if still empty (e.g. mistyped 1st letter like "onjour" / "vonzour")
    if scored.is_empty() && q_len >= 4 {
        let p_mid = chars[1].to_string();
        let p_mid_end = format!("{p_mid}\u{FFFF}");
        let mut cands3: Vec<(String, i64)> = Vec::new();
        let sql2 = "SELECT term, doc FROM temp.messages_vocab
                    WHERE term >= ?1 AND term < ?2 AND length(term) BETWEEN ?3 AND ?4
                    LIMIT 200";
        if let Ok(mut stmt) = conn.prepare(sql2)
            && let Ok(rows) = stmt.query_map(
                rusqlite::params![p_mid, p_mid_end, min_l, max_l],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
        {
            cands3.extend(rows.flatten());
        }
        score_cands(&cands3, &mut scored);
    }

    let mut list: Vec<(String, f32, i64)> = scored
        .into_iter()
        .map(|(t, (s, d))| (t, s, d))
        .collect();
    list.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.2.cmp(&a.2))
    });
    list.truncate(max_expansions);
    list.into_iter().map(|(t, s, _)| (t, s)).collect()
}

fn bm25_to_unit(bm25_val: f64) -> f32 {
    // SQLite FTS5 bm25() returns negative scores (more negative = better match).
    let mag = (-bm25_val).max(0.0);
    (mag / (mag + 2.5)) as f32
}

fn recency_bonus(ts_sec: i64) -> f32 {
    if ts_sec <= 0 {
        return 0.0;
    }
    let now = Utc::now().timestamp();
    let age_days = ((now - ts_sec).max(0) as f32) / 86_400.0;
    (1.0 / (1.0 + age_days / 900.0)) * 0.08
}

#[derive(Clone)]
struct MergedFilter {
    scope: String,
    exact_day: Option<i32>,
    day_from: Option<i32>,
    day_to: Option<i32>,
    sender: String,
    thread_query: String,
    direction: DirectionFilter,
    msg_kind: String,
    has_media: bool,
    has_audio: bool,
    has_link: bool,
    has_reaction: bool,
    bookmarked_only: bool,
    archived_only: bool,
    groups_only: bool,
    min_len: usize,
    time_of_day: TimeOfDayFilter,
    fuzzy_mode: SearchFuzzyMode,
    sort: SearchSort,
    limit: i64,
}

fn merge_filter(base: &SearchFilter, pq: &ParsedQuery) -> MergedFilter {
    let exact = pq.exact_day.or(base.exact_day);
    let (df, dt) = if exact.is_some() {
        (None, None)
    } else {
        (pq.day_from.or(base.day_from), pq.day_to.or(base.day_to))
    };
    MergedFilter {
        scope: pq.scope_override.clone().unwrap_or_else(|| base.scope.clone()),
        exact_day: exact,
        day_from: df,
        day_to: dt,
        sender: pq.sender.clone().unwrap_or_else(|| base.sender.clone()),
        thread_query: pq.thread_query.clone().unwrap_or_else(|| base.thread_query.clone()),
        direction: pq.direction.unwrap_or(base.direction),
        msg_kind: pq.msg_kind.clone().unwrap_or_else(|| base.msg_kind.clone()),
        has_media: base.has_media || pq.has_media,
        has_audio: base.has_audio || pq.has_audio,
        has_link: base.has_link || pq.has_link,
        has_reaction: base.has_reaction || pq.has_reaction,
        bookmarked_only: base.bookmarked_only || pq.bookmarked_only,
        archived_only: pq.archived_only,
        groups_only: pq.groups_only,
        min_len: base.min_len,
        time_of_day: pq.time_of_day.unwrap_or(base.time_of_day),
        fuzzy_mode: base.fuzzy_mode,
        sort: base.sort,
        limit: base.limit.max(1),
    }
}

fn push_day_conds(
    conds: &mut Vec<String>,
    vals: &mut Vec<rusqlite::types::Value>,
    col: &str,
    mf: &MergedFilter,
) {
    if let Some(d) = mf.exact_day {
        conds.push(format!("{col} = ?"));
        vals.push(d.into());
    } else {
        if let Some(df) = mf.day_from {
            conds.push(format!("{col} >= ?"));
            vals.push(df.into());
        }
        if let Some(dt) = mf.day_to {
            conds.push(format!("{col} > 0 AND {col} <= ?"));
            vals.push(dt.into());
        }
    }
}

fn push_message_facets(
    conds: &mut Vec<String>,
    vals: &mut Vec<rusqlite::types::Value>,
    mf: &MergedFilter,
    excludes: &[String],
) {
    push_day_conds(conds, vals, "m.day_int", mf);
    if let Some((h0, h1)) = mf.time_of_day.hour_bounds() {
        conds.push("m.hour_of_day BETWEEN ? AND ?".into());
        vals.push(h0.into());
        vals.push(h1.into());
    }
    match mf.direction {
        DirectionFilter::All => {}
        DirectionFilter::Sent => conds.push("m.is_me = 1".into()),
        DirectionFilter::Received => conds.push("m.is_me = 0".into()),
    }
    if !mf.sender.trim().is_empty() {
        conds.push("LOWER(m.sender) LIKE ?".into());
        vals.push(format!("%{}%", fold_text(mf.sender.trim())).into());
    }
    if !mf.thread_query.trim().is_empty() {
        conds.push("LOWER(t.title) LIKE ?".into());
        vals.push(format!("%{}%", fold_text(mf.thread_query.trim())).into());
    }
    if mf.groups_only {
        conds.push("t.is_group = 1".into());
    }
    if mf.has_audio {
        conds.push("m.msg_kind = 'audio'".into());
    } else if mf.has_media {
        conds.push("(m.media_path != '' OR m.msg_kind IN ('photo','video','audio'))".into());
    }
    if !mf.msg_kind.is_empty() {
        if mf.msg_kind == "media" {
            conds.push("(m.media_path != '' OR m.msg_kind IN ('photo','video','audio'))".into());
        } else {
            conds.push("m.msg_kind = ?".into());
            vals.push(mf.msg_kind.clone().into());
        }
    }
    if mf.has_link {
        conds.push("(m.share_url != '' OR m.share_title != '' OR m.text LIKE '%http%')".into());
    }
    if mf.has_reaction {
        conds.push("m.reactions != ''".into());
    }
    if mf.min_len > 0 {
        conds.push("length(m.text) >= ?".into());
        vals.push((mf.min_len as i64).into());
    }
    if mf.bookmarked_only {
        conds.push("EXISTS (SELECT 1 FROM bookmarks b WHERE b.entity_type='message' AND b.entity_id = m.id)".into());
    }
    for ex in excludes {
        if !ex.is_empty() {
            conds.push("(LOWER(m.text) NOT LIKE ? AND LOWER(m.share_title) NOT LIKE ?)".into());
            let pat = format!("%{ex}%");
            vals.push(pat.clone().into());
            vals.push(pat.into());
        }
    }
}

fn contains_excluded(haystack: &str, excludes: &[String]) -> bool {
    if excludes.is_empty() {
        return false;
    }
    let low = fold_text(haystack);
    excludes.iter().any(|e| !e.is_empty() && low.contains(e))
}

fn build_timeline_buckets(results: &[SearchResult]) -> Vec<SearchTimelineBucket> {
    let mut days: Vec<i32> = results.iter().map(|r| r.day_int).filter(|&d| d > 20000000).collect();
    if days.is_empty() {
        return Vec::new();
    }
    days.sort_unstable();
    let min_ym = (days[0] / 10000, (days[0] / 100) % 100);
    let max_ym = (days[days.len() - 1] / 10000, (days[days.len() - 1] / 100) % 100);
    let month_span = (max_ym.0 - min_ym.0) * 12 + (max_ym.1 - min_ym.1);
    let by_year = month_span > 24;

    let mut counts: std::collections::BTreeMap<i32, i64> = std::collections::BTreeMap::new();
    for d in days {
        let key = if by_year { d / 10000 } else { d / 100 };
        *counts.entry(key).or_insert(0) += 1;
    }

    counts
        .into_iter()
        .map(|(k, count)| {
            if by_year {
                SearchTimelineBucket {
                    label: format!("{k}"),
                    day_from: k * 10000 + 101,
                    day_to: k * 10000 + 1231,
                    count,
                }
            } else {
                let y = k / 100;
                let m = (k % 100).clamp(1, 12) as u32;
                let last = last_day_of_month(y, m);
                const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                SearchTimelineBucket {
                    label: format!("{} '{:02}", MON[(m - 1) as usize], y % 100),
                    day_from: y * 10000 + m as i32 * 100 + 1,
                    day_to: y * 10000 + m as i32 * 100 + last as i32,
                    count,
                }
            }
        })
        .collect()
}

fn query_messages_sql(
    conn: &Connection,
    archive_root: &str,
    fts_expr: Option<&str>,
    mf: &MergedFilter,
    excludes: &[String],
    limit: i64,
    match_kind: SearchMatchKind,
    score_mult: f32,
    matched_terms: &[String],
) -> Vec<SearchResult> {
    let mut conds: Vec<String> = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    let from_sql = if let Some(fts) = fts_expr {
        conds.push("messages_fts MATCH ?".into());
        vals.push(fts.to_string().into());
        "FROM messages_fts JOIN messages m ON m.id = messages_fts.rowid JOIN threads t ON t.id = m.thread_id"
    } else {
        "FROM messages m JOIN threads t ON t.id = m.thread_id"
    };
    push_message_facets(&mut conds, &mut vals, mf, excludes);
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let rank_col = if fts_expr.is_some() {
        "bm25(messages_fts, 4.0, 2.5, 1.5, 1.5)"
    } else {
        "0.0"
    };
    let order_sql = match (fts_expr.is_some(), mf.sort) {
        (_, SearchSort::Oldest) => "ORDER BY m.ts_sec ASC, m.id ASC",
        (_, SearchSort::Timeline) | (_, SearchSort::Newest) => "ORDER BY m.ts_sec DESC, m.id DESC",
        (_, SearchSort::Sender) => "ORDER BY LOWER(m.sender) ASC, m.ts_sec DESC",
        (true, SearchSort::Relevance) => "ORDER BY bm25(messages_fts, 4.0, 2.5, 1.5, 1.5) ASC, m.ts_sec DESC",
        (false, SearchSort::Relevance) => "ORDER BY m.ts_sec DESC, m.id DESC",
    };
    let sql = format!(
        "SELECT m.id, m.thread_id, t.title, m.sender, m.text, m.share_title, m.media_path,
                m.share_url, m.ts_sec, m.day_int, m.is_me, m.msg_kind, m.hour_of_day, {rank_col}
         {from_sql}
         {where_sql}
         {order_sql}
         LIMIT ?"
    );
    vals.push(limit.into());

    let terms_owned = matched_terms.to_vec();
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    stmt.query_map(params_from_iter(vals), |r| {
        let txt: String = r.get(4)?;
        let st: String = r.get(5)?;
        let rel: String = r.get(6)?;
        let ts_sec: i64 = r.get(8)?;
        let rank: f64 = r.get(13)?;
        let base_sc = if fts_expr.is_some() {
            (0.28 + 0.64 * bm25_to_unit(rank)) * score_mult + recency_bonus(ts_sec)
        } else {
            0.40 + recency_bonus(ts_sec)
        };
        Ok(SearchResult {
            entity_type: "message".into(),
            entity_id: r.get(0)?,
            thread_id: r.get(1)?,
            title: r.get(2)?,
            subtitle: r.get(3)?,
            snippet: if !txt.is_empty() { txt } else { st },
            media_path: resolve_abs(archive_root, &rel),
            url: r.get(7)?,
            ts_sec,
            day_int: r.get(9)?,
            score: base_sc.clamp(0.05, 1.0),
            match_kind,
            matched_terms: terms_owned.clone(),
            is_me: r.get::<_, i64>(10)? != 0,
            msg_kind: r.get(11)?,
            hour_of_day: r.get(12)?,
        })
    })
    .map(|it| it.flatten().collect())
    .unwrap_or_default()
}

/// Full hybrid FTS5 + fuzzy + inline operator + faceted chronological search across all archive tables.
pub fn hybrid_search(
    conn: &Connection,
    archive_root: &str,
    raw_query: &str,
    filter: &SearchFilter,
) -> SearchResponse {
    let t0 = Instant::now();
    let pq = parse_query(raw_query);
    let mf = merge_filter(filter, &pq);
    let has_constraints = pq.has_any_constraint()
        || mf.exact_day.is_some()
        || mf.day_from.is_some()
        || mf.day_to.is_some()
        || !mf.sender.is_empty()
        || !mf.thread_query.is_empty()
        || mf.direction != DirectionFilter::All
        || !mf.msg_kind.is_empty()
        || mf.has_media
        || mf.has_audio
        || mf.has_link
        || mf.has_reaction
        || mf.bookmarked_only
        || mf.time_of_day != TimeOfDayFilter::Any;

    if !has_constraints {
        return SearchResponse {
            elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
            ..Default::default()
        };
    }

    let mut dedup: HashMap<(String, i64), SearchResult> = HashMap::new();
    let mut strong_hits = 0usize;
    let mut insert_hit = |r: SearchResult| {
        let key = (r.entity_type.clone(), r.entity_id);
        match dedup.get(&key) {
            Some(existing)
                if existing.score > r.score
                    || (existing.score == r.score && existing.match_kind.rank() >= r.match_kind.rank()) => {}
            _ => {
                dedup.insert(key, r);
            }
        }
    };

    let mut fuzzy_expansions: Vec<(String, String)> = Vec::new();
    let mut used_fuzzy_fallback = false;
    let display_terms = pq.positive_display_terms();
    let scope = mf.scope.as_str();
    let per_table_limit = (mf.limit).clamp(40, 300);

    // 1. Messages (Strict FTS5 -> Fuzzy Expansion via fts5vocab -> Operator-only SQL)
    if scope == "all" || scope == "messages" {
        if pq.has_text_query() {
            let strict_terms: Vec<String> = pq.terms.iter().cloned().collect();
            let strict_fts = build_fts_match(&strict_terms, &pq.phrases, false);
            let mut strict_count = 0usize;
            if !strict_fts.is_empty() {
                let kind = if !pq.phrases.is_empty() {
                    SearchMatchKind::Phrase
                } else {
                    SearchMatchKind::Exact
                };
                let rows = query_messages_sql(
                    conn,
                    archive_root,
                    Some(&strict_fts),
                    &mf,
                    &pq.excludes,
                    per_table_limit,
                    kind,
                    1.0,
                    &display_terms,
                );
                strict_count = rows.len();
                strong_hits += strict_count;
                for r in rows {
                    insert_hit(r);
                }
            }

            // Trigger fuzzy vocabulary expansion when:
            // - mode is Fuzzy
            // - user explicitly wrote `~term`
            // - mode is Hybrid and strict FTS5 returned fewer than 6 results
            let should_fuzzy = !pq.fuzzy_terms.is_empty()
                || mf.fuzzy_mode == SearchFuzzyMode::Fuzzy
                || (mf.fuzzy_mode == SearchFuzzyMode::Hybrid && strict_count < 6);
            if should_fuzzy {
                let mut expand_targets: Vec<String> = pq.fuzzy_terms.clone();
                if strict_count < 6 || mf.fuzzy_mode == SearchFuzzyMode::Fuzzy {
                    expand_targets.extend(pq.terms.iter().cloned());
                }
                let mut exp_tokens: Vec<String> = Vec::new();
                let mut exp_best_score = 0.0f32;
                let mut seen_exp = HashSet::new();
                for tok in expand_targets {
                    for (cand, sc) in expand_term_via_vocab(conn, &tok, mf.fuzzy_mode, 4) {
                        if seen_exp.insert(cand.clone()) {
                            fuzzy_expansions.push((tok.clone(), cand.clone()));
                            exp_tokens.push(cand);
                            if sc > exp_best_score {
                                exp_best_score = sc;
                            }
                        }
                    }
                }
                if !exp_tokens.is_empty() {
                    used_fuzzy_fallback = true;
                    let fuzzy_fts = build_fts_match(&exp_tokens, &[], true);
                    let mut hl_terms = display_terms.clone();
                    hl_terms.extend(exp_tokens.iter().cloned());
                    let rows = query_messages_sql(
                        conn,
                        archive_root,
                        Some(&fuzzy_fts),
                        &mf,
                        &pq.excludes,
                        (per_table_limit / 2).max(40),
                        SearchMatchKind::Fuzzy,
                        exp_best_score.clamp(0.55, 0.88),
                        &hl_terms,
                    );
                    for r in rows {
                        insert_hit(r);
                    }
                }
            }
        } else {
            // Operator / chronological-only search on messages
            let rows = query_messages_sql(
                conn,
                archive_root,
                None,
                &mf,
                &pq.excludes,
                per_table_limit,
                SearchMatchKind::Operator,
                0.7,
                &[],
            );
            for r in rows {
                insert_hit(r);
            }
        }
    }

    // 2. Posts (FTS5 + direct fuzzy fallback over caption/title/hashtags)
    if (scope == "all" || scope == "posts") && !mf.has_audio {
        let mut post_hits = 0usize;
        if pq.has_text_query() {
            let mut fts_terms = pq.terms.clone();
            fts_terms.extend(pq.fuzzy_terms.clone());
            let fts = build_fts_match(&fts_terms, &pq.phrases, false);
            if !fts.is_empty() {
                let mut conds = vec!["posts_fts MATCH ?".to_string()];
                let mut vals: Vec<rusqlite::types::Value> = vec![fts.into()];
                push_day_conds(&mut conds, &mut vals, "p.day_int", &mf);
                if mf.archived_only {
                    conds.push("p.is_archived = 1".into());
                }
                if mf.bookmarked_only {
                    conds.push("EXISTS (SELECT 1 FROM bookmarks b WHERE b.entity_type='post' AND b.entity_id = p.id)".into());
                }
                vals.push(((per_table_limit / 2).max(30)).into());
                let sql = format!(
                    "SELECT p.id, p.post_kind, p.title, p.caption, p.owner_username, p.media_paths, p.url, p.ts_sec, p.day_int,
                            bm25(posts_fts, 3.0, 4.0, 2.0, 2.0, 1.5)
                     FROM posts_fts JOIN posts p ON p.id = posts_fts.rowid
                     WHERE {}
                     ORDER BY bm25(posts_fts, 3.0, 4.0, 2.0, 2.0, 1.5) ASC, p.ts_sec DESC
                     LIMIT ?",
                    conds.join(" AND ")
                );
                if let Ok(mut stmt) = conn.prepare(&sql)
                    && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                        let mp: String = r.get(5)?;
                        let first = mp.split('\n').next().unwrap_or("");
                        let title: String = r.get(2)?;
                        let kind: String = r.get(1)?;
                        let cap: String = r.get(3)?;
                        let ts: i64 = r.get(7)?;
                        let rank: f64 = r.get(9)?;
                        Ok(SearchResult {
                            entity_type: "post".into(),
                            entity_id: r.get(0)?,
                            thread_id: 0,
                            title: if !title.is_empty() { title } else { format!("Post ({kind})") },
                            subtitle: r.get(4)?,
                            snippet: cap,
                            media_path: resolve_abs(archive_root, first),
                            url: r.get(6)?,
                            ts_sec: ts,
                            day_int: r.get(8)?,
                            score: (0.30 + 0.65 * bm25_to_unit(rank) + recency_bonus(ts)).clamp(0.1, 1.0),
                            match_kind: if !pq.phrases.is_empty() { SearchMatchKind::Phrase } else { SearchMatchKind::Exact },
                            matched_terms: display_terms.clone(),
                            ..Default::default()
                        })
                    })
                {
                    for r in rows.flatten() {
                        if !contains_excluded(&format!("{} {}", r.title, r.snippet), &pq.excludes) {
                            post_hits += 1;
                            strong_hits += 1;
                            insert_hit(r);
                        }
                    }
                }
            }
        }
        // Small table fuzzy/chronological scan when FTS missed or no text query
        if (!pq.has_text_query() && scope == "posts")
            || (pq.has_text_query() && post_hits == 0 && mf.fuzzy_mode != SearchFuzzyMode::Strict)
        {
            let mut conds = Vec::new();
            let mut vals: Vec<rusqlite::types::Value> = Vec::new();
            push_day_conds(&mut conds, &mut vals, "day_int", &mf);
            if mf.archived_only {
                conds.push("is_archived = 1".into());
            }
            let where_sql = if conds.is_empty() { String::new() } else { format!("WHERE {}", conds.join(" AND ")) };
            let sql = format!(
                "SELECT id, post_kind, title, caption, owner_username, hashtags, media_paths, url, ts_sec, day_int
                 FROM posts {where_sql} ORDER BY ts_sec DESC LIMIT 400"
            );
            let q_joined = pq.terms.iter().chain(pq.fuzzy_terms.iter()).cloned().collect::<Vec<_>>().join(" ");
            if let Ok(mut stmt) = conn.prepare(&sql)
                && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                    let mp: String = r.get(6)?;
                    let first = mp.split('\n').next().unwrap_or("");
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        resolve_abs(archive_root, first),
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, i32>(9)?,
                    ))
                })
            {
                for (id, kind, title, cap, owner, tags, media_p, url, ts, day) in rows.flatten() {
                    let hay = format!("{title} {cap} {owner} {tags}");
                    if contains_excluded(&hay, &pq.excludes) {
                        continue;
                    }
                    let (sc, mk) = if q_joined.is_empty() {
                        (0.45 + recency_bonus(ts), SearchMatchKind::Operator)
                    } else if let Some(pair) = fuzzy_text_score(&q_joined, &hay, mf.fuzzy_mode) {
                        pair
                    } else {
                        continue;
                    };
                    if mk == SearchMatchKind::Fuzzy {
                        used_fuzzy_fallback = true;
                    }
                    insert_hit(SearchResult {
                        entity_type: "post".into(),
                        entity_id: id,
                        thread_id: 0,
                        title: if !title.is_empty() { title } else { format!("Post ({kind})") },
                        subtitle: owner,
                        snippet: cap,
                        media_path: media_p,
                        url,
                        ts_sec: ts,
                        day_int: day,
                        score: sc.clamp(0.1, 1.0),
                        match_kind: mk,
                        matched_terms: display_terms.clone(),
                        ..Default::default()
                    });
                }
            }
        }
    }

    // 3. Activity (FTS5 + fuzzy fallback)
    if (scope == "all" || scope == "activity") && !mf.has_audio {
        if pq.has_text_query() {
            let mut fts_terms = pq.terms.clone();
            fts_terms.extend(pq.fuzzy_terms.clone());
            let fts = build_fts_match(&fts_terms, &pq.phrases, false);
            if !fts.is_empty() {
                let mut conds = vec!["activity_fts MATCH ?".to_string()];
                let mut vals: Vec<rusqlite::types::Value> = vec![fts.into()];
                push_day_conds(&mut conds, &mut vals, "a.day_int", &mf);
                if let Some((h0, h1)) = mf.time_of_day.hour_bounds() {
                    conds.push("a.hour_of_day BETWEEN ? AND ?".into());
                    vals.push(h0.into());
                    vals.push(h1.into());
                }
                if !mf.sender.trim().is_empty() {
                    conds.push("LOWER(a.actor) LIKE ?".into());
                    vals.push(format!("%{}%", fold_text(mf.sender.trim())).into());
                }
                vals.push(((per_table_limit / 2).max(40)).into());
                let sql = format!(
                    "SELECT a.id, a.kind, a.actor, a.title, a.body, a.media_path, a.url, a.ts_sec, a.day_int, a.hour_of_day,
                            bm25(activity_fts, 2.0, 3.0, 4.0, 1.5, 2.0, 1.0)
                     FROM activity_fts JOIN activity a ON a.id = activity_fts.rowid
                     WHERE {}
                     ORDER BY bm25(activity_fts, 2.0, 3.0, 4.0, 1.5, 2.0, 1.0) ASC, a.ts_sec DESC
                     LIMIT ?",
                    conds.join(" AND ")
                );
                if let Ok(mut stmt) = conn.prepare(&sql)
                    && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                        let rel: String = r.get(5)?;
                        let k: String = r.get(1)?;
                        let t: String = r.get(3)?;
                        let ts: i64 = r.get(7)?;
                        let rank: f64 = r.get(10)?;
                        Ok(SearchResult {
                            entity_type: "activity".into(),
                            entity_id: r.get(0)?,
                            thread_id: 0,
                            title: if !t.is_empty() { t } else { k.replace('_', " ") },
                            subtitle: r.get(2)?,
                            snippet: r.get(4)?,
                            media_path: resolve_abs(archive_root, &rel),
                            url: r.get(6)?,
                            ts_sec: ts,
                            day_int: r.get(8)?,
                            score: (0.26 + 0.64 * bm25_to_unit(rank) + recency_bonus(ts)).clamp(0.1, 1.0),
                            match_kind: if !pq.phrases.is_empty() { SearchMatchKind::Phrase } else { SearchMatchKind::Exact },
                            matched_terms: display_terms.clone(),
                            hour_of_day: r.get(9)?,
                            ..Default::default()
                        })
                    })
                {
                    for r in rows.flatten() {
                        if !contains_excluded(&format!("{} {} {}", r.title, r.subtitle, r.snippet), &pq.excludes) {
                            strong_hits += 1;
                            insert_hit(r);
                        }
                    }
                }
            }
        } else if scope == "activity" {
            let mut conds = Vec::new();
            let mut vals: Vec<rusqlite::types::Value> = Vec::new();
            push_day_conds(&mut conds, &mut vals, "day_int", &mf);
            if let Some((h0, h1)) = mf.time_of_day.hour_bounds() {
                conds.push("hour_of_day BETWEEN ? AND ?".into());
                vals.push(h0.into());
                vals.push(h1.into());
            }
            let where_sql = if conds.is_empty() { String::new() } else { format!("WHERE {}", conds.join(" AND ")) };
            let sql = format!(
                "SELECT id, kind, actor, title, body, media_path, url, ts_sec, day_int, hour_of_day
                 FROM activity {where_sql} ORDER BY ts_sec DESC LIMIT ?",
            );
            vals.push(per_table_limit.into());
            if let Ok(mut stmt) = conn.prepare(&sql)
                && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                    let rel: String = r.get(5)?;
                    let k: String = r.get(1)?;
                    let t: String = r.get(3)?;
                    let ts: i64 = r.get(7)?;
                    Ok(SearchResult {
                        entity_type: "activity".into(),
                        entity_id: r.get(0)?,
                        thread_id: 0,
                        title: if !t.is_empty() { t } else { k.replace('_', " ") },
                        subtitle: r.get(2)?,
                        snippet: r.get(4)?,
                        media_path: resolve_abs(archive_root, &rel),
                        url: r.get(6)?,
                        ts_sec: ts,
                        day_int: r.get(8)?,
                        score: 0.42 + recency_bonus(ts),
                        match_kind: SearchMatchKind::Operator,
                        hour_of_day: r.get(9)?,
                        ..Default::default()
                    })
                })
            {
                for r in rows.flatten() {
                    insert_hit(r);
                }
            }
        }
    }

    // 4. Stories (direct diacritic-folded + fuzzy matching!)
    if (scope == "all" || scope == "stories") && !mf.has_audio {
        let mut conds = Vec::new();
        let mut vals: Vec<rusqlite::types::Value> = Vec::new();
        push_day_conds(&mut conds, &mut vals, "day_int", &mf);
        if let Some((h0, h1)) = mf.time_of_day.hour_bounds() {
            conds.push("hour_of_day BETWEEN ? AND ?".into());
            vals.push(h0.into());
            vals.push(h1.into());
        }
        if mf.has_reaction {
            conds.push("reactions_count > 0".into());
        }
        if mf.bookmarked_only {
            conds.push("EXISTS (SELECT 1 FROM bookmarks b WHERE b.entity_type='story' AND b.entity_id = stories.id)".into());
        }
        let q_joined = pq.positive_display_terms().join(" ");
        let use_sql_like_fast = !q_joined.is_empty()
            && mf.fuzzy_mode != SearchFuzzyMode::Fuzzy
            && strong_hits >= 20;
        if use_sql_like_fast {
            let pat = format!("%{}%", pq.positive_display_terms()[0]);
            conds.push("(title LIKE ? OR caption LIKE ? OR music_genre LIKE ?)".into());
            vals.push(pat.clone().into());
            vals.push(pat.clone().into());
            vals.push(pat.into());
        }
        let where_sql = if conds.is_empty() { String::new() } else { format!("WHERE {}", conds.join(" AND ")) };
        let sql = format!(
            "SELECT id, title, caption, music_genre, media_rel_path, reactions_count, ts_sec, day_int, hour_of_day
             FROM stories {where_sql} ORDER BY ts_sec DESC LIMIT 2500"
        );
        let mut story_added = 0usize;
        if let Ok(mut stmt) = conn.prepare(&sql)
            && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i32>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i32>(7)?,
                    r.get::<_, i32>(8)?,
                ))
            })
        {
            for (id, title, cap, genre, rel, rx, ts, day, hr) in rows.flatten() {
                if q_joined.is_empty() && scope != "stories" {
                    break;
                }
                let hay = format!("{title} {cap} {genre}");
                if contains_excluded(&hay, &pq.excludes) {
                    continue;
                }
                let (sc, mk) = if q_joined.is_empty() {
                    (0.46 + recency_bonus(ts), SearchMatchKind::Operator)
                } else if let Some(pair) = fuzzy_text_score(&q_joined, &hay, mf.fuzzy_mode) {
                    pair
                } else {
                    continue;
                };
                if mk == SearchMatchKind::Fuzzy {
                    used_fuzzy_fallback = true;
                }
                insert_hit(SearchResult {
                    entity_type: "story".into(),
                    entity_id: id,
                    thread_id: 0,
                    title: if title.is_empty() { "Story".into() } else { title },
                    subtitle: format!("Story · {rx} reactions"),
                    snippet: cap,
                    media_path: resolve_abs(archive_root, &rel),
                    url: String::new(),
                    ts_sec: ts,
                    day_int: day,
                    score: (sc + recency_bonus(ts)).clamp(0.1, 1.0),
                    match_kind: mk,
                    matched_terms: display_terms.clone(),
                    hour_of_day: hr,
                    ..Default::default()
                });
                story_added += 1;
                if story_added >= 60 {
                    break;
                }
            }
        }
    }

    // 5. Connections (BUG FIX: properly honors exact_day / day_from / day_to + fuzzy name/handle matching!)
    if (scope == "all" || scope == "connections") && !mf.has_audio && !mf.has_media {
        let mut conds = Vec::new();
        let mut vals: Vec<rusqlite::types::Value> = Vec::new();
        push_day_conds(&mut conds, &mut vals, "day_int", &mf);
        let q_joined = pq.positive_display_terms().join(" ");
        let use_sql_like_fast = !q_joined.is_empty()
            && mf.fuzzy_mode != SearchFuzzyMode::Fuzzy
            && strong_hits >= 20;
        if use_sql_like_fast {
            let pat = format!("%{}%", pq.positive_display_terms()[0].to_lowercase());
            conds.push("(username_norm LIKE ? OR LOWER(display_name) LIKE ?)".into());
            vals.push(pat.clone().into());
            vals.push(pat.into());
        }
        let where_sql = if conds.is_empty() { String::new() } else { format!("WHERE {}", conds.join(" AND ")) };
        let sql = format!(
            "SELECT id, list_kind, username, display_name, url, ts_sec, day_int
             FROM connections {where_sql} ORDER BY ts_sec DESC LIMIT 4000"
        );
        if let Ok(mut stmt) = conn.prepare(&sql)
            && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i32>(6)?,
                ))
            })
        {
            let mut added = 0usize;
            for (id, kind, uname, dname, url, ts, day) in rows.flatten() {
                if q_joined.is_empty() && scope != "connections" {
                    break;
                }
                let hay = format!("{uname} {dname}");
                if contains_excluded(&hay, &pq.excludes) {
                    continue;
                }
                let (sc, mk) = if q_joined.is_empty() {
                    (0.42 + recency_bonus(ts), SearchMatchKind::Operator)
                } else if let Some(pair) = fuzzy_text_score(&q_joined, &hay, mf.fuzzy_mode) {
                    pair
                } else {
                    continue;
                };
                if mk == SearchMatchKind::Fuzzy {
                    used_fuzzy_fallback = true;
                }
                insert_hit(SearchResult {
                    entity_type: "connection".into(),
                    entity_id: id,
                    thread_id: 0,
                    title: format!("@{uname}"),
                    subtitle: kind.replace('_', " "),
                    snippet: dname,
                    media_path: String::new(),
                    url,
                    ts_sec: ts,
                    day_int: day,
                    score: sc.clamp(0.1, 1.0),
                    match_kind: mk,
                    matched_terms: display_terms.clone(),
                    ..Default::default()
                });
                added += 1;
                if added >= 50 {
                    break;
                }
            }
        }
    }

    // 6. Media Vault (NOW included in "all" + BUG FIX: properly honors exact_day / day_from / day_to!)
    if scope == "all" || scope == "media" {
        let mut conds = Vec::new();
        let mut vals: Vec<rusqlite::types::Value> = Vec::new();
        push_day_conds(&mut conds, &mut vals, "day_int", &mf);
        if mf.has_audio {
            conds.push("media_kind = 'audio'".into());
        } else if mf.msg_kind == "photo" {
            conds.push("media_kind = 'image'".into());
        } else if mf.msg_kind == "video" {
            conds.push("media_kind = 'video'".into());
        }
        if mf.archived_only {
            conds.push("is_archived = 1".into());
        }
        if mf.bookmarked_only {
            conds.push("EXISTS (SELECT 1 FROM bookmarks b WHERE b.entity_type='media' AND b.entity_id = media.id)".into());
        }
        let q_joined = pq.positive_display_terms().join(" ");
        if scope == "media" || !q_joined.is_empty() {
            let use_sql_like_fast = !q_joined.is_empty()
                && mf.fuzzy_mode != SearchFuzzyMode::Fuzzy
                && strong_hits >= 20;
            if use_sql_like_fast {
                let pat = format!("%{}%", pq.positive_display_terms()[0]);
                conds.push("(basename LIKE ? OR caption LIKE ? OR rel_path LIKE ?)".into());
                vals.push(pat.clone().into());
                vals.push(pat.clone().into());
                vals.push(pat.into());
            }
            let where_sql = if conds.is_empty() { String::new() } else { format!("WHERE {}", conds.join(" AND ")) };
            let scan_limit = if scope == "media" { 4000 } else { 800 };
            let sql = format!(
                "SELECT id, rel_path, basename, source_cat, media_kind, caption, ts_sec, day_int
                 FROM media {where_sql} ORDER BY ts_sec DESC LIMIT {scan_limit}"
            );
            if let Ok(mut stmt) = conn.prepare(&sql)
                && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, i64>(6)?,
                        r.get::<_, i32>(7)?,
                    ))
                })
            {
                let mut added = 0usize;
                let max_media = if scope == "media" { mf.limit as usize } else { 30 };
                for (id, rel, base, cat, kind, cap, ts, day) in rows.flatten() {
                    let hay = format!("{base} {cap} {cat} {rel}");
                    if contains_excluded(&hay, &pq.excludes) {
                        continue;
                    }
                    let (sc, mk) = if q_joined.is_empty() {
                        (0.40 + recency_bonus(ts), SearchMatchKind::Operator)
                    } else if let Some(pair) = fuzzy_text_score(&q_joined, &hay, mf.fuzzy_mode) {
                        pair
                    } else {
                        continue;
                    };
                    if mk == SearchMatchKind::Fuzzy {
                        used_fuzzy_fallback = true;
                    }
                    insert_hit(SearchResult {
                        entity_type: "media".into(),
                        entity_id: id,
                        thread_id: 0,
                        title: base,
                        subtitle: format!("{cat} · {kind}"),
                        snippet: if !cap.is_empty() { cap } else { rel.clone() },
                        media_path: resolve_abs(archive_root, &rel),
                        url: String::new(),
                        ts_sec: ts,
                        day_int: day,
                        score: (sc * 0.92 + recency_bonus(ts)).clamp(0.1, 1.0),
                        match_kind: mk,
                        matched_terms: display_terms.clone(),
                        msg_kind: kind,
                        ..Default::default()
                    });
                    added += 1;
                    if added >= max_media {
                        break;
                    }
                }
            }
        }
    }

    let mut results: Vec<SearchResult> = dedup.into_values().collect();
    let total_estimated = results.len();
    let timeline = build_timeline_buckets(&results);

    match mf.sort {
        SearchSort::Relevance => results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.ts_sec.cmp(&a.ts_sec))
        }),
        SearchSort::Newest => results.sort_by(|a, b| {
            b.ts_sec
                .cmp(&a.ts_sec)
                .then_with(|| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal))
        }),
        SearchSort::Oldest => results.sort_by(|a, b| {
            a.ts_sec
                .cmp(&b.ts_sec)
                .then_with(|| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal))
        }),
        SearchSort::Timeline => results.sort_by(|a, b| {
            b.day_int
                .cmp(&a.day_int)
                .then_with(|| b.ts_sec.cmp(&a.ts_sec))
        }),
        SearchSort::Sender => results.sort_by(|a, b| {
            fold_text(&a.subtitle)
                .cmp(&fold_text(&b.subtitle))
                .then_with(|| b.ts_sec.cmp(&a.ts_sec))
        }),
    }
    results.truncate(mf.limit as usize);

    SearchResponse {
        results,
        total_estimated,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
        fuzzy_expansions,
        active_filter_chips: pq.chips,
        timeline,
        used_fuzzy_fallback,
    }
}

/// Unified Messages-bar hybrid DM search (FTS5 + fuzzy vocab + inline operators).
pub fn search_dm_unified(
    conn: &Connection,
    raw_query: &str,
    scope: DateScope,
    fuzzy_mode: SearchFuzzyMode,
    extra_filter: &SearchFilter,
    limit: i64,
) -> (Vec<DmContentHit>, Vec<(String, String)>, f64) {
    let (exact, df, dt) = scope.bounds();
    let mut f = extra_filter.clone();
    f.scope = "messages".into();
    f.exact_day = exact.or(f.exact_day);
    f.day_from = df.or(f.day_from);
    f.day_to = dt.or(f.day_to);
    f.fuzzy_mode = fuzzy_mode;
    f.limit = limit;

    let resp = hybrid_search(conn, "", raw_query, &f);
    let hits = resp
        .results
        .into_iter()
        .map(|r| DmContentHit {
            msg_id: r.entity_id,
            thread_id: r.thread_id,
            thread_title: r.title,
            sender: r.subtitle,
            is_me: r.is_me,
            snippet: r.snippet,
            msg_kind: r.msg_kind,
            ts_sec: r.ts_sec,
            day_int: r.day_int,
            score: r.score,
            match_kind: r.match_kind,
            matched_terms: r.matched_terms,
        })
        .collect();
    (hits, resp.fuzzy_expansions, resp.elapsed_ms)
}

/// In-chat hybrid FTS5 + fuzzy search returning `(msg_id, ts_sec)` pairs.
pub fn search_in_thread_hybrid(
    conn: &Connection,
    thread_id: i64,
    raw_query: &str,
    scope: DateScope,
    fuzzy_mode: SearchFuzzyMode,
    limit: i64,
) -> Vec<(i64, i64)> {
    let pq = parse_query(raw_query);
    if !pq.has_any_constraint() {
        return Vec::new();
    }
    let (exact, df, dt) = scope.bounds();
    let mf = MergedFilter {
        scope: "messages".into(),
        exact_day: pq.exact_day.or(exact),
        day_from: if pq.exact_day.or(exact).is_some() { None } else { pq.day_from.or(df) },
        day_to: if pq.exact_day.or(exact).is_some() { None } else { pq.day_to.or(dt) },
        sender: pq.sender.clone().unwrap_or_default(),
        thread_query: String::new(),
        direction: pq.direction.unwrap_or(DirectionFilter::All),
        msg_kind: pq.msg_kind.clone().unwrap_or_default(),
        has_media: pq.has_media,
        has_audio: pq.has_audio,
        has_link: pq.has_link,
        has_reaction: pq.has_reaction,
        bookmarked_only: pq.bookmarked_only,
        archived_only: false,
        groups_only: false,
        min_len: 0,
        time_of_day: pq.time_of_day.unwrap_or(TimeOfDayFilter::Any),
        fuzzy_mode,
        sort: SearchSort::Newest,
        limit,
    };

    let run_with_expr = |fts_expr: Option<&str>| -> Vec<(i64, i64)> {
        let mut conds = vec!["m.thread_id = ?".to_string()];
        let mut vals: Vec<rusqlite::types::Value> = vec![thread_id.into()];
        let from_sql = if let Some(expr) = fts_expr {
            conds.push("messages_fts MATCH ?".into());
            vals.push(expr.to_string().into());
            "FROM messages_fts JOIN messages m ON m.id = messages_fts.rowid JOIN threads t ON t.id = m.thread_id"
        } else {
            "FROM messages m JOIN threads t ON t.id = m.thread_id"
        };
        push_message_facets(&mut conds, &mut vals, &mf, &pq.excludes);
        vals.push(limit.into());
        let sql = format!(
            "SELECT m.id, m.ts_sec {from_sql} WHERE {} ORDER BY m.ts_sec DESC, m.id DESC LIMIT ?",
            conds.join(" AND ")
        );
        conn.prepare(&sql)
            .ok()
            .and_then(|mut s| {
                s.query_map(params_from_iter(vals), |r| Ok((r.get(0)?, r.get(1)?)))
                    .ok()
                    .map(|it| it.flatten().collect())
            })
            .unwrap_or_default()
    };

    if !pq.has_text_query() {
        return run_with_expr(None);
    }

    let strict = build_fts_match(&pq.terms, &pq.phrases, false);
    let mut hits = if !strict.is_empty() {
        run_with_expr(Some(&strict))
    } else {
        Vec::new()
    };

    if (hits.is_empty() || fuzzy_mode == SearchFuzzyMode::Fuzzy || !pq.fuzzy_terms.is_empty())
        && fuzzy_mode != SearchFuzzyMode::Strict
    {
        let mut exp_tokens = Vec::new();
        for tok in pq.fuzzy_terms.iter().chain(pq.terms.iter()) {
            for (cand, _) in expand_term_via_vocab(conn, tok, fuzzy_mode, 4) {
                if !exp_tokens.contains(&cand) {
                    exp_tokens.push(cand);
                }
            }
        }
        if !exp_tokens.is_empty() {
            let fuzzy_expr = build_fts_match(&exp_tokens, &[], true);
            let mut seen: HashSet<i64> = hits.iter().map(|(id, _)| *id).collect();
            for pair in run_with_expr(Some(&fuzzy_expr)) {
                if seen.insert(pair.0) {
                    hits.push(pair);
                }
            }
            hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
            hits.truncate(limit as usize);
        }
    }
    hits
}

/// Escape text strictly for Pango markup.
pub fn escape_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Safely highlight matched terms in plain text using Pango markup (case/accent aware).
pub fn highlight_snippet_markup(text: &str, terms: &[String], bg_rgba: &str, fg_hex: &str) -> String {
    if terms.is_empty() || text.is_empty() {
        return escape_markup(text);
    }
    let clean_terms: Vec<String> = terms
        .iter()
        .map(|t| fold_text(t.trim()))
        .filter(|t| t.chars().count() >= 2)
        .collect();
    if clean_terms.is_empty() {
        return escape_markup(text);
    }

    let chars: Vec<char> = text.chars().collect();
    let folded_chars: Vec<char> = chars
        .iter()
        .map(|c| fold_text(&c.to_string()).chars().next().unwrap_or(*c))
        .collect();
    let mut mark = vec![false; chars.len()];
    for term in &clean_terms {
        let tc: Vec<char> = term.chars().collect();
        let tl = tc.len();
        if tl == 0 || tl > folded_chars.len() {
            continue;
        }
        let mut i = 0;
        while i + tl <= folded_chars.len() {
            if folded_chars[i..i + tl] == tc[..] {
                for m in &mut mark[i..i + tl] {
                    *m = true;
                }
                i += tl;
            } else {
                i += 1;
            }
        }
    }

    let mut out = String::with_capacity(text.len() + 32);
    let mut in_hl = false;
    for (idx, ch) in chars.iter().enumerate() {
        let want = mark[idx];
        if want && !in_hl {
            out.push_str(&format!("<span background=\"{bg_rgba}\" foreground=\"{fg_hex}\" weight=\"bold\">"));
            in_hl = true;
        } else if !want && in_hl {
            out.push_str("</span>");
            in_hl = false;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(*other),
        }
    }
    if in_hl {
        out.push_str("</span>");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::SCHEMA_SQL;

    #[test]
    fn fold_and_squeeze_handle_diacritics_and_slang() {
        assert_eq!(fold_text("Montréal Café ÉTÉ"), "montreal cafe ete");
        assert_eq!(squeeze_repeats("heyyyyy goooood"), "heyy good");
    }

    #[test]
    fn fuzzy_metrics_recover_typos_and_transpositions() {
        assert_eq!(damerau_levenshtein_bounded("bonjour", "bonjor", 2), Some(1));
        assert_eq!(damerau_levenshtein_bounded("montreal", "montraal", 2), Some(1));
        assert_eq!(damerau_levenshtein_bounded("the", "teh", 1), Some(1));
        assert!(jaro_winkler("instagram", "instgram") > 0.90);
        assert!(trigram_dice("chronogram", "cronogram") > 0.65);

        let hit = fuzzy_term_score("bonjor", "bonjour", SearchFuzzyMode::Hybrid);
        assert!(hit.is_some());
        assert_eq!(hit.unwrap().1, SearchMatchKind::Fuzzy);
        assert!(fuzzy_term_score("bonjor", "bonjour", SearchFuzzyMode::Strict).is_none());
    }

    #[test]
    fn parse_query_extracts_operators_phrases_and_exclusions() {
        let pq = parse_query(
            r#"from:me in:"Weekend Crew" has:audio after:2023-05 before:2024-01 time:night "coffee shop" -spam ~bonjor"#,
        );
        assert_eq!(pq.direction, Some(DirectionFilter::Sent));
        assert_eq!(pq.thread_query.as_deref(), Some("Weekend Crew"));
        assert!(pq.has_audio);
        assert_eq!(pq.day_from, Some(20230501));
        assert_eq!(pq.day_to, Some(20240131));
        assert_eq!(pq.time_of_day, Some(TimeOfDayFilter::Night));
        assert_eq!(pq.phrases, vec!["coffee shop".to_string()]);
        assert_eq!(pq.excludes, vec!["spam".to_string()]);
        assert_eq!(pq.fuzzy_terms, vec!["bonjor".to_string()]);
    }

    #[test]
    fn highlight_markup_escapes_html_safely() {
        let hl = highlight_snippet_markup("Hello <Café> & friends", &["cafe".into()], "#0a84ff", "#fff");
        assert!(hl.contains("&lt;<span"));
        assert!(hl.contains("Café</span>&gt; &amp;"));
    }

    #[test]
    fn hybrid_search_integration_recovers_typos_and_filters_chronologically() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_SQL).unwrap();
        conn.execute(
            "INSERT INTO threads(id,folder_key,category,title,title_norm,message_count) VALUES(1,'inbox/a','inbox','Alex','alex',3)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages(id,thread_id,sender,is_me,text,msg_kind,ts_sec,day_int,hour_of_day) VALUES(1,1,'Me',1,'Bonjour depuis Montreal','text',1700000000,20231114,22)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages(id,thread_id,sender,is_me,text,msg_kind,ts_sec,day_int,hour_of_day) VALUES(2,1,'Alex',0,'Spam message bonjour','text',1710000000,20240309,9)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO connections(id,list_kind,username,username_norm,display_name,ts_sec,day_int) VALUES(1,'follower','alex_demo','alex_demo','Alex',1690000000,20230722)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO connections(id,list_kind,username,username_norm,display_name,ts_sec,day_int) VALUES(2,'follower','alex_old','alex_old','Alex',1600000000,20200913)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO media(id,rel_path,basename,source_cat,media_kind,caption,ts_sec,day_int) VALUES(1,'media/a.jpg','montreal_sunset.jpg','posts','image','Sunset view',1700000000,20231114)",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO messages_fts(messages_fts) VALUES('rebuild');
             INSERT INTO activity_fts(activity_fts) VALUES('rebuild');
             INSERT INTO posts_fts(posts_fts) VALUES('rebuild');",
        )
        .unwrap();

        // Fuzzy typo recovery + exclusion + timeline bucket
        let resp = hybrid_search(&conn, "/tmp", "bonjor -spam", &SearchFilter::default());
        assert!(resp.results.iter().any(|r| r.entity_type == "message" && r.entity_id == 1));
        assert!(!resp.results.iter().any(|r| r.entity_type == "message" && r.entity_id == 2));
        assert!(resp.used_fuzzy_fallback);
        assert!(!resp.timeline.is_empty());

        // Connections date filter bug fix verification
        let f_conn = SearchFilter {
            scope: "connections".into(),
            day_from: Some(20230101),
            day_to: Some(20231231),
            ..Default::default()
        };
        let c_resp = hybrid_search(&conn, "/tmp", "alex", &f_conn);
        assert_eq!(c_resp.results.len(), 1);
        assert_eq!(c_resp.results[0].entity_id, 1);

        // Media included in "all" + date bounds
        let f_med = SearchFilter {
            scope: "all".into(),
            day_from: Some(20231101),
            day_to: Some(20231130),
            ..Default::default()
        };
        let m_resp = hybrid_search(&conn, "/tmp", "montraal", &f_med);
        assert!(m_resp.results.iter().any(|r| r.entity_type == "media" && r.entity_id == 1));
    }
}
