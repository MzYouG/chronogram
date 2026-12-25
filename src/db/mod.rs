pub mod gallery;
pub mod queries;
pub mod schema;
pub mod search_engine;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use std::path::Path;

pub fn open_writer(db_path: &Path) -> Result<Connection> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let conn = Connection::open(db_path).with_context(|| format!("open sqlite {}", db_path.display()))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA temp_store=MEMORY;
         PRAGMA cache_size=-48000;
         PRAGMA mmap_size=67108864;
         PRAGMA busy_timeout=5000;",
    )?;
    conn.execute_batch(schema::SCHEMA_SQL)?;
    let _ = conn.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES('schema_version', ?1)",
        params![schema::SCHEMA_VERSION],
    );
    Ok(conn)
}

pub fn open_reader(db_path: &Path) -> Result<Connection> {
    let conn = Connection::open(db_path).with_context(|| format!("open sqlite reader {}", db_path.display()))?;
    // Modest cache tuned for low-end laptops (16 MB page cache, 64 MB mmap)
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA temp_store=MEMORY;
         PRAGMA cache_size=-16000;
         PRAGMA mmap_size=67108864;
         PRAGMA busy_timeout=3000;
         PRAGMA query_only=OFF;
         CREATE INDEX IF NOT EXISTS idx_msg_kind_ts ON messages(msg_kind, ts_sec DESC, is_me);
         CREATE INDEX IF NOT EXISTS idx_msg_media ON messages(media_id, is_me, msg_kind) WHERE media_id IS NOT NULL;
         DROP INDEX IF EXISTS idx_msg_sender_media;
         CREATE INDEX IF NOT EXISTS idx_msg_sender_media_v2 ON messages(is_me, sender, msg_kind, media_path) WHERE media_id IS NOT NULL;
         CREATE INDEX IF NOT EXISTS idx_media_cover ON media(media_kind, is_linked, ts_sec DESC, id DESC);",
    )?;
    Ok(conn)
}

pub fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES(?1, ?2)",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0))
        .ok()
}

pub fn is_archive_indexed(db_path: &Path) -> bool {
    if !db_path.exists() {
        return false;
    }
    let Ok(conn) = open_reader(db_path) else {
        return false;
    };
    let ver = get_meta(&conn, "schema_version");
    if ver.as_deref() != Some(schema::SCHEMA_VERSION) {
        return false;
    }
    let done = get_meta(&conn, "last_indexed_at");
    done.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0) > 0
}

pub fn rebuild_derived_tables(conn: &Connection) -> Result<()> {
    // Rebuild thread aggregates for fast browsing
    conn.execute_batch(
        "
        DELETE FROM daily_stats;
        WITH all_days AS (
            SELECT day_int,
                   SUM(CASE WHEN is_me=1 THEN 1 ELSE 0 END) AS msgs_sent,
                   SUM(CASE WHEN is_me=0 THEN 1 ELSE 0 END) AS msgs_recv,
                   COUNT(DISTINCT thread_id) AS active_threads,
                   0 AS stories, 0 AS posts, 0 AS archived_posts,
                   0 AS comments, 0 AS saved, 0 AS story_likes, 0 AS story_views,
                   0 AS story_interactions, 0 AS logins, 0 AS searches,
                   0 AS profile_changes, 0 AS media_files
            FROM messages WHERE day_int > 0 GROUP BY day_int
            UNION ALL
            SELECT day_int, 0,0,0, COUNT(*),0,0,0,0,0,0,0,0,0,0,0
            FROM stories WHERE day_int > 0 GROUP BY day_int
            UNION ALL
            SELECT day_int, 0,0,0,0,
                   SUM(CASE WHEN is_archived=0 AND post_kind IN ('post','other_content','profile_photo','instant') THEN 1 ELSE 0 END),
                   SUM(CASE WHEN is_archived=1 OR post_kind='archived_post' THEN 1 ELSE 0 END),
                   0,0,0,0,0,0,0,0,0
            FROM posts WHERE day_int > 0 GROUP BY day_int
            UNION ALL
            SELECT day_int, 0,0,0,0,0,0,
                   SUM(CASE WHEN kind IN ('comment_post','comment_reel','liked_comment','hype') THEN 1 ELSE 0 END),
                   SUM(CASE WHEN kind IN ('saved_post','saved_collection','saved_music') THEN 1 ELSE 0 END),
                   SUM(CASE WHEN kind='story_like' THEN 1 ELSE 0 END),
                   SUM(CASE WHEN kind='story_view' THEN 1 ELSE 0 END),
                   SUM(CASE WHEN kind IN ('poll','question','quiz','countdown','emoji_slider','emoji_story_reaction','avatar_story_reaction','story_sticker_reaction','question_media','question_music') THEN 1 ELSE 0 END),
                   SUM(CASE WHEN kind IN ('login','logout') THEN 1 ELSE 0 END),
                   SUM(CASE WHEN kind IN ('search_profile','search_word','search_recent') THEN 1 ELSE 0 END),
                   0,0
            FROM activity WHERE day_int > 0 GROUP BY day_int
            UNION ALL
            SELECT day_int, 0,0,0,0,0,0,0,0,0,0,0,0,0, COUNT(*), 0
            FROM profile_changes WHERE day_int > 0 GROUP BY day_int
            UNION ALL
            SELECT day_int, 0,0,0,0,0,0,0,0,0,0,0,0,0,0, COUNT(*)
            FROM media WHERE day_int > 0 GROUP BY day_int
        )
        INSERT INTO daily_stats(
            day_int, msgs_sent, msgs_recv, active_threads, stories, posts, archived_posts,
            comments, saved, story_likes, story_views, story_interactions, logins, searches,
            profile_changes, media_files, total_events
        )
        SELECT day_int,
               SUM(msgs_sent), SUM(msgs_recv), MAX(active_threads), SUM(stories), SUM(posts),
               SUM(archived_posts), SUM(comments), SUM(saved), SUM(story_likes), SUM(story_views),
               SUM(story_interactions), SUM(logins), SUM(searches), SUM(profile_changes),
               SUM(media_files),
               SUM(msgs_sent + msgs_recv + stories + posts + archived_posts + comments + saved + story_likes + story_views + story_interactions + logins + searches + profile_changes)
        FROM all_days
        GROUP BY day_int;

        DELETE FROM hour_dow_stats;
        INSERT INTO hour_dow_stats(dow, hour, msgs, stories, comments, story_likes, saved, total)
        SELECT dow, hour_of_day, COUNT(*), 0, 0, 0, 0, COUNT(*)
        FROM messages WHERE day_int > 0 AND hour_of_day BETWEEN 0 AND 23 AND dow BETWEEN 0 AND 6
        GROUP BY dow, hour_of_day;
        "
    )?;

    // Compute min/max dates
    let (first_day, last_day): (i32, i32) = conn
        .query_row(
            "SELECT COALESCE(MIN(day_int), 0), COALESCE(MAX(day_int), 0) FROM daily_stats WHERE day_int >= 20100101 AND day_int <= 20350101",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap_or((0, 0));
    set_meta(conn, "first_day_int", &first_day.to_string())?;
    set_meta(conn, "last_day_int", &last_day.to_string())?;

    // Rebuild external-content FTS5 indexes in bulk (blazing fast)
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_msg_kind_ts ON messages(msg_kind, ts_sec DESC, is_me);
         CREATE INDEX IF NOT EXISTS idx_msg_media ON messages(media_id, is_me, msg_kind) WHERE media_id IS NOT NULL;
         DROP INDEX IF EXISTS idx_msg_sender_media;
         CREATE INDEX IF NOT EXISTS idx_msg_sender_media_v2 ON messages(is_me, sender, msg_kind, media_path) WHERE media_id IS NOT NULL;
         CREATE INDEX IF NOT EXISTS idx_media_cover ON media(media_kind, is_linked, ts_sec DESC, id DESC);
         INSERT INTO messages_fts(messages_fts) VALUES('rebuild');
         INSERT INTO activity_fts(activity_fts) VALUES('rebuild');
         INSERT INTO posts_fts(posts_fts) VALUES('rebuild');
         ANALYZE;",
    )?;
    Ok(())
}

pub fn reset_content_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM indexed_files;
         DELETE FROM profile_changes;
         DELETE FROM media;
         DELETE FROM posts;
         DELETE FROM stories;
         DELETE FROM threads;
         DELETE FROM messages;
         DELETE FROM activity;
         DELETE FROM connections;
         DELETE FROM daily_stats;
         DELETE FROM hour_dow_stats;",
    )?;
    Ok(())
}
