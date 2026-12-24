use crate::db::get_meta;
use crate::models::*;
use anyhow::Result;
use rusqlite::{Connection, params, params_from_iter};
use std::collections::HashMap;
use std::path::Path;

fn resolve_abs(archive_root: &str, rel_or_abs: &str) -> String {
    if rel_or_abs.is_empty() {
        return String::new();
    }
    let p = Path::new(rel_or_abs);
    if p.is_absolute() {
        rel_or_abs.to_string()
    } else {
        Path::new(archive_root)
            .join(rel_or_abs)
            .to_string_lossy()
            .to_string()
    }
}

pub fn load_archive_meta(conn: &Connection) -> ArchiveMeta {
    let aliases_json = get_meta(conn, "owner_aliases_json").unwrap_or_default();
    let owner_aliases = serde_json::from_str(&aliases_json).unwrap_or_default();
    ArchiveMeta {
        archive_root: get_meta(conn, "archive_root").unwrap_or_default(),
        export_format: get_meta(conn, "export_format").unwrap_or_else(|| "html".into()),
        owner_username: get_meta(conn, "owner_username").unwrap_or_default(),
        owner_name: get_meta(conn, "owner_name").unwrap_or_default(),
        owner_bio: get_meta(conn, "owner_bio").unwrap_or_default(),
        owner_bio_link: get_meta(conn, "owner_bio_link").unwrap_or_default(),
        owner_gender: get_meta(conn, "owner_gender").unwrap_or_default(),
        owner_dob: get_meta(conn, "owner_dob").unwrap_or_default(),
        owner_private: get_meta(conn, "owner_private")
            .map(|s| s.eq_ignore_ascii_case("true") || s == "1")
            .unwrap_or(false),
        owner_profile_photo: get_meta(conn, "owner_profile_photo").unwrap_or_default(),
        owner_aliases,
        first_day_int: get_meta(conn, "first_day_int")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        last_day_int: get_meta(conn, "last_day_int")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        last_indexed_at: get_meta(conn, "last_indexed_at")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        total_parse_ms: get_meta(conn, "total_parse_ms")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        files_indexed: get_meta(conn, "files_indexed")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        files_skipped: get_meta(conn, "files_skipped")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
    }
}

fn scalar_i64(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap_or(0)
}

pub fn load_archive_counts(conn: &Connection) -> ArchiveCounts {
    ArchiveCounts {
        messages: scalar_i64(conn, "SELECT COUNT(*) FROM messages"),
        threads: scalar_i64(conn, "SELECT COUNT(*) FROM threads"),
        stories: scalar_i64(conn, "SELECT COUNT(*) FROM stories"),
        posts: scalar_i64(conn, "SELECT COUNT(*) FROM posts WHERE post_kind='post'"),
        archived_posts: scalar_i64(conn, "SELECT COUNT(*) FROM posts WHERE post_kind='archived_post' OR is_archived=1"),
        other_content: scalar_i64(conn, "SELECT COUNT(*) FROM posts WHERE post_kind='other_content'"),
        reposts: scalar_i64(conn, "SELECT COUNT(*) FROM posts WHERE post_kind='repost'"),
        media_total: scalar_i64(conn, "SELECT COUNT(*) FROM media"),
        media_bytes: scalar_i64(conn, "SELECT COALESCE(SUM(size_bytes),0) FROM media"),
        media_unlinked: scalar_i64(conn, "SELECT COUNT(*) FROM media WHERE is_linked=0"),
        media_extless: scalar_i64(conn, "SELECT COUNT(*) FROM media WHERE is_extless=1"),
        comments: scalar_i64(conn, "SELECT COUNT(*) FROM activity WHERE kind IN ('comment_post','comment_reel','liked_comment','hype')"),
        saved: scalar_i64(conn, "SELECT COUNT(*) FROM activity WHERE kind IN ('saved_post','saved_collection','saved_music')"),
        story_likes: scalar_i64(conn, "SELECT COUNT(*) FROM activity WHERE kind='story_like'"),
        story_views: scalar_i64(conn, "SELECT COUNT(*) FROM activity WHERE kind='story_view'"),
        story_interactions: scalar_i64(conn, "SELECT COUNT(*) FROM activity WHERE kind IN ('poll','question','quiz','countdown','emoji_slider','emoji_story_reaction','avatar_story_reaction','story_sticker_reaction','question_media','question_music')"),
        followers: scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='follower'"),
        following: scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='following'"),
        profile_changes: scalar_i64(conn, "SELECT COUNT(*) FROM profile_changes"),
        logins: scalar_i64(conn, "SELECT COUNT(*) FROM activity WHERE kind IN ('login','logout')"),
        searches: scalar_i64(conn, "SELECT COUNT(*) FROM activity WHERE kind IN ('search_profile','search_word','search_recent')"),
        active_days: scalar_i64(conn, "SELECT COUNT(*) FROM daily_stats WHERE total_events > 0"),
        bookmarks: scalar_i64(conn, "SELECT COUNT(*) FROM bookmarks"),
    }
}

pub fn load_profile_changes(conn: &Connection) -> Vec<ProfileChange> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, field, old_val, new_val, ts_sec, day_int
         FROM profile_changes ORDER BY ts_sec DESC, id DESC",
    ) else {
        return Vec::new();
    };
    stmt.query_map([], |r| {
        Ok(ProfileChange {
            id: r.get(0)?,
            field: r.get(1)?,
            old_val: r.get(2)?,
            new_val: r.get(3)?,
            ts_sec: r.get(4)?,
            day_int: r.get(5)?,
        })
    })
    .map(|it| it.flatten().collect())
    .unwrap_or_default()
}

pub fn reconstruct_profile(conn: &Connection, as_of_day: Option<i32>) -> ProfileSnapshot {
    let meta = load_archive_meta(conn);
    let mut username = meta.owner_username;
    let mut name = meta.owner_name;
    let mut bio = meta.owner_bio;
    let mut bio_link = meta.owner_bio_link;
    let mut changes_on_day = Vec::new();

    if let Some(day) = as_of_day {
        // Roll back any profile change that occurred strictly AFTER `day`.
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, field, old_val, new_val, ts_sec, day_int
             FROM profile_changes WHERE day_int > ?1 ORDER BY ts_sec DESC, id DESC",
        ) && let Ok(rows) = stmt.query_map(params![day], |r| {
            Ok(ProfileChange {
                id: r.get(0)?,
                field: r.get(1)?,
                old_val: r.get(2)?,
                new_val: r.get(3)?,
                ts_sec: r.get(4)?,
                day_int: r.get(5)?,
            })
        }) {
            for ch in rows.flatten() {
                let fl = ch.field.to_lowercase();
                if fl.contains("username") {
                    if !ch.old_val.is_empty() {
                        username = ch.old_val;
                    }
                } else if fl.contains("profile name") || fl == "name" {
                    name = ch.old_val;
                } else if fl.contains("bio text") || fl == "bio" {
                    bio = ch.old_val;
                } else if fl.contains("bio link") || fl.contains("link") {
                    bio_link = ch.old_val;
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, field, old_val, new_val, ts_sec, day_int
             FROM profile_changes WHERE day_int = ?1 ORDER BY ts_sec ASC, id ASC",
        ) && let Ok(rows) = stmt.query_map(params![day], |r| {
            Ok(ProfileChange {
                id: r.get(0)?,
                field: r.get(1)?,
                old_val: r.get(2)?,
                new_val: r.get(3)?,
                ts_sec: r.get(4)?,
                day_int: r.get(5)?,
            })
        }) {
            changes_on_day = rows.flatten().collect();
        }
    }

    let (posts_count, archived_count, followers_count, following_count, stories_count) =
        if let Some(day) = as_of_day {
            (
                conn.query_row(
                    "SELECT COUNT(*) FROM posts WHERE post_kind IN ('post','other_content') AND day_int > 0 AND day_int <= ?1",
                    params![day], |r| r.get(0)
                ).unwrap_or(0),
                conn.query_row(
                    "SELECT COUNT(*) FROM posts WHERE (post_kind='archived_post' OR is_archived=1) AND day_int > 0 AND day_int <= ?1",
                    params![day], |r| r.get(0)
                ).unwrap_or(0),
                conn.query_row(
                    "SELECT COUNT(*) FROM connections WHERE list_kind='follower' AND (day_int=0 OR day_int <= ?1)",
                    params![day], |r| r.get(0)
                ).unwrap_or(0),
                conn.query_row(
                    "SELECT COUNT(*) FROM connections WHERE list_kind='following' AND (day_int=0 OR day_int <= ?1)",
                    params![day], |r| r.get(0)
                ).unwrap_or(0),
                conn.query_row(
                    "SELECT COUNT(*) FROM stories WHERE day_int > 0 AND day_int <= ?1",
                    params![day], |r| r.get(0)
                ).unwrap_or(0),
            )
        } else {
            (
                scalar_i64(conn, "SELECT COUNT(*) FROM posts WHERE post_kind IN ('post','other_content')"),
                scalar_i64(conn, "SELECT COUNT(*) FROM posts WHERE post_kind='archived_post' OR is_archived=1"),
                scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='follower'"),
                scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='following'"),
                scalar_i64(conn, "SELECT COUNT(*) FROM stories"),
            )
        };

    let profile_photo_abs = if meta.owner_profile_photo.is_empty() {
        None
    } else {
        let abs = resolve_abs(&meta.archive_root, &meta.owner_profile_photo);
        if Path::new(&abs).exists() {
            Some(abs)
        } else {
            None
        }
    };

    ProfileSnapshot {
        as_of_day,
        username,
        name,
        bio,
        bio_link,
        profile_photo_abs,
        is_private: meta.owner_private,
        posts_count,
        archived_count,
        followers_count,
        following_count,
        stories_count,
        changes_on_day,
    }
}

pub fn load_daily_stats(conn: &Connection) -> Vec<DayStats> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT day_int, msgs_sent, msgs_recv, active_threads, stories, posts, archived_posts,
                comments, saved, story_likes, story_views, story_interactions, logins, searches,
                profile_changes, media_files, total_events
         FROM daily_stats WHERE day_int >= 20100101 AND day_int <= 20350101
         ORDER BY day_int ASC",
    ) else {
        return Vec::new();
    };
    stmt.query_map([], map_day_stats)
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
}

pub fn get_day_stats(conn: &Connection, day_int: i32) -> DayStats {
    conn.query_row(
        "SELECT day_int, msgs_sent, msgs_recv, active_threads, stories, posts, archived_posts,
                comments, saved, story_likes, story_views, story_interactions, logins, searches,
                profile_changes, media_files, total_events
         FROM daily_stats WHERE day_int = ?1",
        params![day_int],
        map_day_stats,
    )
    .unwrap_or(DayStats {
        day_int,
        ..Default::default()
    })
}

fn map_day_stats(r: &rusqlite::Row<'_>) -> rusqlite::Result<DayStats> {
    Ok(DayStats {
        day_int: r.get(0)?,
        msgs_sent: r.get(1)?,
        msgs_recv: r.get(2)?,
        active_threads: r.get(3)?,
        stories: r.get(4)?,
        posts: r.get(5)?,
        archived_posts: r.get(6)?,
        comments: r.get(7)?,
        saved: r.get(8)?,
        story_likes: r.get(9)?,
        story_views: r.get(10)?,
        story_interactions: r.get(11)?,
        logins: r.get(12)?,
        searches: r.get(13)?,
        profile_changes: r.get(14)?,
        media_files: r.get(15)?,
        total_events: r.get(16)?,
    })
}

pub fn adjacent_active_day(conn: &Connection, day_int: i32, forward: bool) -> Option<i32> {
    if forward {
        conn.query_row(
            "SELECT day_int FROM daily_stats WHERE day_int > ?1 AND total_events > 0 ORDER BY day_int ASC LIMIT 1",
            params![day_int],
            |r| r.get(0),
        )
        .ok()
    } else {
        conn.query_row(
            "SELECT day_int FROM daily_stats WHERE day_int < ?1 AND total_events > 0 ORDER BY day_int DESC LIMIT 1",
            params![day_int],
            |r| r.get(0),
        )
        .ok()
    }
}

pub fn random_active_day(conn: &Connection, min_events: i64) -> Option<i32> {
    conn.query_row(
        "SELECT day_int FROM daily_stats WHERE total_events >= ?1 ORDER BY RANDOM() LIMIT 1",
        params![min_events],
        |r| r.get(0),
    )
    .ok()
    .or_else(|| {
        conn.query_row(
            "SELECT day_int FROM daily_stats WHERE total_events > 0 ORDER BY RANDOM() LIMIT 1",
            [],
            |r| r.get(0),
        )
        .ok()
    })
}

pub fn load_same_month_day_other_years(conn: &Connection, day_int: i32) -> Vec<(i32, DayStats)> {
    let md = day_int % 10000;
    let Ok(mut stmt) = conn.prepare(
        "SELECT day_int, msgs_sent, msgs_recv, active_threads, stories, posts, archived_posts,
                comments, saved, story_likes, story_views, story_interactions, logins, searches,
                profile_changes, media_files, total_events
         FROM daily_stats WHERE (day_int % 10000) = ?1 AND day_int != ?2 AND total_events > 0
         ORDER BY day_int DESC",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![md, day_int], |r| {
        let ds = map_day_stats(r)?;
        Ok((ds.day_int / 10000, ds))
    })
    .map(|it| it.flatten().collect())
    .unwrap_or_default()
}

pub fn load_stories(
    conn: &Connection,
    archive_root: &str,
    exact_day: Option<i32>,
    up_to_day: Option<i32>,
    year_filter: Option<i32>,
    limit: i64,
    offset: i64,
) -> Vec<StoryItem> {
    let mut conds = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(d) = exact_day {
        conds.push("s.day_int = ?");
        vals.push(d.into());
    } else if let Some(d) = up_to_day {
        conds.push("s.day_int > 0 AND s.day_int <= ?");
        vals.push(d.into());
    }
    if let Some(y) = year_filter {
        conds.push("s.day_int >= ? AND s.day_int <= ?");
        vals.push((y * 10000 + 101).into());
        vals.push((y * 10000 + 1231).into());
    }
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let sql = format!(
        "SELECT s.id, s.media_id, s.media_rel_path, s.media_kind, s.title, s.caption,
                s.device_id, s.camera_pos, s.source_type, s.music_genre, s.reactions_count,
                s.ts_sec, s.day_int, s.hour_of_day,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM stories s
         LEFT JOIN bookmarks b ON b.entity_type='story' AND b.entity_id=s.id
         {where_sql}
         ORDER BY s.ts_sec DESC, s.id DESC
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    stmt.query_map(params_from_iter(vals), |r| {
        let rel: String = r.get(2)?;
        Ok(StoryItem {
            id: r.get(0)?,
            media_id: r.get(1)?,
            abs_path: resolve_abs(archive_root, &rel),
            media_kind: r.get(3)?,
            title: r.get(4)?,
            caption: r.get(5)?,
            device_id: r.get(6)?,
            camera_pos: r.get(7)?,
            source_type: r.get(8)?,
            music_genre: r.get(9)?,
            reactions_count: r.get(10)?,
            ts_sec: r.get(11)?,
            day_int: r.get(12)?,
            hour_of_day: r.get(13)?,
            is_bookmarked: r.get::<_, i64>(14)? != 0,
        })
    })
    .map(|it| it.flatten().collect())
    .unwrap_or_default()
}

pub fn load_story_years(conn: &Connection) -> Vec<(i32, i64)> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT day_int / 10000 AS yr, COUNT(*) FROM stories WHERE day_int > 20100000
         GROUP BY yr ORDER BY yr DESC",
    ) else {
        return Vec::new();
    };
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
}

pub fn load_posts(
    conn: &Connection,
    archive_root: &str,
    kinds: &[&str],
    exact_day: Option<i32>,
    up_to_day: Option<i32>,
    limit: i64,
    offset: i64,
) -> Vec<PostItem> {
    let mut conds = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if !kinds.is_empty() {
        let ph = vec!["?"; kinds.len()].join(",");
        conds.push(format!("p.post_kind IN ({ph})"));
        for k in kinds {
            vals.push((*k).to_string().into());
        }
    }
    if let Some(d) = exact_day {
        conds.push("p.day_int = ?".to_string());
        vals.push(d.into());
    } else if let Some(d) = up_to_day {
        conds.push("p.day_int > 0 AND p.day_int <= ?".to_string());
        vals.push(d.into());
    }
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let sql = format!(
        "SELECT p.id, p.post_kind, p.title, p.caption, p.url, p.owner_username, p.owner_name,
                p.hashtags, p.primary_media_id, p.media_paths, p.subtitles_path, p.place,
                p.latitude, p.longitude, p.is_archived, p.is_draft, p.is_published,
                p.ts_sec, p.day_int, m.media_kind,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM posts p
         LEFT JOIN media m ON m.id = p.primary_media_id
         LEFT JOIN bookmarks b ON b.entity_type='post' AND b.entity_id=p.id
         {where_sql}
         ORDER BY p.ts_sec DESC, p.id DESC
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    stmt.query_map(params_from_iter(vals), |r| {
        let raw_paths: String = r.get(9)?;
        let media_paths: Vec<String> = raw_paths
            .split('\n')
            .filter(|s| !s.is_empty())
            .map(|s| resolve_abs(archive_root, s))
            .collect();
        let primary_media_path = media_paths.first().cloned();
        let sub_rel: String = r.get(10)?;
        Ok(PostItem {
            id: r.get(0)?,
            post_kind: r.get(1)?,
            title: r.get(2)?,
            caption: r.get(3)?,
            url: r.get(4)?,
            owner_username: r.get(5)?,
            owner_name: r.get(6)?,
            hashtags: r.get(7)?,
            primary_media_id: r.get(8)?,
            primary_media_path,
            primary_media_kind: r.get(19)?,
            media_paths,
            subtitles_path: resolve_abs(archive_root, &sub_rel),
            place: r.get(11)?,
            latitude: r.get(12)?,
            longitude: r.get(13)?,
            is_archived: r.get::<_, i64>(14)? != 0,
            is_draft: r.get::<_, i64>(15)? != 0,
            is_published: r.get::<_, i64>(16)? != 0,
            ts_sec: r.get(17)?,
            day_int: r.get(18)?,
            is_bookmarked: r.get::<_, i64>(20)? != 0,
        })
    })
    .map(|it| it.flatten().collect())
    .unwrap_or_default()
}

pub fn load_media_page(
    conn: &Connection,
    archive_root: &str,
    filter: MediaFilter,
    search: &str,
    exact_day: Option<i32>,
    up_to_day: Option<i32>,
    year_filter: Option<i32>,
    limit: i64,
    offset: i64,
) -> (Vec<MediaItem>, i64) {
    let mut conds: Vec<String> = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();

    match filter {
        MediaFilter::All => {}
        MediaFilter::Posts => conds.push("m.source_cat IN ('post','other_content','profile_photo','instant')".into()),
        MediaFilter::Stories => conds.push("m.source_cat='story'".into()),
        MediaFilter::Archived => conds.push("(m.source_cat='archived_post' OR m.is_archived=1)".into()),
        MediaFilter::DmPhotos => conds.push("m.source_cat IN ('dm_photo','dm_gif','sticker')".into()),
        MediaFilter::DmVideos => conds.push("m.source_cat='dm_video'".into()),
        MediaFilter::DmAudio => conds.push("m.source_cat='dm_audio'".into()),
        MediaFilter::VaultUnlinked => conds.push("m.is_linked=0".into()),
        MediaFilter::Extless => conds.push("m.is_extless=1".into()),
        MediaFilter::ImagesOnly => conds.push("m.media_kind IN ('image','gif')".into()),
        MediaFilter::VideosOnly => conds.push("m.media_kind='video'".into()),
        MediaFilter::Bookmarked => conds.push("b.id IS NOT NULL".into()),
    }

    if let Some(d) = exact_day {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else if let Some(d) = up_to_day {
        conds.push("m.day_int > 0 AND m.day_int <= ?".into());
        vals.push(d.into());
    }
    if let Some(y) = year_filter {
        conds.push("m.day_int >= ? AND m.day_int <= ?".into());
        vals.push((y * 10000 + 101).into());
        vals.push((y * 10000 + 1231).into());
    }
    let q = search.trim();
    if !q.is_empty() {
        let like = format!("%{q}%");
        conds.push("(m.basename LIKE ? OR m.rel_path LIKE ? OR m.caption LIKE ? OR m.title LIKE ?)".into());
        for _ in 0..4 {
            vals.push(like.clone().into());
        }
    }

    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let count_sql = format!(
        "SELECT COUNT(*) FROM media m LEFT JOIN bookmarks b ON b.entity_type='media' AND b.entity_id=m.id {where_sql}"
    );
    let total = conn
        .query_row(&count_sql, params_from_iter(vals.clone()), |r| r.get(0))
        .unwrap_or(0);

    let order_sql = if matches!(filter, MediaFilter::All) {
        "m.is_linked DESC, m.ts_sec DESC, m.id DESC"
    } else {
        "m.ts_sec DESC, m.id DESC"
    };
    let sql = format!(
        "SELECT m.id, m.rel_path, m.basename, m.source_cat, m.media_kind, m.mime, m.size_bytes,
                m.width, m.height, m.duration_ms, m.ts_sec, m.day_int, m.is_linked, m.is_extless,
                m.caption, m.title, m.device_id, m.camera_pos, m.latitude, m.longitude,
                m.subtitles_path, m.reactions_count, m.is_archived, m.is_draft,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM media m
         LEFT JOIN bookmarks b ON b.entity_type='media' AND b.entity_id=m.id
         {where_sql}
         ORDER BY {order_sql}
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());

    let items = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(1)?;
                let sub: String = r.get(20)?;
                Ok(MediaItem {
                    id: r.get(0)?,
                    abs_path: resolve_abs(archive_root, &rel),
                    rel_path: rel,
                    basename: r.get(2)?,
                    source_cat: r.get(3)?,
                    media_kind: r.get(4)?,
                    mime: r.get(5)?,
                    size_bytes: r.get(6)?,
                    width: r.get(7)?,
                    height: r.get(8)?,
                    duration_ms: r.get(9)?,
                    ts_sec: r.get(10)?,
                    day_int: r.get(11)?,
                    is_linked: r.get::<_, i64>(12)? != 0,
                    is_extless: r.get::<_, i64>(13)? != 0,
                    caption: r.get(14)?,
                    title: r.get(15)?,
                    device_id: r.get(16)?,
                    camera_pos: r.get(17)?,
                    latitude: r.get(18)?,
                    longitude: r.get(19)?,
                    subtitles_path: resolve_abs(archive_root, &sub),
                    reactions_count: r.get(21)?,
                    is_archived: r.get::<_, i64>(22)? != 0,
                    is_draft: r.get::<_, i64>(23)? != 0,
                    is_bookmarked: r.get::<_, i64>(24)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    (items, total)
}

pub fn load_threads(
    conn: &Connection,
    category: Option<&str>,
    search: &str,
    sort_by_count: bool,
    only_media: bool,
    only_audio: bool,
    only_groups: bool,
    exact_day: Option<i32>,
    up_to_day: Option<i32>,
    limit: i64,
) -> Vec<ThreadSummary> {
    let mut conds: Vec<String> = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();

    if let Some(cat) = category
        && cat != "all"
    {
        conds.push("t.category = ?".into());
        vals.push(cat.to_string().into());
    }
    let q = search.trim().to_lowercase();
    if !q.is_empty() {
        conds.push("(t.title_norm LIKE ? OR t.participants_json LIKE ?)".into());
        let like = format!("%{q}%");
        vals.push(like.clone().into());
        vals.push(like.into());
    }
    if only_media {
        conds.push("t.media_count > 0".into());
    }
    if only_audio {
        conds.push("t.audio_count > 0".into());
    }
    if only_groups {
        conds.push("t.is_group = 1".into());
    }
    if let Some(d) = exact_day {
        conds.push("EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = t.id AND m.day_int = ?)".into());
        vals.push(d.into());
    } else if let Some(d) = up_to_day {
        conds.push("t.first_day > 0 AND t.first_day <= ?".into());
        vals.push(d.into());
    }

    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let order = if sort_by_count {
        "COALESCE(tt.is_pinned,0) DESC, t.message_count DESC, t.last_ts DESC"
    } else {
        "COALESCE(tt.is_pinned,0) DESC, t.last_ts DESC"
    };

    let sql = format!(
        "SELECT t.id, t.folder_key, t.category, t.title, t.is_group, t.participants_json,
                t.message_count, t.media_count, t.audio_count, t.link_count,
                t.first_ts, t.last_ts, t.first_day, t.last_day, t.last_preview, t.last_sender,
                COALESCE(tt.is_pinned, 0)
         FROM threads t
         LEFT JOIN thread_tags tt ON tt.thread_id = t.id
         {where_sql}
         ORDER BY {order}
         LIMIT ?"
    );
    vals.push(limit.into());

    let mut threads: Vec<ThreadSummary> = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let pjson: String = r.get(5)?;
                Ok(ThreadSummary {
                    id: r.get(0)?,
                    folder_key: r.get(1)?,
                    category: r.get(2)?,
                    title: r.get(3)?,
                    is_group: r.get::<_, i64>(4)? != 0,
                    participants: serde_json::from_str(&pjson).unwrap_or_default(),
                    message_count: r.get(6)?,
                    media_count: r.get(7)?,
                    audio_count: r.get(8)?,
                    link_count: r.get(9)?,
                    first_ts: r.get(10)?,
                    last_ts: r.get(11)?,
                    first_day: r.get(12)?,
                    last_day: r.get(13)?,
                    last_preview: r.get(14)?,
                    last_sender: r.get(15)?,
                    is_pinned: r.get::<_, i64>(16)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();

    // In Time Machine mode, rewrite thread preview/count to avoid future spoilers!
    if let Some(d) = exact_day.or(up_to_day) {
        let mut stmt = conn
            .prepare(
                "SELECT text, sender, msg_kind, ts_sec, day_int FROM messages
                 WHERE thread_id = ?1 AND day_int > 0 AND day_int <= ?2
                 ORDER BY ts_sec DESC, id DESC LIMIT 1",
            )
            .ok();
        let mut cnt_stmt = conn
            .prepare(
                "SELECT COUNT(*) FROM messages WHERE thread_id = ?1 AND day_int = ?2",
            )
            .ok();
        for t in &mut threads {
            if let Some(ref mut s) = stmt
                && let Ok((txt, snd, kind, ts, _)) = s.query_row(params![t.id, d], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i32>(4)?,
                    ))
                })
            {
                t.last_ts = ts;
                t.last_sender = snd;
                t.last_preview = if !txt.is_empty() {
                    txt
                } else {
                    format!("[{kind}]")
                };
            }
            if exact_day.is_some()
                && let Some(ref mut cs) = cnt_stmt
                && let Ok(c) = cs.query_row(params![t.id, d], |r| r.get::<_, i64>(0))
            {
                t.message_count = c;
            }
        }
    }
    threads
}

/// Cursor-based O(log N) pagination inside a DM thread (works smoothly on 200K+ message threads!).
/// Returns messages in chronological order (oldest -> newest) for natural chat rendering.
pub fn load_messages_page(
    conn: &Connection,
    archive_root: &str,
    thread_id: i64,
    before_cursor: Option<(i64, i64)>, // (ts_sec, id) load older
    kind_filter: Option<&str>,
    search: &str,
    exact_day: Option<i32>,
    up_to_day: Option<i32>,
    limit: i64,
) -> Vec<MessageRow> {
    let mut conds: Vec<String> = vec!["m.thread_id = ?".into()];
    let mut vals: Vec<rusqlite::types::Value> = vec![thread_id.into()];

    if let Some((bts, bid)) = before_cursor {
        conds.push("(m.ts_sec < ? OR (m.ts_sec = ? AND m.id < ?))".into());
        vals.push(bts.into());
        vals.push(bts.into());
        vals.push(bid.into());
    }
    if let Some(k) = kind_filter
        && k != "all"
    {
        if k == "media" {
            conds.push("m.msg_kind IN ('photo','video','gif','sticker')".into());
        } else {
            conds.push("m.msg_kind = ?".into());
            vals.push(k.to_string().into());
        }
    }
    if let Some(d) = exact_day {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else if let Some(d) = up_to_day {
        conds.push("m.day_int > 0 AND m.day_int <= ?".into());
        vals.push(d.into());
    }
    let q = search.trim();
    if !q.is_empty() {
        let like = format!("%{q}%");
        conds.push("(m.text LIKE ? OR m.share_title LIKE ? OR m.share_owner LIKE ? OR m.sender LIKE ?)".into());
        for _ in 0..4 {
            vals.push(like.clone().into());
        }
    }

    let sql = format!(
        "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.msg_kind,
                m.media_path, m.media_id, m.share_title, m.share_owner, m.share_url,
                m.reactions, m.call_info, m.ts_sec, m.day_int, m.hour_of_day,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM messages m
         JOIN threads t ON t.id = m.thread_id
         LEFT JOIN bookmarks b ON b.entity_type='message' AND b.entity_id=m.id
         WHERE {}
         ORDER BY m.ts_sec DESC, m.id DESC
         LIMIT ?",
        conds.join(" AND ")
    );
    vals.push(limit.into());

    let mut rows: Vec<MessageRow> = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| map_message_row(r, archive_root))
                .ok()
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    rows.reverse();
    rows
}

pub fn load_messages_around_day(
    conn: &Connection,
    archive_root: &str,
    thread_id: i64,
    day_int: i32,
    limit: i64,
) -> Vec<MessageRow> {
    let sql = "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.msg_kind,
                      m.media_path, m.media_id, m.share_title, m.share_owner, m.share_url,
                      m.reactions, m.call_info, m.ts_sec, m.day_int, m.hour_of_day,
                      CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
               FROM messages m
               JOIN threads t ON t.id = m.thread_id
               LEFT JOIN bookmarks b ON b.entity_type='message' AND b.entity_id=m.id
               WHERE m.thread_id = ?1 AND m.day_int > 0 AND m.day_int <= ?2
               ORDER BY m.ts_sec DESC, m.id DESC
               LIMIT ?3";
    let mut rows: Vec<MessageRow> = conn
        .prepare(sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params![thread_id, day_int, limit], |r| {
                map_message_row(r, archive_root)
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    rows.reverse();
    rows
}

fn map_message_row(r: &rusqlite::Row<'_>, archive_root: &str) -> rusqlite::Result<MessageRow> {
    let rel: String = r.get(7)?;
    Ok(MessageRow {
        id: r.get(0)?,
        thread_id: r.get(1)?,
        thread_title: r.get(2)?,
        sender: r.get(3)?,
        is_me: r.get::<_, i64>(4)? != 0,
        text: r.get(5)?,
        msg_kind: r.get(6)?,
        media_path: resolve_abs(archive_root, &rel),
        media_id: r.get(8)?,
        share_title: r.get(9)?,
        share_owner: r.get(10)?,
        share_url: r.get(11)?,
        reactions: r.get(12)?,
        call_info: r.get(13)?,
        ts_sec: r.get(14)?,
        day_int: r.get(15)?,
        hour_of_day: r.get(16)?,
        is_bookmarked: r.get::<_, i64>(17)? != 0,
    })
}

pub fn load_activity(
    conn: &Connection,
    archive_root: &str,
    kinds: &[&str],
    search: &str,
    exact_day: Option<i32>,
    up_to_day: Option<i32>,
    collection_filter: Option<&str>,
    limit: i64,
    offset: i64,
) -> (Vec<ActivityItem>, i64) {
    let mut conds: Vec<String> = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if !kinds.is_empty() {
        let ph = vec!["?"; kinds.len()].join(",");
        conds.push(format!("a.kind IN ({ph})"));
        for k in kinds {
            vals.push((*k).to_string().into());
        }
    }
    if let Some(d) = exact_day {
        conds.push("a.day_int = ?".into());
        vals.push(d.into());
    } else if let Some(d) = up_to_day {
        conds.push("a.day_int > 0 AND a.day_int <= ?".into());
        vals.push(d.into());
    }
    if let Some(col) = collection_filter
        && !col.is_empty()
        && col != "All"
    {
        conds.push("a.collection = ?".into());
        vals.push(col.to_string().into());
    }
    let q = search.trim();
    if !q.is_empty() {
        let like = format!("%{q}%");
        conds.push("(a.actor LIKE ? OR a.title LIKE ? OR a.body LIKE ? OR a.hashtags LIKE ? OR a.collection LIKE ? OR a.url LIKE ?)".into());
        for _ in 0..6 {
            vals.push(like.clone().into());
        }
    }
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let count_sql = format!("SELECT COUNT(*) FROM activity a {where_sql}");
    let total = conn
        .query_row(&count_sql, params_from_iter(vals.clone()), |r| r.get(0))
        .unwrap_or(0);

    let sql = format!(
        "SELECT a.id, a.kind, a.actor, a.title, a.body, a.extra_json, a.url, a.media_path,
                a.collection, a.hashtags, a.ts_sec, a.day_int, a.hour_of_day,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM activity a
         LEFT JOIN bookmarks b ON b.entity_type='activity' AND b.entity_id=a.id
         {where_sql}
         ORDER BY a.ts_sec DESC, a.id DESC
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());

    let items = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(7)?;
                Ok(ActivityItem {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    actor: r.get(2)?,
                    title: r.get(3)?,
                    body: r.get(4)?,
                    extra_json: r.get(5)?,
                    url: r.get(6)?,
                    media_path: resolve_abs(archive_root, &rel),
                    collection: r.get(8)?,
                    hashtags: r.get(9)?,
                    ts_sec: r.get(10)?,
                    day_int: r.get(11)?,
                    hour_of_day: r.get(12)?,
                    is_bookmarked: r.get::<_, i64>(13)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    (items, total)
}

pub fn load_connections(
    conn: &Connection,
    view: ConnectionViewKind,
    search: &str,
    up_to_day: Option<i32>,
    limit: i64,
) -> (Vec<ConnectionItem>, i64) {
    let day_clause = if up_to_day.is_some() {
        " AND (day_int = 0 OR day_int <= ?)"
    } else {
        ""
    };
    let q = search.trim().to_lowercase();
    let base_sql = match view {
        ConnectionViewKind::Mutuals => format!(
            "SELECT c.id, 'mutual', c.username, c.display_name, c.url, c.contact, c.ts_sec, c.day_int
             FROM connections c
             WHERE c.list_kind='following' {day_clause_c}
               AND c.username_norm IN (SELECT username_norm FROM connections WHERE list_kind='follower' {day_clause})",
            day_clause_c = if up_to_day.is_some() { " AND (c.day_int = 0 OR c.day_int <= ?)" } else { "" }
        ),
        ConnectionViewKind::NotFollowingBack => format!(
            "SELECT c.id, 'not_following_back', c.username, c.display_name, c.url, c.contact, c.ts_sec, c.day_int
             FROM connections c
             WHERE c.list_kind='following' {day_clause_c}
               AND c.username_norm NOT IN (SELECT username_norm FROM connections WHERE list_kind='follower' {day_clause})",
            day_clause_c = if up_to_day.is_some() { " AND (c.day_int = 0 OR c.day_int <= ?)" } else { "" }
        ),
        ConnectionViewKind::FansOnly => format!(
            "SELECT c.id, 'fan_only', c.username, c.display_name, c.url, c.contact, c.ts_sec, c.day_int
             FROM connections c
             WHERE c.list_kind='follower' {day_clause_c}
               AND c.username_norm NOT IN (SELECT username_norm FROM connections WHERE list_kind='following' {day_clause})",
            day_clause_c = if up_to_day.is_some() { " AND (c.day_int = 0 OR c.day_int <= ?)" } else { "" }
        ),
        other => {
            let lk = match other {
                ConnectionViewKind::Followers => "follower",
                ConnectionViewKind::Following => "following",
                ConnectionViewKind::CloseFriends => "close_friend",
                ConnectionViewKind::Favorited => "favorited",
                ConnectionViewKind::Blocked => "blocked",
                ConnectionViewKind::Restricted => "restricted",
                ConnectionViewKind::HideStoryFrom => "hide_story_from",
                ConnectionViewKind::RecentlyUnfollowed => "recently_unfollowed",
                ConnectionViewKind::PendingRequests => "pending_request",
                ConnectionViewKind::RecentRequests => "recent_request",
                ConnectionViewKind::ReceivedRequests => "received_request",
                ConnectionViewKind::RemovedSuggestions => "removed_suggestion",
                ConnectionViewKind::CustomLists => "custom_list",
                ConnectionViewKind::SyncedContacts => "synced_contact",
                _ => "follower",
            };
            format!(
                "SELECT c.id, c.list_kind, c.username, c.display_name, c.url, c.contact, c.ts_sec, c.day_int
                 FROM connections c WHERE c.list_kind='{lk}' {day_clause_c}",
                day_clause_c = if up_to_day.is_some() { " AND (c.day_int = 0 OR c.day_int <= ?)" } else { "" }
            )
        }
    };

    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(d) = up_to_day {
        vals.push(d.into());
        if matches!(
            view,
            ConnectionViewKind::Mutuals
                | ConnectionViewKind::NotFollowingBack
                | ConnectionViewKind::FansOnly
        ) {
            vals.push(d.into());
        }
    }
    let wrapped = if q.is_empty() {
        base_sql
    } else {
        let like = format!("%{q}%");
        vals.push(like.clone().into());
        vals.push(like.clone().into());
        vals.push(like.into());
        format!(
            "SELECT * FROM ({base_sql}) sub WHERE LOWER(sub.username) LIKE ? OR LOWER(sub.display_name) LIKE ? OR LOWER(sub.contact) LIKE ?"
        )
    };
    let count_sql = format!("SELECT COUNT(*) FROM ({wrapped})");
    let total = conn
        .query_row(&count_sql, params_from_iter(vals.clone()), |r| r.get(0))
        .unwrap_or(0);
    let final_sql = format!("{wrapped} ORDER BY ts_sec DESC, id DESC LIMIT ?");
    vals.push(limit.into());

    let items = conn
        .prepare(&final_sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                Ok(ConnectionItem {
                    id: r.get(0)?,
                    list_kind: r.get(1)?,
                    username: r.get(2)?,
                    display_name: r.get(3)?,
                    url: r.get(4)?,
                    contact: r.get(5)?,
                    ts_sec: r.get(6)?,
                    day_int: r.get(7)?,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    (items, total)
}

pub fn load_connections_summary_counts(conn: &Connection) -> HashMap<&'static str, i64> {
    let mut m = HashMap::new();
    m.insert("followers", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='follower'"));
    m.insert("following", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='following'"));
    m.insert("mutuals", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='following' AND username_norm IN (SELECT username_norm FROM connections WHERE list_kind='follower')"));
    m.insert("not_back", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='following' AND username_norm NOT IN (SELECT username_norm FROM connections WHERE list_kind='follower')"));
    m.insert("fans", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='follower' AND username_norm NOT IN (SELECT username_norm FROM connections WHERE list_kind='following')"));
    m.insert("close_friends", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='close_friend'"));
    m.insert("blocked", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='blocked'"));
    m.insert("unfollowed", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='recently_unfollowed'"));
    m.insert("contacts", scalar_i64(conn, "SELECT COUNT(*) FROM connections WHERE list_kind='synced_contact'"));
    m
}

pub fn sanitize_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .filter_map(|tok| {
            let cleaned: String = tok
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '\'' || *c == '@')
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                // Quote literal and allow prefix matching
                Some(format!("\"{}\"*", cleaned.replace('"', "")))
            }
        })
        .collect();
    tokens.join(" AND ")
}

/// Blazing-fast FTS5 unified search across messages, posts/stories, and activity.
pub fn global_search(
    conn: &Connection,
    archive_root: &str,
    query: &str,
    scope: &str, // "all", "messages", "posts", "stories", "activity", "connections", "media"
    day_from: Option<i32>,
    day_to: Option<i32>,
    limit: i64,
) -> (Vec<SearchResult>, std::time::Duration) {
    let t0 = std::time::Instant::now();
    let fts = sanitize_fts_query(query);
    let mut results = Vec::new();
    let q_trim = query.trim();
    if q_trim.is_empty() {
        return (results, t0.elapsed());
    }

    let add_day_cond = |conds: &mut Vec<String>, vals: &mut Vec<rusqlite::types::Value>, col: &str| {
        if let Some(df) = day_from {
            conds.push(format!("{col} >= ?"));
            vals.push(df.into());
        }
        if let Some(dt) = day_to {
            conds.push(format!("{col} > 0 AND {col} <= ?"));
            vals.push(dt.into());
        }
    };

    if (scope == "all" || scope == "messages") && !fts.is_empty() {
        let mut conds = vec!["messages_fts MATCH ?".to_string()];
        let mut vals: Vec<rusqlite::types::Value> = vec![fts.clone().into()];
        add_day_cond(&mut conds, &mut vals, "m.day_int");
        vals.push(limit.into());
        let sql = format!(
            "SELECT m.id, m.thread_id, t.title, m.sender, m.text, m.share_title, m.media_path, m.share_url, m.ts_sec, m.day_int
             FROM messages_fts
             JOIN messages m ON m.id = messages_fts.rowid
             JOIN threads t ON t.id = m.thread_id
             WHERE {}
             ORDER BY m.ts_sec DESC
             LIMIT ?",
            conds.join(" AND ")
        );
        if let Ok(mut stmt) = conn.prepare(&sql)
            && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                let txt: String = r.get(4)?;
                let st: String = r.get(5)?;
                let rel: String = r.get(6)?;
                Ok(SearchResult {
                    entity_type: "message".into(),
                    entity_id: r.get(0)?,
                    thread_id: r.get(1)?,
                    title: r.get(2)?,
                    subtitle: r.get(3)?,
                    snippet: if !txt.is_empty() { txt } else { st },
                    media_path: resolve_abs(archive_root, &rel),
                    url: r.get(7)?,
                    ts_sec: r.get(8)?,
                    day_int: r.get(9)?,
                })
            })
        {
            results.extend(rows.flatten());
        }
    }

    if (scope == "all" || scope == "posts") && !fts.is_empty() {
        let mut conds = vec!["posts_fts MATCH ?".to_string()];
        let mut vals: Vec<rusqlite::types::Value> = vec![fts.clone().into()];
        add_day_cond(&mut conds, &mut vals, "p.day_int");
        vals.push((limit / 2).max(20).into());
        let sql = format!(
            "SELECT p.id, p.post_kind, p.title, p.caption, p.owner_username, p.media_paths, p.url, p.ts_sec, p.day_int
             FROM posts_fts
             JOIN posts p ON p.id = posts_fts.rowid
             WHERE {}
             ORDER BY p.ts_sec DESC
             LIMIT ?",
            conds.join(" AND ")
        );
        if let Ok(mut stmt) = conn.prepare(&sql)
            && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                let mp: String = r.get(5)?;
                let first = mp.split('\n').next().unwrap_or("");
                let title: String = r.get(2)?;
                let kind: String = r.get(1)?;
                Ok(SearchResult {
                    entity_type: "post".into(),
                    entity_id: r.get(0)?,
                    thread_id: 0,
                    title: if !title.is_empty() { title } else { format!("Post ({kind})") },
                    subtitle: r.get(4)?,
                    snippet: r.get(3)?,
                    media_path: resolve_abs(archive_root, first),
                    url: r.get(6)?,
                    ts_sec: r.get(7)?,
                    day_int: r.get(8)?,
                })
            })
        {
            results.extend(rows.flatten());
        }
    }

    if (scope == "all" || scope == "activity") && !fts.is_empty() {
        let mut conds = vec!["activity_fts MATCH ?".to_string()];
        let mut vals: Vec<rusqlite::types::Value> = vec![fts.clone().into()];
        add_day_cond(&mut conds, &mut vals, "a.day_int");
        vals.push((limit / 2).max(30).into());
        let sql = format!(
            "SELECT a.id, a.kind, a.actor, a.title, a.body, a.media_path, a.url, a.ts_sec, a.day_int
             FROM activity_fts
             JOIN activity a ON a.id = activity_fts.rowid
             WHERE {}
             ORDER BY a.ts_sec DESC
             LIMIT ?",
            conds.join(" AND ")
        );
        if let Ok(mut stmt) = conn.prepare(&sql)
            && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(5)?;
                let k: String = r.get(1)?;
                let t: String = r.get(3)?;
                Ok(SearchResult {
                    entity_type: "activity".into(),
                    entity_id: r.get(0)?,
                    thread_id: 0,
                    title: if !t.is_empty() { t } else { k.replace('_', " ") },
                    subtitle: r.get(2)?,
                    snippet: r.get(4)?,
                    media_path: resolve_abs(archive_root, &rel),
                    url: r.get(6)?,
                    ts_sec: r.get(7)?,
                    day_int: r.get(8)?,
                })
            })
        {
            results.extend(rows.flatten());
        }
    }

    if scope == "all" || scope == "stories" {
        let like = format!("%{q_trim}%");
        let mut conds = vec!["(s.title LIKE ? OR s.caption LIKE ? OR s.music_genre LIKE ?)".to_string()];
        let mut vals: Vec<rusqlite::types::Value> = vec![like.clone().into(), like.clone().into(), like.into()];
        add_day_cond(&mut conds, &mut vals, "s.day_int");
        vals.push(40.into());
        let sql = format!(
            "SELECT s.id, s.title, s.caption, s.media_rel_path, s.reactions_count, s.ts_sec, s.day_int
             FROM stories s WHERE {} ORDER BY s.ts_sec DESC LIMIT ?",
            conds.join(" AND ")
        );
        if let Ok(mut stmt) = conn.prepare(&sql)
            && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(3)?;
                let rx: i32 = r.get(4)?;
                Ok(SearchResult {
                    entity_type: "story".into(),
                    entity_id: r.get(0)?,
                    thread_id: 0,
                    title: r.get(1)?,
                    subtitle: format!("Story · {rx} reactions"),
                    snippet: r.get(2)?,
                    media_path: resolve_abs(archive_root, &rel),
                    url: String::new(),
                    ts_sec: r.get(5)?,
                    day_int: r.get(6)?,
                })
            })
        {
            results.extend(rows.flatten());
        }
    }

    if scope == "all" || scope == "connections" {
        let like = format!("%{q_trim}%");
        let sql = "SELECT id, list_kind, username, display_name, url, ts_sec, day_int
                   FROM connections WHERE username_norm LIKE LOWER(?1) OR LOWER(display_name) LIKE LOWER(?1)
                   ORDER BY ts_sec DESC LIMIT 40";
        if let Ok(mut stmt) = conn.prepare(sql)
            && let Ok(rows) = stmt.query_map(params![like], |r| {
                Ok(SearchResult {
                    entity_type: "connection".into(),
                    entity_id: r.get(0)?,
                    thread_id: 0,
                    title: format!("@{}", r.get::<_, String>(2)?),
                    subtitle: r.get::<_, String>(1)?.replace('_', " "),
                    snippet: r.get(3)?,
                    media_path: String::new(),
                    url: r.get(4)?,
                    ts_sec: r.get(5)?,
                    day_int: r.get(6)?,
                })
            })
        {
            results.extend(rows.flatten());
        }
    }

    if scope == "media" {
        let (items, _) = load_media_page(
            conn,
            archive_root,
            MediaFilter::All,
            q_trim,
            None,
            day_to,
            None,
            limit,
            0,
        );
        for m in items {
            results.push(SearchResult {
                entity_type: "media".into(),
                entity_id: m.id,
                thread_id: 0,
                title: m.basename,
                subtitle: format!("{} · {}", m.source_cat, m.media_kind),
                snippet: if !m.caption.is_empty() { m.caption } else { m.rel_path },
                media_path: m.abs_path,
                url: String::new(),
                ts_sec: m.ts_sec,
                day_int: m.day_int,
            });
        }
    }

    results.sort_by(|a, b| b.ts_sec.cmp(&a.ts_sec));
    results.truncate(limit as usize);
    (results, t0.elapsed())
}

pub fn build_time_machine_snapshot(
    conn: &Connection,
    archive_root: &str,
    day_int: i32,
    cumulative: bool,
) -> TimeMachineSnapshot {
    let stats = get_day_stats(conn, day_int);
    let profile = reconstruct_profile(conn, Some(day_int));

    // Stories posted on this day (or previous day to capture 24h IG window)
    let mut stories_24h = load_stories(conn, archive_root, Some(day_int), None, None, 100, 0);
    if stories_24h.is_empty() && cumulative {
        stories_24h = load_stories(conn, archive_root, None, Some(day_int), None, 24, 0);
    }

    let posts = if cumulative {
        load_posts(
            conn,
            archive_root,
            &["post", "archived_post", "other_content", "repost"],
            None,
            Some(day_int),
            40,
            0,
        )
    } else {
        load_posts(
            conn,
            archive_root,
            &["post", "archived_post", "other_content", "repost"],
            Some(day_int),
            None,
            40,
            0,
        )
    };

    let threads = if cumulative {
        load_threads(conn, None, "", false, false, false, false, None, Some(day_int), 40)
    } else {
        load_threads(conn, None, "", false, false, false, false, Some(day_int), None, 40)
    };

    let (highlights, _) = load_activity(
        conn,
        archive_root,
        &[
            "comment_post",
            "comment_reel",
            "liked_comment",
            "saved_post",
            "saved_collection",
            "story_like",
            "poll",
            "question",
            "quiz",
            "countdown",
            "emoji_slider",
            "note_repost_interaction",
        ],
        "",
        Some(day_int),
        None,
        None,
        80,
        0,
    );
    let (searches, _) = load_activity(
        conn,
        archive_root,
        &["search_profile", "search_word", "search_recent", "link_history"],
        "",
        Some(day_int),
        None,
        None,
        40,
        0,
    );
    let (logins, _) = load_activity(
        conn,
        archive_root,
        &["login", "logout", "profile_activity", "privacy_change", "status_change"],
        "",
        Some(day_int),
        None,
        None,
        30,
        0,
    );

    let follows_gained = conn
        .prepare("SELECT id, list_kind, username, display_name, url, contact, ts_sec, day_int FROM connections WHERE list_kind='follower' AND day_int = ?1 LIMIT 40")
        .ok()
        .and_then(|mut s| {
            s.query_map(params![day_int], |r| {
                Ok(ConnectionItem {
                    id: r.get(0)?, list_kind: r.get(1)?, username: r.get(2)?,
                    display_name: r.get(3)?, url: r.get(4)?, contact: r.get(5)?,
                    ts_sec: r.get(6)?, day_int: r.get(7)?,
                })
            }).ok().map(|it| it.flatten().collect())
        })
        .unwrap_or_default();

    let following_added = conn
        .prepare("SELECT id, list_kind, username, display_name, url, contact, ts_sec, day_int FROM connections WHERE list_kind='following' AND day_int = ?1 LIMIT 40")
        .ok()
        .and_then(|mut s| {
            s.query_map(params![day_int], |r| {
                Ok(ConnectionItem {
                    id: r.get(0)?, list_kind: r.get(1)?, username: r.get(2)?,
                    display_name: r.get(3)?, url: r.get(4)?, contact: r.get(5)?,
                    ts_sec: r.get(6)?, day_int: r.get(7)?,
                })
            }).ok().map(|it| it.flatten().collect())
        })
        .unwrap_or_default();

    let other_years_same_md = load_same_month_day_other_years(conn, day_int);

    TimeMachineSnapshot {
        day_int,
        cumulative,
        stats,
        profile,
        stories_24h,
        posts,
        threads,
        highlights,
        follows_gained,
        following_added,
        searches,
        logins,
        other_years_same_md,
    }
}

pub fn load_hour_dow(conn: &Connection) -> Vec<HourDowCell> {
    conn.prepare("SELECT dow, hour, total, msgs, stories FROM hour_dow_stats ORDER BY dow, hour")
        .ok()
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok(HourDowCell {
                    dow: r.get(0)?,
                    hour: r.get(1)?,
                    total: r.get(2)?,
                    msgs: r.get(3)?,
                    stories: r.get(4)?,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default()
}

pub fn load_storage_breakdown(conn: &Connection) -> Vec<StorageBucket> {
    conn.prepare(
        "SELECT source_cat, COUNT(*), COALESCE(SUM(size_bytes),0)
         FROM media GROUP BY source_cat ORDER BY SUM(size_bytes) DESC",
    )
    .ok()
    .and_then(|mut s| {
        s.query_map([], |r| {
            Ok(StorageBucket {
                label: r.get(0)?,
                count: r.get(1)?,
                bytes: r.get(2)?,
            })
        })
        .ok()
        .map(|it| it.flatten().collect())
    })
    .unwrap_or_default()
}

pub fn load_top_reactions(conn: &Connection, limit: usize) -> Vec<(String, i64)> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT reactions FROM messages WHERE reactions != '' LIMIT 200000")
        && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
    {
        for rx in rows.flatten() {
            for part in rx.split('|') {
                // reaction format is usually "emoji actor" or just "emoji"
                let emoji = part.split_whitespace().next().unwrap_or("").trim();
                if !emoji.is_empty() {
                    *counts.entry(emoji.to_string()).or_insert(0) += 1;
                }
            }
        }
    }
    let mut v: Vec<(String, i64)> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.truncate(limit);
    v
}

pub fn load_saved_collections_list(conn: &Connection) -> Vec<(String, i64)> {
    conn.prepare(
        "SELECT collection, COUNT(*) FROM activity
         WHERE collection != '' GROUP BY collection ORDER BY COUNT(*) DESC LIMIT 100",
    )
    .ok()
    .and_then(|mut s| {
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()
            .map(|it| it.flatten().collect())
    })
    .unwrap_or_default()
}

pub fn toggle_bookmark(conn: &Connection, entity_type: &str, entity_id: i64, note: &str) -> Result<bool> {
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bookmarks WHERE entity_type=?1 AND entity_id=?2",
            params![entity_type, entity_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists > 0 {
        conn.execute(
            "DELETE FROM bookmarks WHERE entity_type=?1 AND entity_id=?2",
            params![entity_type, entity_id],
        )?;
        Ok(false)
    } else {
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT INTO bookmarks(entity_type, entity_id, note, tags, created_at) VALUES(?1,?2,?3,'',?4)",
            params![entity_type, entity_id, note, now],
        )?;
        Ok(true)
    }
}

pub fn load_bookmarks(conn: &Connection, archive_root: &str) -> Vec<BookmarkRow> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT entity_type, entity_id, note, tags, created_at FROM bookmarks ORDER BY created_at DESC LIMIT 500",
    ) else {
        return Vec::new();
    };
    let raw: Vec<(String, i64, String, String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .map(|it| it.flatten().collect())
        .unwrap_or_default();

    let mut out = Vec::with_capacity(raw.len());
    for (et, eid, note, tags, created_at) in raw {
        let mut row = BookmarkRow {
            entity_type: et.clone(),
            entity_id: eid,
            note,
            tags,
            created_at,
            ..Default::default()
        };
        match et.as_str() {
            "message" => {
                if let Ok((tid, ttitle, txt, day, mp)) = conn.query_row(
                    "SELECT m.thread_id, t.title, m.text, m.day_int, m.media_path FROM messages m JOIN threads t ON t.id=m.thread_id WHERE m.id=?1",
                    params![eid],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i32>(3)?, r.get::<_, String>(4)?)),
                ) {
                    row.thread_id = tid;
                    row.title = ttitle;
                    row.preview = txt;
                    row.day_int = day;
                    row.media_path = resolve_abs(archive_root, &mp);
                }
            }
            "story" => {
                if let Ok((title, day, mp)) = conn.query_row(
                    "SELECT title, day_int, media_rel_path FROM stories WHERE id=?1",
                    params![eid],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?, r.get::<_, String>(2)?)),
                ) {
                    row.title = "Story".into();
                    row.preview = title;
                    row.day_int = day;
                    row.media_path = resolve_abs(archive_root, &mp);
                }
            }
            "media" => {
                if let Ok((bn, sc, day, rel)) = conn.query_row(
                    "SELECT basename, source_cat, day_int, rel_path FROM media WHERE id=?1",
                    params![eid],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i32>(2)?, r.get::<_, String>(3)?)),
                ) {
                    row.title = bn;
                    row.preview = sc;
                    row.day_int = day;
                    row.media_path = resolve_abs(archive_root, &rel);
                }
            }
            "post" => {
                if let Ok((t, cap, day, mp)) = conn.query_row(
                    "SELECT title, caption, day_int, media_paths FROM posts WHERE id=?1",
                    params![eid],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i32>(2)?, r.get::<_, String>(3)?)),
                ) {
                    row.title = if t.is_empty() { "Post".into() } else { t };
                    row.preview = cap;
                    row.day_int = day;
                    row.media_path = resolve_abs(archive_root, mp.split('\n').next().unwrap_or(""));
                }
            }
            "activity" => {
                if let Ok((k, a, b, day, mp)) = conn.query_row(
                    "SELECT kind, actor, body, day_int, media_path FROM activity WHERE id=?1",
                    params![eid],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i32>(3)?, r.get::<_, String>(4)?)),
                ) {
                    row.title = format!("{k} · {a}");
                    row.preview = b;
                    row.day_int = day;
                    row.media_path = resolve_abs(archive_root, &mp);
                }
            }
            _ => {}
        }
        out.push(row);
    }
    out
}

pub fn toggle_thread_pin(conn: &Connection, thread_id: i64) -> Result<bool> {
    let cur: i64 = conn
        .query_row(
            "SELECT COALESCE(is_pinned,0) FROM thread_tags WHERE thread_id=?1",
            params![thread_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let next = if cur == 0 { 1 } else { 0 };
    conn.execute(
        "INSERT INTO thread_tags(thread_id, is_pinned, is_hidden, custom_note)
         VALUES(?1, ?2, 0, '')
         ON CONFLICT(thread_id) DO UPDATE SET is_pinned = ?2",
        params![thread_id, next],
    )?;
    Ok(next == 1)
}

#[allow(dead_code)]
pub fn load_reels_videos(
    conn: &Connection,
    archive_root: &str,
    source_filter: &str, // "all", "stories", "posts", "dm"
    exact_day: Option<i32>,
    up_to_day: Option<i32>,
    limit: i64,
) -> Vec<MediaItem> {
    let filter_sql = match source_filter {
        "stories" => "m.source_cat='story'",
        "posts" => "m.source_cat IN ('post','archived_post','other_content')",
        "dm" => "m.source_cat='dm_video'",
        _ => "m.media_kind='video'",
    };
    let mut conds = vec![
        filter_sql.to_string(),
        "m.media_kind='video'".to_string(),
        "m.source_cat != 'dm_audio'".to_string(),
    ];
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(d) = exact_day {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else if let Some(d) = up_to_day {
        conds.push("m.day_int > 0 AND m.day_int <= ?".into());
        vals.push(d.into());
    }
    vals.push(limit.into());
    let sql = format!(
        "SELECT m.id, m.rel_path, m.basename, m.source_cat, m.media_kind, m.mime, m.size_bytes,
                m.width, m.height, m.duration_ms, m.ts_sec, m.day_int, m.is_linked, m.is_extless,
                m.caption, m.title, m.device_id, m.camera_pos, m.latitude, m.longitude,
                m.subtitles_path, m.reactions_count, m.is_archived, m.is_draft,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM media m
         LEFT JOIN bookmarks b ON b.entity_type='media' AND b.entity_id=m.id
         WHERE {}
         ORDER BY m.ts_sec DESC, m.id DESC
         LIMIT ?",
        conds.join(" AND ")
    );
    conn.prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(1)?;
                let sub: String = r.get(20)?;
                Ok(MediaItem {
                    id: r.get(0)?,
                    abs_path: resolve_abs(archive_root, &rel),
                    rel_path: rel,
                    basename: r.get(2)?,
                    source_cat: r.get(3)?,
                    media_kind: r.get(4)?,
                    mime: r.get(5)?,
                    size_bytes: r.get(6)?,
                    width: r.get(7)?,
                    height: r.get(8)?,
                    duration_ms: r.get(9)?,
                    ts_sec: r.get(10)?,
                    day_int: r.get(11)?,
                    is_linked: r.get::<_, i64>(12)? != 0,
                    is_extless: r.get::<_, i64>(13)? != 0,
                    caption: r.get(14)?,
                    title: r.get(15)?,
                    device_id: r.get(16)?,
                    camera_pos: r.get(17)?,
                    latitude: r.get(18)?,
                    longitude: r.get(19)?,
                    subtitles_path: resolve_abs(archive_root, &sub),
                    reactions_count: r.get(21)?,
                    is_archived: r.get::<_, i64>(22)? != 0,
                    is_draft: r.get::<_, i64>(23)? != 0,
                    is_bookmarked: r.get::<_, i64>(24)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default()
}

pub fn load_day_digest(conn: &Connection, archive_root: &str, day_int: i32) -> DayDigestExport {
    let snap = build_time_machine_snapshot(conn, archive_root, day_int, false);
    let messages_sample = conn
        .prepare(
            "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.msg_kind,
                    m.media_path, m.media_id, m.share_title, m.share_owner, m.share_url,
                    m.reactions, m.call_info, m.ts_sec, m.day_int, m.hour_of_day, 0
             FROM messages m JOIN threads t ON t.id=m.thread_id
             WHERE m.day_int = ?1 ORDER BY m.ts_sec ASC LIMIT 500",
        )
        .ok()
        .and_then(|mut s| {
            s.query_map(params![day_int], |r| map_message_row(r, archive_root))
                .ok()
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();

    DayDigestExport {
        day_int,
        profile: snap.profile,
        stats: snap.stats,
        stories: snap.stories_24h,
        posts: snap.posts,
        messages_sample,
        activities: snap.highlights,
    }
}

pub fn load_indexed_file_summary(conn: &Connection) -> Vec<(String, i64, i64)> {
    conn.prepare(
        "SELECT category, COUNT(*), COALESCE(SUM(record_count), 0)
         FROM indexed_files GROUP BY category ORDER BY SUM(record_count) DESC",
    )
    .ok()
    .and_then(|mut s| {
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .ok()
            .map(|it| it.flatten().collect())
    })
    .unwrap_or_default()
}

// =========================================================================
// DateScope (Full History + Interval Range + SingleDay + AsOf) & IG Extras
// =========================================================================

pub fn search_dm_content(
    conn: &Connection,
    query: &str,
    scope: DateScope,
    limit: i64,
) -> (Vec<DmContentHit>, std::time::Duration) {
    let t0 = std::time::Instant::now();
    let fts = sanitize_fts_query(query);
    if fts.is_empty() {
        return (Vec::new(), t0.elapsed());
    }
    let (exact, d_from, d_to) = scope.bounds();
    let mut conds = vec!["messages_fts MATCH ?".to_string()];
    let mut vals: Vec<rusqlite::types::Value> = vec![fts.into()];
    if let Some(d) = exact {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else {
        if let Some(df) = d_from {
            conds.push("m.day_int >= ?".into());
            vals.push(df.into());
        }
        if let Some(dt) = d_to {
            conds.push("m.day_int > 0 AND m.day_int <= ?".into());
            vals.push(dt.into());
        }
    }
    vals.push(limit.into());
    let sql = format!(
        "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.share_title, m.msg_kind, m.ts_sec, m.day_int
         FROM messages_fts
         JOIN messages m ON m.id = messages_fts.rowid
         JOIN threads t ON t.id = m.thread_id
         WHERE {}
         ORDER BY m.ts_sec DESC
         LIMIT ?",
        conds.join(" AND ")
    );
    let hits = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let txt: String = r.get(5)?;
                let st: String = r.get(6)?;
                let snippet = if !txt.is_empty() { txt } else { st };
                Ok(DmContentHit {
                    msg_id: r.get(0)?,
                    thread_id: r.get(1)?,
                    thread_title: r.get(2)?,
                    sender: r.get(3)?,
                    is_me: r.get::<_, i64>(4)? != 0,
                    snippet,
                    msg_kind: r.get(7)?,
                    ts_sec: r.get(8)?,
                    day_int: r.get(9)?,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    (hits, t0.elapsed())
}

pub fn search_in_thread_ids(
    conn: &Connection,
    thread_id: i64,
    query: &str,
    scope: DateScope,
    limit: i64,
) -> Vec<(i64, i64)> {
    let fts = sanitize_fts_query(query);
    if fts.is_empty() {
        return Vec::new();
    }
    let (exact, d_from, d_to) = scope.bounds();
    let mut conds = vec!["messages_fts MATCH ?".to_string(), "m.thread_id = ?".to_string()];
    let mut vals: Vec<rusqlite::types::Value> = vec![fts.into(), thread_id.into()];
    if let Some(d) = exact {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else {
        if let Some(df) = d_from {
            conds.push("m.day_int >= ?".into());
            vals.push(df.into());
        }
        if let Some(dt) = d_to {
            conds.push("m.day_int > 0 AND m.day_int <= ?".into());
            vals.push(dt.into());
        }
    }
    vals.push(limit.into());
    let sql = format!(
        "SELECT m.id, m.ts_sec
         FROM messages_fts
         JOIN messages m ON m.id = messages_fts.rowid
         WHERE {}
         ORDER BY m.ts_sec DESC, m.id DESC
         LIMIT ?",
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
}

/// Load a chronological window centered around `(target_msg_id, target_ts_sec)` so clicking
/// a search hit lands right on the exact message with full surrounding conversation context!
pub fn load_messages_context(
    conn: &Connection,
    archive_root: &str,
    thread_id: i64,
    target_msg_id: i64,
    target_ts_sec: i64,
    before_count: i64,
    after_count: i64,
) -> Vec<MessageRow> {
    let before_sql = "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.msg_kind,
                             m.media_path, m.media_id, m.share_title, m.share_owner, m.share_url,
                             m.reactions, m.call_info, m.ts_sec, m.day_int, m.hour_of_day,
                             CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
                      FROM messages m
                      JOIN threads t ON t.id = m.thread_id
                      LEFT JOIN bookmarks b ON b.entity_type='message' AND b.entity_id=m.id
                      WHERE m.thread_id = ?1 AND (m.ts_sec < ?2 OR (m.ts_sec = ?2 AND m.id <= ?3))
                      ORDER BY m.ts_sec DESC, m.id DESC
                      LIMIT ?4";
    let after_sql = "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.msg_kind,
                            m.media_path, m.media_id, m.share_title, m.share_owner, m.share_url,
                            m.reactions, m.call_info, m.ts_sec, m.day_int, m.hour_of_day,
                            CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
                     FROM messages m
                     JOIN threads t ON t.id = m.thread_id
                     LEFT JOIN bookmarks b ON b.entity_type='message' AND b.entity_id=m.id
                     WHERE m.thread_id = ?1 AND (m.ts_sec > ?2 OR (m.ts_sec = ?2 AND m.id > ?3))
                     ORDER BY m.ts_sec ASC, m.id ASC
                     LIMIT ?4";

    let mut before: Vec<MessageRow> = conn
        .prepare(before_sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(
                params![thread_id, target_ts_sec, target_msg_id, before_count],
                |r| map_message_row(r, archive_root),
            )
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    before.reverse();

    let after: Vec<MessageRow> = conn
        .prepare(after_sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(
                params![thread_id, target_ts_sec, target_msg_id, after_count],
                |r| map_message_row(r, archive_root),
            )
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    before.extend(after);
    before
}

pub fn load_thread_stats(conn: &Connection, thread_id: i64) -> ThreadStats {
    let mut stats = conn
        .query_row(
            "SELECT COUNT(*),
                    SUM(CASE WHEN is_me=1 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN is_me=0 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN msg_kind IN ('photo','video','gif','sticker') THEN 1 ELSE 0 END),
                    SUM(CASE WHEN msg_kind='audio' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN msg_kind='share' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN msg_kind='call' THEN 1 ELSE 0 END),
                    COALESCE(MIN(CASE WHEN day_int>0 THEN day_int END), 0),
                    COALESCE(MAX(day_int), 0)
             FROM messages WHERE thread_id = ?1",
            params![thread_id],
            |r| {
                Ok(ThreadStats {
                    total_msgs: r.get(0)?,
                    sent_msgs: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    recv_msgs: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    media_msgs: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    audio_msgs: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                    share_msgs: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                    call_msgs: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    first_day: r.get(7)?,
                    last_day: r.get(8)?,
                    ..Default::default()
                })
            },
        )
        .unwrap_or_default();

    if let Ok((pd, pc)) = conn.query_row(
        "SELECT day_int, COUNT(*) AS c FROM messages
         WHERE thread_id = ?1 AND day_int > 0
         GROUP BY day_int ORDER BY c DESC LIMIT 1",
        params![thread_id],
        |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?)),
    ) {
        stats.peak_day = pd;
        stats.peak_day_count = pc;
    }

    let mut rx_counts: HashMap<String, i64> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT reactions FROM messages WHERE thread_id = ?1 AND reactions != '' LIMIT 50000",
    ) && let Ok(rows) = stmt.query_map(params![thread_id], |r| r.get::<_, String>(0))
    {
        for rx in rows.flatten() {
            for part in rx.split('|') {
                let emoji = part.split_whitespace().next().unwrap_or("").trim();
                if !emoji.is_empty() {
                    *rx_counts.entry(emoji.to_string()).or_insert(0) += 1;
                }
            }
        }
    }
    let mut rxv: Vec<(String, i64)> = rx_counts.into_iter().collect();
    rxv.sort_by(|a, b| b.1.cmp(&a.1));
    rxv.truncate(8);
    stats.top_reactions = rxv;
    stats
}

pub fn load_thread_media(
    conn: &Connection,
    archive_root: &str,
    thread_id: i64,
    kind: &str, // "media", "audio", "share", "file"
    limit: i64,
) -> Vec<MessageRow> {
    let cond = match kind {
        "audio" => "m.msg_kind='audio'",
        "share" => "m.msg_kind='share'",
        "file" => "m.msg_kind='file'",
        _ => "m.msg_kind IN ('photo','video','gif','sticker')",
    };
    let sql = format!(
        "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.msg_kind,
                m.media_path, m.media_id, m.share_title, m.share_owner, m.share_url,
                m.reactions, m.call_info, m.ts_sec, m.day_int, m.hour_of_day,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM messages m
         JOIN threads t ON t.id = m.thread_id
         LEFT JOIN bookmarks b ON b.entity_type='message' AND b.entity_id=m.id
         WHERE m.thread_id = ?1 AND {cond}
         ORDER BY m.ts_sec DESC, m.id DESC
         LIMIT ?2"
    );
    conn.prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params![thread_id, limit], |r| map_message_row(r, archive_root))
                .ok()
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default()
}

pub fn get_thread_note(conn: &Connection, thread_id: i64) -> String {
    conn.query_row(
        "SELECT COALESCE(custom_note,'') FROM thread_tags WHERE thread_id = ?1",
        params![thread_id],
        |r| r.get(0),
    )
    .unwrap_or_default()
}

pub fn set_thread_note(conn: &Connection, thread_id: i64, note: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO thread_tags(thread_id, is_pinned, is_hidden, custom_note)
         VALUES(?1, 0, 0, ?2)
         ON CONFLICT(thread_id) DO UPDATE SET custom_note = ?2",
        params![thread_id, note],
    )?;
    Ok(())
}

/// Load Instagram Archive Calendar cells for a single `(year, month)`:
/// story count, post count, message count, and the first local story/post thumbnail!
pub fn load_month_archive_cells(
    conn: &Connection,
    archive_root: &str,
    year: i32,
    month: u32,
) -> HashMap<i32, MonthThumbCell> {
    let lo = year * 10000 + month as i32 * 100 + 1;
    let hi = year * 10000 + month as i32 * 100 + 31;
    let mut map: HashMap<i32, MonthThumbCell> = HashMap::new();

    if let Ok(mut stmt) = conn.prepare(
        "SELECT day_int, msgs_sent + msgs_recv, stories, posts + archived_posts
         FROM daily_stats WHERE day_int BETWEEN ?1 AND ?2",
    ) && let Ok(rows) = stmt.query_map(params![lo, hi], |r| {
        Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))
    }) {
        for (d, mc, sc, pc) in rows.flatten() {
            map.insert(
                d,
                MonthThumbCell {
                    day_int: d,
                    story_count: sc,
                    post_count: pc,
                    msg_count: mc,
                    thumb_path: String::new(),
                    is_video: false,
                },
            );
        }
    }

    // Grab first story thumbnail per day (mirrors Instagram's Story Archive Calendar!)
    if let Ok(mut stmt) = conn.prepare(
        "SELECT day_int, media_rel_path, media_kind FROM stories
         WHERE day_int BETWEEN ?1 AND ?2 AND media_rel_path != ''
         ORDER BY ts_sec DESC",
    ) && let Ok(rows) = stmt.query_map(params![lo, hi], |r| {
        Ok((r.get::<_, i32>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    }) {
        for (d, rel, mk) in rows.flatten() {
            let e = map.entry(d).or_insert(MonthThumbCell {
                day_int: d,
                ..Default::default()
            });
            if e.thumb_path.is_empty() {
                e.thumb_path = resolve_abs(archive_root, &rel);
                e.is_video = mk == "video";
            }
        }
    }

    // Fallback to post thumbnail if a day has posts but no stories
    if let Ok(mut stmt) = conn.prepare(
        "SELECT day_int, media_paths FROM posts
         WHERE day_int BETWEEN ?1 AND ?2 AND media_paths != ''
         ORDER BY ts_sec DESC",
    ) && let Ok(rows) = stmt.query_map(params![lo, hi], |r| {
        Ok((r.get::<_, i32>(0)?, r.get::<_, String>(1)?))
    }) {
        for (d, raw) in rows.flatten() {
            let first = raw.split('\n').next().unwrap_or("");
            if first.is_empty() {
                continue;
            }
            let e = map.entry(d).or_insert(MonthThumbCell {
                day_int: d,
                ..Default::default()
            });
            if e.thumb_path.is_empty() {
                e.thumb_path = resolve_abs(archive_root, first);
                e.is_video = first.to_ascii_lowercase().ends_with(".mp4");
            }
        }
    }
    map
}

pub fn load_scope_summary(conn: &Connection, scope: DateScope) -> DayStats {
    let (exact, df, dt) = scope.bounds();
    let (where_sql, vals): (String, Vec<rusqlite::types::Value>) = if let Some(d) = exact {
        ("WHERE day_int = ?".into(), vec![d.into()])
    } else if let (Some(a), Some(b)) = (df, dt) {
        ("WHERE day_int BETWEEN ? AND ?".into(), vec![a.into(), b.into()])
    } else if let Some(b) = dt {
        ("WHERE day_int > 0 AND day_int <= ?".into(), vec![b.into()])
    } else {
        (String::new(), Vec::new())
    };
    let sql = format!(
        "SELECT COALESCE(SUM(msgs_sent),0), COALESCE(SUM(msgs_recv),0), COALESCE(MAX(active_threads),0),
                COALESCE(SUM(stories),0), COALESCE(SUM(posts),0), COALESCE(SUM(archived_posts),0),
                COALESCE(SUM(comments),0), COALESCE(SUM(saved),0), COALESCE(SUM(story_likes),0),
                COALESCE(SUM(story_views),0), COALESCE(SUM(story_interactions),0),
                COALESCE(SUM(logins),0), COALESCE(SUM(searches),0),
                COALESCE(SUM(profile_changes),0), COALESCE(SUM(media_files),0),
                COALESCE(SUM(total_events),0)
         FROM daily_stats {where_sql}"
    );
    conn.query_row(&sql, params_from_iter(vals), |r| {
        Ok(DayStats {
            day_int: scope.primary_day().unwrap_or(0),
            msgs_sent: r.get(0)?,
            msgs_recv: r.get(1)?,
            active_threads: r.get(2)?,
            stories: r.get(3)?,
            posts: r.get(4)?,
            archived_posts: r.get(5)?,
            comments: r.get(6)?,
            saved: r.get(7)?,
            story_likes: r.get(8)?,
            story_views: r.get(9)?,
            story_interactions: r.get(10)?,
            logins: r.get(11)?,
            searches: r.get(12)?,
            profile_changes: r.get(13)?,
            media_files: r.get(14)?,
            total_events: r.get(15)?,
        })
    })
    .unwrap_or_default()
}

pub fn load_top_interacted_accounts(conn: &Connection, limit: i64) -> Vec<(String, i64)> {
    conn.prepare(
        "SELECT actor, COUNT(*) AS c FROM activity
         WHERE actor != '' AND kind IN ('story_like','comment_post','comment_reel','saved_post','poll','question','quiz','story_view')
         GROUP BY actor_norm ORDER BY c DESC LIMIT ?1",
    )
    .ok()
    .and_then(|mut s| {
        s.query_map(params![limit], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()
            .map(|it| it.flatten().collect())
    })
    .unwrap_or_default()
}

pub fn load_top_hashtags(conn: &Connection, limit: usize) -> Vec<(String, i64)> {
    let mut map: HashMap<String, i64> = HashMap::new();
    for sql in [
        "SELECT hashtags FROM activity WHERE hashtags != '' LIMIT 10000",
        "SELECT hashtags FROM posts WHERE hashtags != '' LIMIT 5000",
    ] {
        if let Ok(mut stmt) = conn.prepare(sql)
            && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
        {
            for row in rows.flatten() {
                for tag in row.split_whitespace() {
                    let clean = tag.trim_start_matches('#').to_lowercase();
                    if clean.len() >= 2 {
                        *map.entry(clean).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    let mut v: Vec<(String, i64)> = map.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.truncate(limit);
    v
}

pub fn load_stories_scoped(
    conn: &Connection,
    archive_root: &str,
    scope: DateScope,
    year_filter: Option<i32>,
    limit: i64,
    offset: i64,
) -> Vec<StoryItem> {
    let (exact, df, dt) = scope.bounds();
    let mut conds = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(d) = exact {
        conds.push("s.day_int = ?");
        vals.push(d.into());
    } else {
        if let Some(a) = df {
            conds.push("s.day_int >= ?");
            vals.push(a.into());
        }
        if let Some(b) = dt {
            conds.push("s.day_int > 0 AND s.day_int <= ?");
            vals.push(b.into());
        }
    }
    if let Some(y) = year_filter {
        conds.push("s.day_int >= ? AND s.day_int <= ?");
        vals.push((y * 10000 + 101).into());
        vals.push((y * 10000 + 1231).into());
    }
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let sql = format!(
        "SELECT s.id, s.media_id, s.media_rel_path, s.media_kind, s.title, s.caption,
                s.device_id, s.camera_pos, s.source_type, s.music_genre, s.reactions_count,
                s.ts_sec, s.day_int, s.hour_of_day,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM stories s
         LEFT JOIN bookmarks b ON b.entity_type='story' AND b.entity_id=s.id
         {where_sql}
         ORDER BY s.ts_sec DESC, s.id DESC
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());
    conn.prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(2)?;
                Ok(StoryItem {
                    id: r.get(0)?,
                    media_id: r.get(1)?,
                    abs_path: resolve_abs(archive_root, &rel),
                    media_kind: r.get(3)?,
                    title: r.get(4)?,
                    caption: r.get(5)?,
                    device_id: r.get(6)?,
                    camera_pos: r.get(7)?,
                    source_type: r.get(8)?,
                    music_genre: r.get(9)?,
                    reactions_count: r.get(10)?,
                    ts_sec: r.get(11)?,
                    day_int: r.get(12)?,
                    hour_of_day: r.get(13)?,
                    is_bookmarked: r.get::<_, i64>(14)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default()
}

pub fn load_posts_scoped(
    conn: &Connection,
    archive_root: &str,
    kinds: &[&str],
    scope: DateScope,
    limit: i64,
    offset: i64,
) -> Vec<PostItem> {
    let (exact, df, dt) = scope.bounds();
    let mut conds = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if !kinds.is_empty() {
        let ph = vec!["?"; kinds.len()].join(",");
        conds.push(format!("p.post_kind IN ({ph})"));
        for k in kinds {
            vals.push((*k).to_string().into());
        }
    }
    if let Some(d) = exact {
        conds.push("p.day_int = ?".to_string());
        vals.push(d.into());
    } else {
        if let Some(a) = df {
            conds.push("p.day_int >= ?".to_string());
            vals.push(a.into());
        }
        if let Some(b) = dt {
            conds.push("p.day_int > 0 AND p.day_int <= ?".to_string());
            vals.push(b.into());
        }
    }
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let sql = format!(
        "SELECT p.id, p.post_kind, p.title, p.caption, p.url, p.owner_username, p.owner_name,
                p.hashtags, p.primary_media_id, p.media_paths, p.subtitles_path, p.place,
                p.latitude, p.longitude, p.is_archived, p.is_draft, p.is_published,
                p.ts_sec, p.day_int, m.media_kind,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM posts p
         LEFT JOIN media m ON m.id = p.primary_media_id
         LEFT JOIN bookmarks b ON b.entity_type='post' AND b.entity_id=p.id
         {where_sql}
         ORDER BY p.ts_sec DESC, p.id DESC
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());
    conn.prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let raw_paths: String = r.get(9)?;
                let media_paths: Vec<String> = raw_paths
                    .split('\n')
                    .filter(|s| !s.is_empty())
                    .map(|s| resolve_abs(archive_root, s))
                    .collect();
                let primary_media_path = media_paths.first().cloned();
                let sub_rel: String = r.get(10)?;
                Ok(PostItem {
                    id: r.get(0)?,
                    post_kind: r.get(1)?,
                    title: r.get(2)?,
                    caption: r.get(3)?,
                    url: r.get(4)?,
                    owner_username: r.get(5)?,
                    owner_name: r.get(6)?,
                    hashtags: r.get(7)?,
                    primary_media_id: r.get(8)?,
                    primary_media_path,
                    primary_media_kind: r.get(19)?,
                    media_paths,
                    subtitles_path: resolve_abs(archive_root, &sub_rel),
                    place: r.get(11)?,
                    latitude: r.get(12)?,
                    longitude: r.get(13)?,
                    is_archived: r.get::<_, i64>(14)? != 0,
                    is_draft: r.get::<_, i64>(15)? != 0,
                    is_published: r.get::<_, i64>(16)? != 0,
                    ts_sec: r.get(17)?,
                    day_int: r.get(18)?,
                    is_bookmarked: r.get::<_, i64>(20)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default()
}

pub fn load_media_page_scoped(
    conn: &Connection,
    archive_root: &str,
    filter: MediaFilter,
    search: &str,
    scope: DateScope,
    year_filter: Option<i32>,
    limit: i64,
    offset: i64,
) -> (Vec<MediaItem>, i64) {
    let (exact, df, dt) = scope.bounds();
    let mut conds: Vec<String> = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();

    match filter {
        MediaFilter::All => {}
        MediaFilter::Posts => conds.push("m.source_cat IN ('post','other_content','profile_photo','instant')".into()),
        MediaFilter::Stories => conds.push("m.source_cat='story'".into()),
        MediaFilter::Archived => conds.push("(m.source_cat='archived_post' OR m.is_archived=1)".into()),
        MediaFilter::DmPhotos => conds.push("m.source_cat IN ('dm_photo','dm_gif','sticker')".into()),
        MediaFilter::DmVideos => conds.push("m.source_cat='dm_video'".into()),
        MediaFilter::DmAudio => conds.push("m.source_cat='dm_audio'".into()),
        MediaFilter::VaultUnlinked => conds.push("m.is_linked=0".into()),
        MediaFilter::Extless => conds.push("m.is_extless=1".into()),
        MediaFilter::ImagesOnly => conds.push("m.media_kind IN ('image','gif')".into()),
        MediaFilter::VideosOnly => conds.push("m.media_kind='video'".into()),
        MediaFilter::Bookmarked => conds.push("b.id IS NOT NULL".into()),
    }

    if let Some(d) = exact {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else {
        if let Some(a) = df {
            conds.push("m.day_int >= ?".into());
            vals.push(a.into());
        }
        if let Some(b) = dt {
            conds.push("m.day_int > 0 AND m.day_int <= ?".into());
            vals.push(b.into());
        }
    }
    if let Some(y) = year_filter {
        conds.push("m.day_int >= ? AND m.day_int <= ?".into());
        vals.push((y * 10000 + 101).into());
        vals.push((y * 10000 + 1231).into());
    }
    let q = search.trim();
    if !q.is_empty() {
        let like = format!("%{q}%");
        conds.push("(m.basename LIKE ? OR m.rel_path LIKE ? OR m.caption LIKE ? OR m.title LIKE ?)".into());
        for _ in 0..4 {
            vals.push(like.clone().into());
        }
    }

    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let count_sql = format!(
        "SELECT COUNT(*) FROM media m LEFT JOIN bookmarks b ON b.entity_type='media' AND b.entity_id=m.id {where_sql}"
    );
    let total = conn
        .query_row(&count_sql, params_from_iter(vals.clone()), |r| r.get(0))
        .unwrap_or(0);

    let order_sql = if matches!(filter, MediaFilter::All) {
        "m.is_linked DESC, m.ts_sec DESC, m.id DESC"
    } else {
        "m.ts_sec DESC, m.id DESC"
    };
    let sql = format!(
        "SELECT m.id, m.rel_path, m.basename, m.source_cat, m.media_kind, m.mime, m.size_bytes,
                m.width, m.height, m.duration_ms, m.ts_sec, m.day_int, m.is_linked, m.is_extless,
                m.caption, m.title, m.device_id, m.camera_pos, m.latitude, m.longitude,
                m.subtitles_path, m.reactions_count, m.is_archived, m.is_draft,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM media m
         LEFT JOIN bookmarks b ON b.entity_type='media' AND b.entity_id=m.id
         {where_sql}
         ORDER BY {order_sql}
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());

    let items = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(1)?;
                let sub: String = r.get(20)?;
                Ok(MediaItem {
                    id: r.get(0)?,
                    abs_path: resolve_abs(archive_root, &rel),
                    rel_path: rel,
                    basename: r.get(2)?,
                    source_cat: r.get(3)?,
                    media_kind: r.get(4)?,
                    mime: r.get(5)?,
                    size_bytes: r.get(6)?,
                    width: r.get(7)?,
                    height: r.get(8)?,
                    duration_ms: r.get(9)?,
                    ts_sec: r.get(10)?,
                    day_int: r.get(11)?,
                    is_linked: r.get::<_, i64>(12)? != 0,
                    is_extless: r.get::<_, i64>(13)? != 0,
                    caption: r.get(14)?,
                    title: r.get(15)?,
                    device_id: r.get(16)?,
                    camera_pos: r.get(17)?,
                    latitude: r.get(18)?,
                    longitude: r.get(19)?,
                    subtitles_path: resolve_abs(archive_root, &sub),
                    reactions_count: r.get(21)?,
                    is_archived: r.get::<_, i64>(22)? != 0,
                    is_draft: r.get::<_, i64>(23)? != 0,
                    is_bookmarked: r.get::<_, i64>(24)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    (items, total)
}

pub fn load_activity_scoped(
    conn: &Connection,
    archive_root: &str,
    kinds: &[&str],
    search: &str,
    scope: DateScope,
    collection_filter: Option<&str>,
    limit: i64,
    offset: i64,
) -> (Vec<ActivityItem>, i64) {
    let (exact, df, dt) = scope.bounds();
    let mut conds: Vec<String> = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    if !kinds.is_empty() {
        let ph = vec!["?"; kinds.len()].join(",");
        conds.push(format!("a.kind IN ({ph})"));
        for k in kinds {
            vals.push((*k).to_string().into());
        }
    }
    if let Some(d) = exact {
        conds.push("a.day_int = ?".into());
        vals.push(d.into());
    } else {
        if let Some(a) = df {
            conds.push("a.day_int >= ?".into());
            vals.push(a.into());
        }
        if let Some(b) = dt {
            conds.push("a.day_int > 0 AND a.day_int <= ?".into());
            vals.push(b.into());
        }
    }
    if let Some(col) = collection_filter
        && !col.is_empty()
        && col != "All"
    {
        conds.push("a.collection = ?".into());
        vals.push(col.to_string().into());
    }
    let q = search.trim();
    if !q.is_empty() {
        let like = format!("%{q}%");
        conds.push("(a.actor LIKE ? OR a.title LIKE ? OR a.body LIKE ? OR a.hashtags LIKE ? OR a.collection LIKE ? OR a.url LIKE ?)".into());
        for _ in 0..6 {
            vals.push(like.clone().into());
        }
    }
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let count_sql = format!("SELECT COUNT(*) FROM activity a {where_sql}");
    let total = conn
        .query_row(&count_sql, params_from_iter(vals.clone()), |r| r.get(0))
        .unwrap_or(0);

    let sql = format!(
        "SELECT a.id, a.kind, a.actor, a.title, a.body, a.extra_json, a.url, a.media_path,
                a.collection, a.hashtags, a.ts_sec, a.day_int, a.hour_of_day,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM activity a
         LEFT JOIN bookmarks b ON b.entity_type='activity' AND b.entity_id=a.id
         {where_sql}
         ORDER BY a.ts_sec DESC, a.id DESC
         LIMIT ? OFFSET ?"
    );
    vals.push(limit.into());
    vals.push(offset.into());

    let items = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(7)?;
                Ok(ActivityItem {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    actor: r.get(2)?,
                    title: r.get(3)?,
                    body: r.get(4)?,
                    extra_json: r.get(5)?,
                    url: r.get(6)?,
                    media_path: resolve_abs(archive_root, &rel),
                    collection: r.get(8)?,
                    hashtags: r.get(9)?,
                    ts_sec: r.get(10)?,
                    day_int: r.get(11)?,
                    hour_of_day: r.get(12)?,
                    is_bookmarked: r.get::<_, i64>(13)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    (items, total)
}

pub fn load_threads_scoped(
    conn: &Connection,
    category: Option<&str>,
    search: &str,
    sort_by_count: bool,
    only_media: bool,
    only_audio: bool,
    only_groups: bool,
    scope: DateScope,
    limit: i64,
) -> Vec<ThreadSummary> {
    let mut conds: Vec<String> = Vec::new();
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();

    if let Some(cat) = category
        && cat != "all"
    {
        conds.push("t.category = ?".into());
        vals.push(cat.to_string().into());
    }
    let q = search.trim().to_lowercase();
    if !q.is_empty() {
        conds.push("(t.title_norm LIKE ? OR t.participants_json LIKE ?)".into());
        let like = format!("%{q}%");
        vals.push(like.clone().into());
        vals.push(like.into());
    }
    if only_media {
        conds.push("t.media_count > 0".into());
    }
    if only_audio {
        conds.push("t.audio_count > 0".into());
    }
    if only_groups {
        conds.push("t.is_group = 1".into());
    }

    let (exact, df, dt) = scope.bounds();
    if let Some(d) = exact {
        conds.push("EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = t.id AND m.day_int = ?)".into());
        vals.push(d.into());
    } else if let (Some(a), Some(b)) = (df, dt) {
        conds.push("t.last_day >= ? AND t.first_day > 0 AND t.first_day <= ?".into());
        vals.push(a.into());
        vals.push(b.into());
        conds.push("EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = t.id AND m.day_int BETWEEN ? AND ?)".into());
        vals.push(a.into());
        vals.push(b.into());
    } else if let Some(b) = dt {
        conds.push("t.first_day > 0 AND t.first_day <= ?".into());
        vals.push(b.into());
    }

    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let order = if sort_by_count {
        "COALESCE(tt.is_pinned,0) DESC, t.message_count DESC, t.last_ts DESC"
    } else {
        "COALESCE(tt.is_pinned,0) DESC, t.last_ts DESC"
    };
    let sql = format!(
        "SELECT t.id, t.folder_key, t.category, t.title, t.is_group, t.participants_json,
                t.message_count, t.media_count, t.audio_count, t.link_count,
                t.first_ts, t.last_ts, t.first_day, t.last_day, t.last_preview, t.last_sender,
                COALESCE(tt.is_pinned, 0)
         FROM threads t
         LEFT JOIN thread_tags tt ON tt.thread_id = t.id
         {where_sql}
         ORDER BY {order}
         LIMIT ?"
    );
    vals.push(limit.into());

    let mut threads: Vec<ThreadSummary> = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let pjson: String = r.get(5)?;
                Ok(ThreadSummary {
                    id: r.get(0)?,
                    folder_key: r.get(1)?,
                    category: r.get(2)?,
                    title: r.get(3)?,
                    is_group: r.get::<_, i64>(4)? != 0,
                    participants: serde_json::from_str(&pjson).unwrap_or_default(),
                    message_count: r.get(6)?,
                    media_count: r.get(7)?,
                    audio_count: r.get(8)?,
                    link_count: r.get(9)?,
                    first_ts: r.get(10)?,
                    last_ts: r.get(11)?,
                    first_day: r.get(12)?,
                    last_day: r.get(13)?,
                    last_preview: r.get(14)?,
                    last_sender: r.get(15)?,
                    is_pinned: r.get::<_, i64>(16)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();

    // Update previews/counts for non-AllHistory scopes so no future spoilers leak!
    if let Some(hi) = exact.or(dt) {
        let mut stmt = conn
            .prepare(
                "SELECT text, sender, msg_kind, ts_sec FROM messages
                 WHERE thread_id = ?1 AND day_int > 0 AND day_int <= ?2
                 ORDER BY ts_sec DESC, id DESC LIMIT 1",
            )
            .ok();
        let mut cnt_stmt = if let Some(d) = exact {
            let _ = d;
            conn.prepare("SELECT COUNT(*) FROM messages WHERE thread_id = ?1 AND day_int = ?2").ok()
        } else if df.is_some() {
            conn.prepare("SELECT COUNT(*) FROM messages WHERE thread_id = ?1 AND day_int BETWEEN ?2 AND ?3").ok()
        } else {
            None
        };
        for t in &mut threads {
            if let Some(ref mut s) = stmt
                && let Ok((txt, snd, kind, ts)) = s.query_row(params![t.id, hi], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
                })
            {
                t.last_ts = ts;
                t.last_sender = snd;
                t.last_preview = if !txt.is_empty() { txt } else { format!("[{kind}]") };
            }
            if let Some(d) = exact
                && let Some(ref mut cs) = cnt_stmt
                && let Ok(c) = cs.query_row(params![t.id, d], |r| r.get::<_, i64>(0))
            {
                t.message_count = c;
            } else if let (Some(a), Some(b)) = (df, dt)
                && let Some(ref mut cs) = cnt_stmt
                && let Ok(c) = cs.query_row(params![t.id, a, b], |r| r.get::<_, i64>(0))
            {
                t.message_count = c;
            }
        }
    }
    threads
}

pub fn load_daily_stats_scoped(conn: &Connection, scope: DateScope) -> Vec<DayStats> {
    let (_, df, dt) = scope.bounds();
    let (where_sql, vals): (&str, Vec<rusqlite::types::Value>) = match (scope, df, dt) {
        (DateScope::SingleDay(d), _, _) => ("WHERE day_int = ?", vec![d.into()]),
        (_, Some(a), Some(b)) => ("WHERE day_int BETWEEN ? AND ?", vec![a.into(), b.into()]),
        (_, _, Some(b)) => ("WHERE day_int >= 20100101 AND day_int <= ?", vec![b.into()]),
        _ => ("WHERE day_int >= 20100101 AND day_int <= 20350101", Vec::new()),
    };
    let sql = format!(
        "SELECT day_int, msgs_sent, msgs_recv, active_threads, stories, posts, archived_posts,
                comments, saved, story_likes, story_views, story_interactions, logins, searches,
                profile_changes, media_files, total_events
         FROM daily_stats {where_sql} ORDER BY day_int ASC"
    );
    conn.prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), map_day_stats)
                .ok()
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default()
}

pub fn load_on_this_day_all_years(conn: &Connection, archive_root: &str, month: u32, day: u32) -> (Vec<DayStats>, Vec<StoryItem>) {
    let md = month as i32 * 100 + day as i32;
    let stats = conn
        .prepare(
            "SELECT day_int, msgs_sent, msgs_recv, active_threads, stories, posts, archived_posts,
                    comments, saved, story_likes, story_views, story_interactions, logins, searches,
                    profile_changes, media_files, total_events
             FROM daily_stats WHERE (day_int % 10000) = ?1 AND total_events > 0
             ORDER BY day_int DESC",
        )
        .ok()
        .and_then(|mut s| {
            s.query_map(params![md], map_day_stats).ok().map(|it| it.flatten().collect())
        })
        .unwrap_or_default();

    let stories = conn
        .prepare(
            "SELECT s.id, s.media_id, s.media_rel_path, s.media_kind, s.title, s.caption,
                    s.device_id, s.camera_pos, s.source_type, s.music_genre, s.reactions_count,
                    s.ts_sec, s.day_int, s.hour_of_day, 0
             FROM stories s WHERE (s.day_int % 10000) = ?1 ORDER BY s.day_int DESC LIMIT 20",
        )
        .ok()
        .and_then(|mut s| {
            s.query_map(params![md], |r| {
                let rel: String = r.get(2)?;
                Ok(StoryItem {
                    id: r.get(0)?,
                    media_id: r.get(1)?,
                    abs_path: resolve_abs(archive_root, &rel),
                    media_kind: r.get(3)?,
                    title: r.get(4)?,
                    caption: r.get(5)?,
                    device_id: r.get(6)?,
                    camera_pos: r.get(7)?,
                    source_type: r.get(8)?,
                    music_genre: r.get(9)?,
                    reactions_count: r.get(10)?,
                    ts_sec: r.get(11)?,
                    day_int: r.get(12)?,
                    hour_of_day: r.get(13)?,
                    is_bookmarked: false,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    (stats, stories)
}

pub fn load_messages_page_scoped(
    conn: &Connection,
    archive_root: &str,
    thread_id: i64,
    before_cursor: Option<(i64, i64)>,
    kind_filter: Option<&str>,
    search: &str,
    scope: DateScope,
    limit: i64,
) -> Vec<MessageRow> {
    let mut conds: Vec<String> = vec!["m.thread_id = ?".into()];
    let mut vals: Vec<rusqlite::types::Value> = vec![thread_id.into()];

    if let Some((bts, bid)) = before_cursor {
        conds.push("(m.ts_sec < ? OR (m.ts_sec = ? AND m.id < ?))".into());
        vals.push(bts.into());
        vals.push(bts.into());
        vals.push(bid.into());
    }
    if let Some(k) = kind_filter
        && k != "all"
    {
        if k == "media" {
            conds.push("m.msg_kind IN ('photo','video','gif','sticker')".into());
        } else {
            conds.push("m.msg_kind = ?".into());
            vals.push(k.to_string().into());
        }
    }
    let (exact, df, dt) = scope.bounds();
    if let Some(d) = exact {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else {
        if let Some(a) = df {
            conds.push("m.day_int >= ?".into());
            vals.push(a.into());
        }
        if let Some(b) = dt {
            conds.push("m.day_int > 0 AND m.day_int <= ?".into());
            vals.push(b.into());
        }
    }
    let q = search.trim();
    if !q.is_empty() {
        let like = format!("%{q}%");
        conds.push("(m.text LIKE ? OR m.share_title LIKE ? OR m.share_owner LIKE ? OR m.sender LIKE ?)".into());
        for _ in 0..4 {
            vals.push(like.clone().into());
        }
    }

    let sql = format!(
        "SELECT m.id, m.thread_id, t.title, m.sender, m.is_me, m.text, m.msg_kind,
                m.media_path, m.media_id, m.share_title, m.share_owner, m.share_url,
                m.reactions, m.call_info, m.ts_sec, m.day_int, m.hour_of_day,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM messages m
         JOIN threads t ON t.id = m.thread_id
         LEFT JOIN bookmarks b ON b.entity_type='message' AND b.entity_id=m.id
         WHERE {}
         ORDER BY m.ts_sec DESC, m.id DESC
         LIMIT ?",
        conds.join(" AND ")
    );
    vals.push(limit.into());

    let mut rows: Vec<MessageRow> = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| map_message_row(r, archive_root))
                .ok()
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    rows.reverse();
    rows
}

pub fn load_reels_videos_scoped(
    conn: &Connection,
    archive_root: &str,
    source_filter: &str,
    scope: DateScope,
    limit: i64,
) -> Vec<MediaItem> {
    let filter_sql = match source_filter {
        "stories" => "m.source_cat='story'",
        "posts" => "m.source_cat IN ('post','archived_post','other_content')",
        "dm" => "m.source_cat='dm_video'",
        _ => "m.media_kind='video'",
    };
    let mut conds = vec![
        filter_sql.to_string(),
        "m.media_kind='video'".to_string(),
        "m.source_cat != 'dm_audio'".to_string(),
    ];
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    let (exact, df, dt) = scope.bounds();
    if let Some(d) = exact {
        conds.push("m.day_int = ?".into());
        vals.push(d.into());
    } else {
        if let Some(a) = df {
            conds.push("m.day_int >= ?".into());
            vals.push(a.into());
        }
        if let Some(b) = dt {
            conds.push("m.day_int > 0 AND m.day_int <= ?".into());
            vals.push(b.into());
        }
    }
    vals.push(limit.into());
    let sql = format!(
        "SELECT m.id, m.rel_path, m.basename, m.source_cat, m.media_kind, m.mime, m.size_bytes,
                m.width, m.height, m.duration_ms, m.ts_sec, m.day_int, m.is_linked, m.is_extless,
                m.caption, m.title, m.device_id, m.camera_pos, m.latitude, m.longitude,
                m.subtitles_path, m.reactions_count, m.is_archived, m.is_draft,
                CASE WHEN b.id IS NOT NULL THEN 1 ELSE 0 END
         FROM media m
         LEFT JOIN bookmarks b ON b.entity_type='media' AND b.entity_id=m.id
         WHERE {}
         ORDER BY m.ts_sec DESC, m.id DESC
         LIMIT ?",
        conds.join(" AND ")
    );
    conn.prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map(params_from_iter(vals), |r| {
                let rel: String = r.get(1)?;
                let sub: String = r.get(20)?;
                Ok(MediaItem {
                    id: r.get(0)?,
                    abs_path: resolve_abs(archive_root, &rel),
                    rel_path: rel,
                    basename: r.get(2)?,
                    source_cat: r.get(3)?,
                    media_kind: r.get(4)?,
                    mime: r.get(5)?,
                    size_bytes: r.get(6)?,
                    width: r.get(7)?,
                    height: r.get(8)?,
                    duration_ms: r.get(9)?,
                    ts_sec: r.get(10)?,
                    day_int: r.get(11)?,
                    is_linked: r.get::<_, i64>(12)? != 0,
                    is_extless: r.get::<_, i64>(13)? != 0,
                    caption: r.get(14)?,
                    title: r.get(15)?,
                    device_id: r.get(16)?,
                    camera_pos: r.get(17)?,
                    latitude: r.get(18)?,
                    longitude: r.get(19)?,
                    subtitles_path: resolve_abs(archive_root, &sub),
                    reactions_count: r.get(21)?,
                    is_archived: r.get::<_, i64>(22)? != 0,
                    is_draft: r.get::<_, i64>(23)? != 0,
                    is_bookmarked: r.get::<_, i64>(24)? != 0,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default()
}
