use crate::db::set_meta;
use anyhow::Result;
use chrono::{DateTime, Datelike, Timelike, Utc};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Fix Meta JSON export mojibake where UTF-8 bytes were mistakenly encoded as Latin-1 escapes.
pub fn fix_meta_mojibake(s: &str) -> String {
    if !s.chars().any(|c| ('\u{0080}'..='\u{00ff}').contains(&c)) {
        return s.to_string();
    }
    let bytes: Vec<u8> = s.chars().filter_map(|c| {
        let code = c as u32;
        if code <= 0xFF { Some(code as u8) } else { None }
    }).collect();
    if bytes.len() == s.chars().count()
        && let Ok(decoded) = String::from_utf8(bytes)
    {
        return decoded;
    }
    s.to_string()
}

fn ts_to_parts(ts_ms_or_sec: i64) -> (i64, i32, i32, i32) {
    let sec = if ts_ms_or_sec > 10_000_000_000 {
        ts_ms_or_sec / 1000
    } else {
        ts_ms_or_sec
    };
    if let Some(dt) = DateTime::<Utc>::from_timestamp(sec, 0) {
        let day = dt.year() * 10000 + dt.month() as i32 * 100 + dt.day() as i32;
        (sec, day, dt.hour() as i32, dt.weekday().num_days_from_monday() as i32)
    } else {
        (0, 0, 0, 0)
    }
}

/// Detect whether an archive folder is a Meta JSON export instead of HTML.
pub fn is_json_export(root: &Path) -> bool {
    root.join("your_instagram_activity/messages/inbox").is_dir()
        && walkdir::WalkDir::new(root.join("your_instagram_activity/messages/inbox"))
            .max_depth(2)
            .into_iter()
            .flatten()
            .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
}

pub fn parse_json_export(conn: &mut Connection, root: &Path) -> Result<(usize, usize)> {
    set_meta(conn, "export_format", "json")?;
    let mut aliases: HashSet<String> = HashSet::new();
    let mut total_threads = 0usize;
    let mut total_msgs = 0usize;

    // Profile info (best-effort)
    for rel in [
        "personal_information/personal_information/personal_information.json",
        "personal_information/personal_information.json",
    ] {
        let p = root.join(rel);
        if p.is_file()
            && let Ok(raw) = fs::read_to_string(&p)
            && let Ok(val) = serde_json::from_str::<Value>(&raw)
            && let Some(arr) = val.get("profile_user").and_then(|v| v.as_array())
            && let Some(first) = arr.first()
            && let Some(sm) = first.get("string_map_data")
        {
            let get_v = |k: &str| {
                sm.get(k)
                    .and_then(|o| o.get("value"))
                    .and_then(|v| v.as_str())
                    .map(fix_meta_mojibake)
                    .unwrap_or_default()
            };
            let u = get_v("Username");
            let n = get_v("Name");
            if !u.is_empty() { aliases.insert(u.to_lowercase()); }
            if !n.is_empty() { aliases.insert(n.to_lowercase()); }
            set_meta(conn, "owner_username", &u)?;
            set_meta(conn, "owner_name", &n)?;
            set_meta(conn, "owner_bio", &get_v("Bio"))?;
        }
    }

    // Messages
    let inbox = root.join("your_instagram_activity/messages/inbox");
    if inbox.is_dir() {
        let tx = conn.transaction()?;
        for entry in fs::read_dir(&inbox)?.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let folder_key = format!("inbox/{}", entry.file_name().to_string_lossy());
            let mut title = entry.file_name().to_string_lossy().to_string();
            let mut participants = Vec::new();
            let mut msgs_acc: Vec<(String, String, &'static str, String, String, String, i64, i32, i32, i32)> = Vec::new();

            for fentry in fs::read_dir(&dir)?.flatten() {
                let fp = fentry.path();
                if fp.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(&fp) else { continue };
                let Ok(val) = serde_json::from_str::<Value>(&raw) else { continue };
                if let Some(t) = val.get("title").and_then(|v| v.as_str()) {
                    title = fix_meta_mojibake(t);
                }
                if participants.is_empty()
                    && let Some(ps) = val.get("participants").and_then(|v| v.as_array())
                {
                    participants = ps
                        .iter()
                        .filter_map(|p| p.get("name").and_then(|v| v.as_str()).map(fix_meta_mojibake))
                        .collect();
                }
                if let Some(ms) = val.get("messages").and_then(|v| v.as_array()) {
                    for m in ms {
                        let sender = m
                            .get("sender_name")
                            .and_then(|v| v.as_str())
                            .map(fix_meta_mojibake)
                            .unwrap_or_default();
                        let text = m
                            .get("content")
                            .and_then(|v| v.as_str())
                            .map(fix_meta_mojibake)
                            .unwrap_or_default();
                        let ts_ms = m.get("timestamp_ms").and_then(|v| v.as_i64()).unwrap_or(0);
                        let (ts, day, hour, dow) = ts_to_parts(ts_ms);
                        let mut kind = "text";
                        let mut mpath = String::new();
                        if let Some(ph) = m.get("photos").and_then(|v| v.as_array()).and_then(|a| a.first()) {
                            kind = "photo";
                            mpath = ph.get("uri").and_then(|u| u.as_str()).unwrap_or("").to_string();
                        } else if let Some(vd) = m.get("videos").and_then(|v| v.as_array()).and_then(|a| a.first()) {
                            kind = "video";
                            mpath = vd.get("uri").and_then(|u| u.as_str()).unwrap_or("").to_string();
                        } else if let Some(au) = m.get("audio_files").and_then(|v| v.as_array()).and_then(|a| a.first()) {
                            kind = "audio";
                            mpath = au.get("uri").and_then(|u| u.as_str()).unwrap_or("").to_string();
                        }
                        let share_url = m
                            .get("share")
                            .and_then(|s| s.get("link"))
                            .and_then(|u| u.as_str())
                            .unwrap_or("")
                            .to_string();
                        if !share_url.is_empty() && kind == "text" {
                            kind = "share";
                        }
                        let rx = m
                            .get("reactions")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|r| {
                                        r.get("reaction")
                                            .and_then(|x| x.as_str())
                                            .map(fix_meta_mojibake)
                                    })
                                    .collect::<Vec<_>>()
                                    .join("|")
                            })
                            .unwrap_or_default();
                        msgs_acc.push((sender, text, kind, mpath, share_url, rx, ts, day, hour, dow));
                    }
                }
            }
            if msgs_acc.is_empty() {
                continue;
            }
            let cnt = msgs_acc.len() as i64;
            let first_ts = msgs_acc.iter().map(|x| x.6).filter(|&t| t > 0).min().unwrap_or(0);
            let last_ts = msgs_acc.iter().map(|x| x.6).max().unwrap_or(0);
            let first_day = msgs_acc.iter().map(|x| x.7).filter(|&d| d > 0).min().unwrap_or(0);
            let last_day = msgs_acc.iter().map(|x| x.7).max().unwrap_or(0);
            tx.execute(
                "INSERT INTO threads(folder_key, category, title, title_norm, is_group, participants_json, message_count, first_ts, last_ts, first_day, last_day)
                 VALUES(?1,'inbox',?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![folder_key, title, title.to_lowercase(), if participants.len() > 2 { 1 } else { 0 }, serde_json::to_string(&participants).unwrap_or_default(), cnt, first_ts, last_ts, first_day, last_day],
            )?;
            let tid = tx.last_insert_rowid();
            for (seq, (sender, text, kind, mpath, surl, rx, ts, day, hour, dow)) in msgs_acc.into_iter().enumerate() {
                let is_me = aliases.contains(&sender.to_lowercase());
                tx.execute(
                    "INSERT INTO messages(thread_id, sender, is_me, text, msg_kind, media_path, share_url, reactions, ts_sec, day_int, hour_of_day, dow, seq_in_file)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                    params![tid, sender, if is_me { 1 } else { 0 }, text, kind, mpath, surl, rx, ts, day, hour, dow, seq as i32],
                )?;
                total_msgs += 1;
            }
            total_threads += 1;
        }
        tx.commit()?;
    }

    Ok((total_threads, total_msgs))
}
