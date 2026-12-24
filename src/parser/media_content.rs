use crate::parser::html::{
    MediaResolver, extract_attr_values, extract_base_href, extract_footer_date, extract_h2,
    extract_hashtags, extract_kv_pairs, main_slice, parse_meta_date, sniff_media_magic,
    split_pam_cards,
};
use anyhow::Result;
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

fn file_meta(path: &Path) -> (i64, i64) {
    let Ok(m) = fs::metadata(path) else {
        return (0, 0);
    };
    let sz = m.len() as i64;
    let mt = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    (sz, mt)
}

fn record_file(conn: &Connection, rel: &str, abs: &Path, cat: &str, count: usize) {
    let (sz, mt) = file_meta(abs);
    let _ = conn.execute(
        "INSERT OR REPLACE INTO indexed_files(rel_path, size_bytes, mtime_sec, category, record_count)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![rel, sz, mt, cat, count as i64],
    );
}

fn upsert_media(
    conn: &Connection,
    root: &Path,
    rel_path: &str,
    source_cat: &str,
    ts_sec: i64,
    day_int: i32,
    is_linked: bool,
    caption: &str,
    title: &str,
    device_id: &str,
    camera_pos: &str,
    lat: f64,
    lon: f64,
    subtitles_path: &str,
    reactions_count: i32,
    is_archived: bool,
    is_draft: bool,
    source_file: &str,
) -> Option<i64> {
    let abs = root.join(rel_path);
    if !abs.is_file() {
        return None;
    }
    let (sz, mtime) = file_meta(&abs);
    let basename = Path::new(rel_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let is_extless = Path::new(rel_path).extension().is_none();
    let (kind, mime) = sniff_media_magic(&abs);
    let final_ts = if ts_sec > 0 { ts_sec } else { mtime };
    let final_day = if day_int > 0 {
        day_int
    } else if final_ts > 0 {
        use chrono::{DateTime, Datelike, Utc};
        DateTime::<Utc>::from_timestamp(final_ts, 0)
            .map(|dt| dt.year() * 10000 + dt.month() as i32 * 100 + dt.day() as i32)
            .unwrap_or(0)
    } else {
        0
    };

    let _ = conn.execute(
        "INSERT INTO media(
            rel_path, basename, source_cat, media_kind, mime, size_bytes, ts_sec, day_int,
            is_linked, is_extless, caption, title, device_id, camera_pos, latitude, longitude,
            subtitles_path, reactions_count, is_archived, is_draft, source_file
        ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)
        ON CONFLICT(rel_path) DO UPDATE SET
            is_linked = MAX(is_linked, excluded.is_linked),
            caption = CASE WHEN excluded.caption != '' THEN excluded.caption ELSE caption END,
            title = CASE WHEN excluded.title != '' THEN excluded.title ELSE title END,
            device_id = CASE WHEN excluded.device_id != '' THEN excluded.device_id ELSE device_id END,
            camera_pos = CASE WHEN excluded.camera_pos != '' THEN excluded.camera_pos ELSE camera_pos END,
            subtitles_path = CASE WHEN excluded.subtitles_path != '' THEN excluded.subtitles_path ELSE subtitles_path END,
            reactions_count = MAX(reactions_count, excluded.reactions_count),
            is_archived = MAX(is_archived, excluded.is_archived),
            source_cat = CASE WHEN excluded.is_linked=1 THEN excluded.source_cat ELSE source_cat END,
            ts_sec = CASE WHEN excluded.ts_sec > 0 AND excluded.is_linked=1 THEN excluded.ts_sec ELSE ts_sec END,
            day_int = CASE WHEN excluded.day_int > 0 AND excluded.is_linked=1 THEN excluded.day_int ELSE day_int END",
        params![
            rel_path,
            basename,
            source_cat,
            kind,
            mime,
            sz,
            final_ts,
            final_day,
            if is_linked { 1 } else { 0 },
            if is_extless { 1 } else { 0 },
            caption,
            title,
            device_id,
            camera_pos,
            lat,
            lon,
            subtitles_path,
            reactions_count,
            if is_archived { 1 } else { 0 },
            if is_draft { 1 } else { 0 },
            source_file,
        ],
    );
    conn.query_row("SELECT id FROM media WHERE rel_path = ?1", params![rel_path], |r| r.get(0))
        .ok()
}

pub fn parse_stories_and_posts(
    conn: &Connection,
    root: &Path,
    resolver: &MediaResolver,
) -> Result<(usize, usize)> {
    // 1. Pre-load story reaction counts from logged_information/past_instagram_insights/stories.html
    let mut story_reactions: HashMap<String, i32> = HashMap::new();
    let ins_rel = "logged_information/past_instagram_insights/stories.html";
    let ins_path = root.join(ins_rel);
    if ins_path.is_file()
        && let Ok(html) = fs::read_to_string(&ins_path)
    {
        let base = extract_base_href(&html);
        let dir = "logged_information/past_instagram_insights";
        for card in split_pam_cards(main_slice(&html)) {
            let mut media_rel = String::new();
            for r in extract_attr_values(card, "src") {
                if let Some(res) = resolver.resolve(dir, &base, &r) {
                    media_rel = res;
                    break;
                }
            }
            if media_rel.is_empty() {
                for r in extract_attr_values(card, "href") {
                    if let Some(res) = resolver.resolve(dir, &base, &r) {
                        media_rel = res;
                        break;
                    }
                }
            }
            let mut rx = 0i32;
            for (k, v) in extract_kv_pairs(card) {
                if k.eq_ignore_ascii_case("reactions") {
                    rx = v.trim().parse().unwrap_or(0);
                }
            }
            if !media_rel.is_empty() {
                story_reactions.insert(media_rel, rx);
            }
        }
        record_file(conn, ins_rel, &ins_path, "story_insights", story_reactions.len());
    }

    // 2. Parse your_instagram_activity/media/stories.html
    let mut stories_count = 0usize;
    let st_rel = "your_instagram_activity/media/stories.html";
    let st_path = root.join(st_rel);
    if st_path.is_file()
        && let Ok(html) = fs::read_to_string(&st_path)
    {
        let base = extract_base_href(&html);
        let dir = "your_instagram_activity/media";
        for card in split_pam_cards(main_slice(&html)) {
            let title = extract_h2(card);
            let date_str = extract_footer_date(card);
            let (ts, day, hour, _) = parse_meta_date(&date_str).unwrap_or((0, 0, 0, 0));

            let mut media_rel = String::new();
            for r in extract_attr_values(card, "src") {
                if let Some(res) = resolver.resolve(dir, &base, &r) {
                    media_rel = res;
                    break;
                }
            }
            if media_rel.is_empty() {
                for r in extract_attr_values(card, "href") {
                    if let Some(res) = resolver.resolve(dir, &base, &r) {
                        media_rel = res;
                        break;
                    }
                }
            }

            let mut device_id = String::new();
            let mut camera_pos = String::new();
            let mut source_type = String::new();
            let mut music_genre = String::new();
            for (k, v) in extract_kv_pairs(card) {
                match k.to_ascii_lowercase().as_str() {
                    "device id" => device_id = v.trim().to_string(),
                    "camera position" => camera_pos = v.trim().to_string(),
                    "source type" => source_type = v.trim().to_string(),
                    "music genre" => music_genre = v.trim().to_string(),
                    _ => {}
                }
            }
            let rx = story_reactions.get(&media_rel).copied().unwrap_or(0);
            let mut media_id = None;
            let mut mkind = "video".to_string();
            if !media_rel.is_empty() {
                let (mk, _) = sniff_media_magic(&root.join(&media_rel));
                mkind = mk.to_string();
                media_id = upsert_media(
                    conn, root, &media_rel, "story", ts, day, true, "", &title,
                    &device_id, &camera_pos, 0.0, 0.0, "", rx, false, false, st_rel,
                );
            }
            conn.execute(
                "INSERT INTO stories(media_id, media_rel_path, media_kind, title, caption, device_id, camera_pos, source_type, music_genre, reactions_count, ts_sec, day_int, hour_of_day, source_file)
                 VALUES(?1,?2,?3,?4,'',?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![media_id, media_rel, mkind, title, device_id, camera_pos, source_type, music_genre, rx, ts, day, hour, st_rel],
            )?;
            stories_count += 1;
        }
        record_file(conn, st_rel, &st_path, "stories", stories_count);
    }

    // 3. Parse posts.html, archived_posts.html, other_content.html, reposts.html, profile_photos.html, your_instants.html
    let mut posts_count = 0usize;
    let specs: &[(&str, &str, &str, bool)] = &[
        ("your_instagram_activity/media/posts.html", "post", "post", false),
        ("your_instagram_activity/media/archived_posts.html", "archived_post", "archived_post", true),
        ("your_instagram_activity/media/other_content.html", "other_content", "other_content", false),
        ("your_instagram_activity/media/reposts.html", "repost", "repost", false),
        ("your_instagram_activity/media/profile_photos.html", "profile_photo", "profile_photo", false),
        ("your_instagram_activity/instants/your_instants.html", "instant", "instant", false),
    ];

    let mut seen_media_for_post: HashSet<String> = HashSet::new();

    for &(rel, post_kind, media_cat, force_archived) in specs {
        let p = root.join(rel);
        if !p.is_file() {
            continue;
        }
        let Ok(html) = fs::read_to_string(&p) else {
            continue;
        };
        let base = extract_base_href(&html);
        let dir = Path::new(rel)
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_default();

        let mut file_cnt = 0usize;
        for card in split_pam_cards(main_slice(&html)) {
            let title = extract_h2(card);
            let mut caption = String::new();
            let mut url = String::new();
            let mut owner_username = String::new();
            let mut owner_name = String::new();
            let mut place = String::new();
            let mut lat = 0.0f64;
            let mut lon = 0.0f64;
            let mut is_draft = false;
            let mut is_published = true;
            let mut is_paid = false;
            let mut is_ai = false;
            let mut fsize = 0i64;
            let mut width = 0i32;
            let mut height = 0i32;
            let mut dur_ms = 0i64;
            let mut device_id = String::new();
            let mut subtitles_rel = String::new();
            let mut ts_sec = 0i64;
            let mut day_int = 0i32;

            let footer = extract_footer_date(card);
            if !footer.is_empty()
                && let Some((ts, d, _, _)) = parse_meta_date(&footer)
            {
                ts_sec = ts;
                day_int = d;
            }

            for (k, v) in extract_kv_pairs(card) {
                let kl = k.to_ascii_lowercase();
                let vt = v.trim();
                if kl == "caption" && !vt.is_empty() && caption.is_empty() {
                    caption = vt.to_string();
                } else if kl == "text" && caption.is_empty() && !vt.is_empty() {
                    caption = vt.to_string();
                } else if kl == "url" && vt.starts_with("http") && url.is_empty() {
                    url = vt.to_string();
                } else if kl == "username" && owner_username.is_empty() {
                    owner_username = vt.to_string();
                } else if kl == "name" && owner_name.is_empty() {
                    owner_name = vt.to_string();
                } else if kl == "latitude" {
                    lat = vt.parse().unwrap_or(0.0);
                } else if kl == "longitude" {
                    lon = vt.parse().unwrap_or(0.0);
                } else if kl == "draft" {
                    is_draft = vt.eq_ignore_ascii_case("true");
                } else if kl == "published" {
                    is_published = !vt.eq_ignore_ascii_case("false");
                } else if kl == "paid partnership" {
                    is_paid = vt.eq_ignore_ascii_case("true");
                } else if kl.contains("ai generated") {
                    is_ai = vt.eq_ignore_ascii_case("true");
                } else if kl.contains("file size") {
                    fsize = vt.parse().unwrap_or(0);
                } else if kl == "original width" {
                    width = vt.parse().unwrap_or(0);
                } else if kl == "original height" {
                    height = vt.parse().unwrap_or(0);
                } else if kl == "duration" {
                    dur_ms = (vt.parse::<f64>().unwrap_or(0.0) * 1000.0) as i64;
                } else if kl == "device id" {
                    device_id = vt.to_string();
                } else if (kl == "creation time" || kl == "update time") && ts_sec == 0 {
                    if let Some((ts, d, _, _)) = parse_meta_date(vt) {
                        ts_sec = ts;
                        day_int = d;
                    }
                } else if kl == "place" {
                    place = vt.to_string();
                }
            }

            if url.is_empty() {
                url = extract_attr_values(card, "href")
                    .into_iter()
                    .find(|u| u.starts_with("http"))
                    .unwrap_or_default();
            }

            let mut media_paths = Vec::new();
            let mut media_ids = Vec::new();
            let mut seen_local = HashSet::new();
            for attr in ["src", "href"] {
                for r in extract_attr_values(card, attr) {
                    if r.ends_with(".srt") {
                        if let Some(sub) = resolver.resolve(&dir, &base, &r) {
                            subtitles_rel = sub;
                        }
                        continue;
                    }
                    if let Some(res) = resolver.resolve(&dir, &base, &r)
                        && seen_local.insert(res.clone())
                    {
                        media_paths.push(res);
                    }
                }
            }

            let hashtags = extract_hashtags(card).join(" ");
            let is_archived = force_archived
                || media_paths.iter().any(|mp| mp.contains("archived_posts"));

            for mp in &media_paths {
                let effective_cat = if force_archived || mp.contains("archived_posts") {
                    "archived_post"
                } else {
                    media_cat
                };
                if let Some(mid) = upsert_media(
                    conn,
                    root,
                    mp,
                    effective_cat,
                    ts_sec,
                    day_int,
                    true,
                    &caption,
                    &title,
                    &device_id,
                    "",
                    lat,
                    lon,
                    &subtitles_rel,
                    0,
                    is_archived,
                    is_draft,
                    rel,
                ) {
                    media_ids.push(mid);
                    seen_media_for_post.insert(mp.clone());
                }
            }

            let primary_media_id = media_ids.first().copied();
            let media_ids_str = media_ids
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let media_paths_str = media_paths.join("\n");

            if media_paths.is_empty() && caption.is_empty() && title.is_empty() && url.is_empty() {
                continue;
            }

            conn.execute(
                "INSERT INTO posts(
                    post_kind, title, caption, url, owner_username, owner_name, hashtags,
                    media_ids, media_paths, primary_media_id, subtitles_path, place, latitude,
                    longitude, is_archived, is_draft, is_published, is_paid_partnership,
                    is_ai_generated, file_size_bytes, width, height, duration_ms, ts_sec, day_int, source_file
                ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
                params![
                    post_kind, title, caption, url, owner_username, owner_name, hashtags,
                    media_ids_str, media_paths_str, primary_media_id, subtitles_rel, place, lat, lon,
                    if is_archived { 1 } else { 0 },
                    if is_draft { 1 } else { 0 },
                    if is_published { 1 } else { 0 },
                    if is_paid { 1 } else { 0 },
                    if is_ai { 1 } else { 0 },
                    fsize, width, height, dur_ms, ts_sec, day_int, rel
                ],
            )?;
            file_cnt += 1;
            posts_count += 1;
        }
        record_file(conn, rel, &p, post_kind, file_cnt);
    }

    let _ = seen_media_for_post;
    Ok((stories_count, posts_count))
}

/// Scan every media file on disk so that unreferenced / extensionless vault files
/// (like the 1,381 hidden JPEGs inside DM `photos/` folders!) are discoverable in Explore.
pub fn scan_media_vault(conn: &Connection, root: &Path) -> Result<usize> {
    let mut count = 0usize;
    let skip_exts = ["html", "htm", "json", "txt", "css", "js", "srt"];

    // Preload already-indexed paths in a HashSet so we only touch unlinked/new files quickly!
    let mut existing: HashSet<String> = HashSet::new();
    if let Ok(mut stmt) = conn.prepare("SELECT rel_path FROM media")
        && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
    {
        for r in rows.flatten() {
            existing.insert(r);
        }
    }

    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO media(
            rel_path, basename, source_cat, media_kind, mime, size_bytes, ts_sec, day_int,
            is_linked, is_extless, source_file
        ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,0,?9,'disk_scan')",
    )?;

    for entry in walkdir::WalkDir::new(root).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && skip_exts.contains(&ext.to_ascii_lowercase().as_str())
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().to_string();
        if rel_str.starts_with("files/") || existing.contains(&rel_str) {
            continue;
        }
        let (mut kind, mut mime) = sniff_media_magic(path);
        if kind == "other" {
            continue;
        }
        if rel_str.contains("/audio/") && kind == "video" {
            kind = "audio";
            mime = "audio/mp4";
        }
        let (sz, mtime) = file_meta(path);
        let day_int = if mtime > 0 {
            use chrono::{DateTime, Datelike, Utc};
            DateTime::<Utc>::from_timestamp(mtime, 0)
                .map(|dt| dt.year() * 10000 + dt.month() as i32 * 100 + dt.day() as i32)
                .unwrap_or(0)
        } else {
            0
        };
        let is_extless = path.extension().is_none();
        let source_cat = if rel_str.contains("/audio/") || kind == "audio" {
            "dm_audio"
        } else if rel_str.contains("stickers_used") {
            "sticker"
        } else if rel_str.contains("/gifs/") || kind == "gif" {
            "dm_gif"
        } else if rel_str.contains("/videos/") {
            "dm_video"
        } else if rel_str.contains("archived_posts") {
            "archived_post"
        } else if rel_str.contains("messages/") && is_extless {
            "vault_unlinked"
        } else if rel_str.contains("messages/") && kind == "image" {
            "dm_photo"
        } else if rel_str.contains("media/posts") {
            "post"
        } else {
            "vault_unlinked"
        };
        let bn = entry.file_name().to_string_lossy().to_string();
        stmt.execute(params![
            rel_str,
            bn,
            source_cat,
            kind,
            mime,
            sz,
            mtime,
            day_int,
            if is_extless { 1 } else { 0 }
        ])?;
        count += 1;
    }
    Ok(count)
}
