use crate::parser::html::{
    decode_entities, extract_attr_values, extract_base_href, extract_footer_date, extract_h1,
    extract_h2, parse_meta_date, sniff_media_magic, split_message_cards, strip_tags,
    strip_tags_compact,
};
use anyhow::Result;
use rayon::prelude::*;
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub struct ParsedMessage {
    pub sender: String,
    pub is_me: bool,
    pub text: String,
    pub msg_kind: &'static str,
    pub media_rel: String,
    pub share_title: String,
    pub share_owner: String,
    pub share_url: String,
    pub reactions: String,
    pub call_info: String,
    pub ts_sec: i64,
    pub day_int: i32,
    pub hour_of_day: i32,
    pub dow: i32,
    pub seq_in_file: i32,
}

pub struct ParsedThread {
    pub folder_key: String,
    pub category: String,
    pub title: String,
    pub participants: Vec<String>,
    pub files: Vec<(String, i64, i64, usize)>, // (rel_path, size, mtime, msg_count)
    pub messages: Vec<ParsedMessage>,
}

struct ThreadJob {
    folder_key: String,
    category: String,
    html_files: Vec<PathBuf>,
}

fn collect_thread_jobs(root: &Path) -> Vec<ThreadJob> {
    let mut jobs = Vec::new();
    let cats = [
        ("your_instagram_activity/messages/inbox", "inbox"),
        ("your_instagram_activity/messages/message_requests", "message_requests"),
        ("your_instagram_activity/messages/broadcast", "broadcast"),
        ("your_instagram_activity/messages/ai_conversations", "ai_conversations"),
    ];
    for (rel, cat) in cats {
        let dir = root.join(rel);
        if !dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let mut html_files: Vec<PathBuf> = fs::read_dir(&p)
                .ok()
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .filter(|fp| {
                            fp.is_file()
                                && fp
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .is_some_and(|e| e.eq_ignore_ascii_case("html"))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if html_files.is_empty() {
                continue;
            }
            // Sort numerically: message_1.html, message_2.html, ..., message_10.html
            html_files.sort_by_key(|fp| {
                let stem = fp.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let num = stem
                    .rsplit('_')
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0);
                (num, stem.to_string())
            });
            let folder_key = format!(
                "{cat}/{}",
                p.file_name().and_then(|s| s.to_str()).unwrap_or("unknown")
            );
            jobs.push(ThreadJob {
                folder_key,
                category: cat.to_string(),
                html_files,
            });
        }
    }
    jobs
}

fn resolve_dm_media(root: &Path, html_dir: &Path, base_href: &str, raw: &str) -> String {
    let cleaned = raw.trim();
    if cleaned.is_empty()
        || cleaned.starts_with("http://")
        || cleaned.starts_with("https://")
        || cleaned.starts_with("data:")
    {
        return String::new();
    }
    let p1 = root.join(cleaned);
    if p1.is_file() {
        return cleaned.to_string();
    }
    let p2 = html_dir.join(base_href).join(cleaned);
    if p2.is_file()
        && let Ok(canon) = fs::canonicalize(&p2)
        && let Ok(rc) = fs::canonicalize(root)
        && let Ok(rel) = canon.strip_prefix(&rc)
    {
        return rel.to_string_lossy().to_string();
    }
    String::new()
}

fn parse_single_message_card(
    card: &str,
    root: &Path,
    html_dir: &Path,
    base_href: &str,
    owner_aliases: &HashSet<String>,
    seq: i32,
) -> Option<ParsedMessage> {
    let sender = extract_h2(card);
    // Skip Meta group metadata header cards (Participants list, Group photo, Group Invite Link)
    if sender.starts_with("Participants:")
        || sender == "Group photo"
        || sender.starts_with("Group Invite Link:")
    {
        return None;
    }
    let date_str = extract_footer_date(card);
    let (ts_sec, day_int, hour_of_day, dow) = parse_meta_date(&date_str).unwrap_or((0, 0, 0, 0));

    let body = card
        .find("<div class=\"_3-95 _a6-p\">")
        .map(|i| {
            let start = i + "<div class=\"_3-95 _a6-p\">".len();
            let end = card[start..]
                .rfind("<div class=\"_3-94 _a6-o\">")
                .map(|j| start + j)
                .unwrap_or(card.len());
            &card[start..end]
        })
        .unwrap_or("");

    // Extract reactions `<ul class="_a6-q"><li><span>EMOJI</span></li></ul>`
    let mut reactions_vec = Vec::new();
    let mut body_no_rx = body;
    if let Some(ul_pos) = body.find("<ul class=\"_a6-q\">") {
        let end_ul = body[ul_pos..].find("</ul>").map(|x| ul_pos + x + 5).unwrap_or(body.len());
        for li in body[ul_pos..end_ul].split("<li>").skip(1) {
            let r = strip_tags_compact(li.split("</li>").next().unwrap_or(""));
            if !r.is_empty() {
                reactions_vec.push(r);
            }
        }
        body_no_rx = &body[..ul_pos];
    }
    let reactions = reactions_vec.join("|");

    // Extract media references
    let mut media_rel = String::new();
    let mut media_tag_kind = "";
    for (tag, k) in [("<audio", "audio"), ("<video", "video"), ("<img", "photo")] {
        if let Some(tp) = body_no_rx.find(tag) {
            let end_sl = body_no_rx.floor_char_boundary(body_no_rx.len().min(tp + 500));
            let slice = &body_no_rx[tp..end_sl];
            for attr in ["src", "href"] {
                if let Some(v) = extract_attr_values(slice, attr).into_iter().next() {
                    let r = resolve_dm_media(root, html_dir, base_href, &v);
                    if !r.is_empty() {
                        media_rel = r;
                        media_tag_kind = k;
                        break;
                    }
                }
            }
            if !media_rel.is_empty() {
                break;
            }
        }
    }
    if media_rel.is_empty() {
        for href in extract_attr_values(body_no_rx, "href") {
            if href.contains("/files/") || href.contains("/photos/") || href.contains("/videos/") || href.contains("/audio/") {
                let r = resolve_dm_media(root, html_dir, base_href, &href);
                if !r.is_empty() {
                    media_rel = r;
                    media_tag_kind = if href.contains("/files/") {
                        "file"
                    } else if href.contains("/audio/") {
                        "audio"
                    } else if href.contains("/videos/") {
                        "video"
                    } else {
                        "photo"
                    };
                    break;
                }
            }
        }
    }

    // Refine gif/sticker kind
    if media_tag_kind == "photo" {
        if media_rel.contains("stickers_used") {
            media_tag_kind = "sticker";
        } else if media_rel.contains("/gifs/") || media_rel.ends_with(".gif") {
            media_tag_kind = "gif";
        }
    }

    // Extract external share URL (Instagram Reel/Post/Story share card!)
    let mut share_url = String::new();
    let mut share_title = String::new();
    let mut share_owner = String::new();
    let mut http_links = Vec::new();
    for href in extract_attr_values(body_no_rx, "href") {
        if href.starts_with("http://") || href.starts_with("https://") {
            http_links.push(href);
        }
    }
    if let Some(first_url) = http_links.first() {
        share_url = first_url.clone();
        // Parse divs inside the share block: `<div><div>title</div><div>owner</div><div><a>url</a></div></div>`
        let url_needle = &share_url[..share_url.floor_char_boundary(share_url.len().min(30))];
        let url_pos = body_no_rx.find(url_needle).unwrap_or(0);
        if url_pos > 0 {
            let prefix = &body_no_rx[..url_pos];
            // grab last 2 non-empty div texts before the URL
            let mut segs: Vec<String> = Vec::new();
            for chunk in prefix.split("<div>").skip(1) {
                let clean = strip_tags_compact(chunk.split("</div>").next().unwrap_or(""));
                if !clean.is_empty() && clean != "Click for audio" && clean != "Click for video:" {
                    segs.push(clean);
                }
            }
            if segs.len() >= 2 {
                share_owner = segs[segs.len() - 1].clone();
                share_title = segs[segs.len() - 2].clone();
            } else if segs.len() == 1 {
                share_title = segs[0].clone();
            }
        }
    }

    // Extract main text (excluding Click for video/audio, share URL echoes, and reactions)
    let mut text = String::new();
    // Standard Meta message body has top-level `<div><div></div><div>MESSAGE_TEXT</div><div>SHARE</div>...</div>`
    let cleaned_body = strip_tags(body_no_rx);
    let mut lines: Vec<String> = Vec::new();
    for line in cleaned_body.lines() {
        let l = line.trim();
        if l.is_empty()
            || l == "Click for audio"
            || l == "Click for video:"
            || l.starts_with("http://")
            || l.starts_with("https://")
            || l == share_url
        {
            continue;
        }
        lines.push(l.to_string());
    }
    // Better extraction: walk the inner `<div>` slots of the first wrapper `<div>`
    if let Some(wrap_start) = body_no_rx.find("<div><div></div><div>") {
        let after = &body_no_rx[wrap_start + "<div><div></div><div>".len()..];
        if let Some(end_div) = after.find("</div>") {
            let cand = strip_tags(&after[..end_div]);
            let ct = cand.trim();
            if !ct.is_empty() && ct != "Click for audio" && ct != "Click for video:" {
                text = decode_entities(ct);
            }
        }
    } else if !lines.is_empty() {
        text = lines.join("\n");
    }

    // Detect call / system pills
    let tl = text.to_ascii_lowercase();
    let mut call_info = String::new();
    let is_call = tl.contains("started a video chat")
        || tl.contains("started an audio call")
        || tl.contains("you missed a video chat")
        || tl.contains("you missed an audio call")
        || tl.contains("video chat ended")
        || tl.contains("audio call ended");
    if is_call {
        call_info = text.clone();
    }

    let is_system = tl.starts_with("liked a message")
        || tl.contains("reacted ") && tl.contains("to your message")
        || tl.contains("named the group")
        || tl.contains("added ") && tl.contains(" to the group")
        || tl.contains("removed ") && tl.contains(" from the group")
        || tl.contains("left the group")
        || tl.contains("changed the theme");

    let msg_kind = if is_call {
        "call"
    } else if !media_tag_kind.is_empty() {
        media_tag_kind
    } else if !share_url.is_empty() {
        "share"
    } else if is_system {
        "system"
    } else {
        "text"
    };

    // Don't duplicate share_title inside text if it's purely the share card echo
    if msg_kind == "share" && text == share_title && !share_title.is_empty() {
        text.clear();
    }

    if sender.is_empty() && text.is_empty() && media_rel.is_empty() && share_url.is_empty() {
        return None;
    }

    let is_me = owner_aliases.contains(&sender.to_lowercase());
    Some(ParsedMessage {
        sender,
        is_me,
        text,
        msg_kind,
        media_rel,
        share_title,
        share_owner,
        share_url,
        reactions,
        call_info,
        ts_sec,
        day_int,
        hour_of_day,
        dow,
        seq_in_file: seq,
    })
}

pub fn parse_and_insert_messages<F>(
    conn: &mut Connection,
    root: &Path,
    owner_aliases: &HashSet<String>,
    mut on_progress: F,
) -> Result<(usize, usize)>
where
    F: FnMut(usize, usize, &str),
{
    let jobs = collect_thread_jobs(root);
    let total_jobs = jobs.len();
    on_progress(0, total_jobs, "Scanning message threads...");

    // Parse in bounded chunks so peak RAM stays tiny even on 10-year multi-GB archives!
    let chunk_size = 40;
    let mut total_threads = 0usize;
    let mut total_messages = 0usize;

    for (chunk_idx, chunk) in jobs.chunks(chunk_size).enumerate() {
        let parsed_chunk: Vec<ParsedThread> = chunk
            .par_iter()
            .map(|job| {
                let mut title = String::new();
                let mut participants_set: BTreeMap<String, ()> = BTreeMap::new();
                let mut files_meta = Vec::new();
                let mut messages = Vec::new();

                for fp in &job.html_files {
                    let Ok(html) = fs::read_to_string(fp) else {
                        continue;
                    };
                    if title.is_empty() {
                        title = extract_h1(&html);
                    }
                    let base = extract_base_href(&html);
                    let html_dir = fp.parent().unwrap_or(root);
                    let rel_path = fp
                        .strip_prefix(root)
                        .map(|r| r.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let meta = fs::metadata(fp).ok();
                    let sz = meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);
                    let mt = meta
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);

                    let cards = split_message_cards(&html);
                    let mut file_cnt = 0usize;
                    for (seq, card) in cards.into_iter().enumerate() {
                        if let Some(m) = parse_single_message_card(
                            card,
                            root,
                            html_dir,
                            &base,
                            owner_aliases,
                            seq as i32,
                        ) {
                            if !m.sender.is_empty() {
                                participants_set.insert(m.sender.clone(), ());
                            }
                            messages.push(m);
                            file_cnt += 1;
                        }
                    }
                    files_meta.push((rel_path, sz, mt, file_cnt));
                }

                if title.is_empty() {
                    title = job
                        .folder_key
                        .split('/')
                        .nth(1)
                        .unwrap_or("Conversation")
                        .to_string();
                }
                let participants: Vec<String> = participants_set.into_keys().collect();
                ParsedThread {
                    folder_key: job.folder_key.clone(),
                    category: job.category.clone(),
                    title,
                    participants,
                    files: files_meta,
                    messages,
                }
            })
            .collect();

        let tx = conn.transaction()?;
        {
            let mut thread_stmt = tx.prepare(
                "INSERT INTO threads(
                    folder_key, category, title, title_norm, is_group, participants_json,
                    message_count, media_count, audio_count, link_count,
                    first_ts, last_ts, first_day, last_day, last_preview, last_sender
                ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            )?;
            let mut msg_stmt = tx.prepare(
                "INSERT INTO messages(
                    thread_id, sender, is_me, text, msg_kind, media_path, media_id,
                    share_title, share_owner, share_url, reactions, call_info,
                    ts_sec, day_int, hour_of_day, dow, seq_in_file
                ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            )?;
            let mut media_stmt = tx.prepare(
                "INSERT INTO media(
                    rel_path, basename, source_cat, media_kind, mime, size_bytes, ts_sec, day_int,
                    is_linked, is_extless, title, source_file
                ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1,?9,?10,?11)
                ON CONFLICT(rel_path) DO UPDATE SET is_linked = 1",
            )?;
            let mut file_stmt = tx.prepare(
                "INSERT OR REPLACE INTO indexed_files(rel_path, size_bytes, mtime_sec, category, record_count)
                 VALUES(?1,?2,?3,'messages',?4)",
            )?;

            for pt in parsed_chunk {
                if pt.messages.is_empty() {
                    continue;
                }
                let msg_count = pt.messages.len() as i64;
                let mut media_count = 0i64;
                let mut audio_count = 0i64;
                let mut link_count = 0i64;
                let mut first_ts = i64::MAX;
                let mut last_ts = 0i64;
                let mut first_day = i32::MAX;
                let mut last_day = 0i32;
                let mut last_preview = String::new();
                let mut last_sender = String::new();

                for m in &pt.messages {
                    if matches!(m.msg_kind, "photo" | "video" | "gif" | "sticker") {
                        media_count += 1;
                    } else if m.msg_kind == "audio" {
                        audio_count += 1;
                    } else if m.msg_kind == "share" {
                        link_count += 1;
                    }
                    if m.ts_sec > 0 && m.ts_sec < first_ts {
                        first_ts = m.ts_sec;
                        first_day = m.day_int;
                    }
                    if m.ts_sec >= last_ts {
                        last_ts = m.ts_sec;
                        last_day = m.day_int;
                        last_sender = m.sender.clone();
                        last_preview = if !m.text.is_empty() {
                            m.text.chars().take(120).collect()
                        } else if !m.share_title.is_empty() {
                            format!("↗ {}", m.share_title.chars().take(90).collect::<String>())
                        } else {
                            format!("[{}]", m.msg_kind)
                        };
                    }
                }
                if first_ts == i64::MAX {
                    first_ts = 0;
                    first_day = 0;
                }
                let is_group = pt.participants.len() > 2;
                let pjson = serde_json::to_string(&pt.participants).unwrap_or_else(|_| "[]".into());
                thread_stmt.execute(params![
                    pt.folder_key,
                    pt.category,
                    pt.title,
                    pt.title.to_lowercase(),
                    if is_group { 1 } else { 0 },
                    pjson,
                    msg_count,
                    media_count,
                    audio_count,
                    link_count,
                    first_ts,
                    last_ts,
                    first_day,
                    last_day,
                    last_preview,
                    last_sender,
                ])?;
                let thread_id = tx.last_insert_rowid();

                for m in pt.messages {
                    let mut media_id: Option<i64> = None;
                    if !m.media_rel.is_empty() {
                        let abs = root.join(&m.media_rel);
                        if abs.is_file() {
                            let (mut mk, mut mime) = sniff_media_magic(&abs);
                            let sc = match m.msg_kind {
                                "audio" => "dm_audio",
                                "video" => "dm_video",
                                "gif" => "dm_gif",
                                "sticker" => "sticker",
                                "file" => "dm_file",
                                _ => "dm_photo",
                            };
                            // Instagram DM voice notes use .mp4 containers (audio-only AAC/MP4);
                            // classify them as audio so they never pollute Videos or Reels!
                            if sc == "dm_audio" && mk == "video" {
                                mk = "audio";
                                mime = "audio/mp4";
                            }
                            let sz = fs::metadata(&abs).map(|md| md.len() as i64).unwrap_or(0);
                            let bn = Path::new(&m.media_rel)
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let is_extless = Path::new(&m.media_rel).extension().is_none();
                            let _ = media_stmt.execute(params![
                                m.media_rel,
                                bn,
                                sc,
                                mk,
                                mime,
                                sz,
                                m.ts_sec,
                                m.day_int,
                                if is_extless { 1 } else { 0 },
                                pt.title,
                                pt.folder_key,
                            ]);
                            media_id = tx
                                .query_row(
                                    "SELECT id FROM media WHERE rel_path = ?1",
                                    params![m.media_rel],
                                    |r| r.get(0),
                                )
                                .ok();
                        }
                    }

                    msg_stmt.execute(params![
                        thread_id,
                        m.sender,
                        if m.is_me { 1 } else { 0 },
                        m.text,
                        m.msg_kind,
                        m.media_rel,
                        media_id,
                        m.share_title,
                        m.share_owner,
                        m.share_url,
                        m.reactions,
                        m.call_info,
                        m.ts_sec,
                        m.day_int,
                        m.hour_of_day,
                        m.dow,
                        m.seq_in_file,
                    ])?;
                    total_messages += 1;
                }

                for (rel_p, sz, mt, fcnt) in pt.files {
                    let _ = file_stmt.execute(params![rel_p, sz, mt, fcnt as i64]);
                }
                total_threads += 1;
            }
        }
        tx.commit()?;

        let done = ((chunk_idx + 1) * chunk_size).min(total_jobs);
        on_progress(
            done,
            total_jobs,
            &format!("Indexed {total_threads} threads ({total_messages} messages)"),
        );
    }

    Ok((total_threads, total_messages))
}
