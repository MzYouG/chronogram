pub mod activity;
pub mod html;
pub mod json;
pub mod media_content;
pub mod messages;
pub mod profile;

use crate::db::{open_writer, rebuild_derived_tables, reset_content_tables, set_meta};
use crate::models::IngestProgress;
use anyhow::{Context, Result};
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct IngestReport {
    pub elapsed_ms: u64,
    pub threads: usize,
    pub messages: usize,
    pub stories: usize,
    pub posts: usize,
    pub vault_media: usize,
    pub activities: usize,
    pub connections: usize,
}

pub fn ingest_archive<F>(
    archive_root: &Path,
    db_path: &Path,
    force_rebuild: bool,
    mut progress: F,
) -> Result<IngestReport>
where
    F: FnMut(IngestProgress),
{
    let t0 = Instant::now();
    anyhow::ensure!(
        archive_root.is_dir(),
        "Archive path is not a directory: {}",
        archive_root.display()
    );

    let mut conn = open_writer(db_path).context("open writer db")?;

    if !force_rebuild && crate::db::is_archive_indexed(db_path) {
        progress(IngestProgress {
            stage: "Ready".into(),
            current: 1,
            total: 1,
            detail: "Loaded cached index".into(),
            done: true,
            error: None,
        });
        return Ok(IngestReport {
            elapsed_ms: t0.elapsed().as_millis() as u64,
            threads: 0,
            messages: 0,
            stories: 0,
            posts: 0,
            vault_media: 0,
            activities: 0,
            connections: 0,
        });
    }

    progress(IngestProgress {
        stage: "Preparing database".into(),
        current: 0,
        total: 6,
        detail: "Clearing old index tables...".into(),
        ..Default::default()
    });
    reset_content_tables(&conn)?;
    set_meta(&conn, "archive_root", &archive_root.to_string_lossy())?;

    if json::is_json_export(archive_root) {
        progress(IngestProgress {
            stage: "Parsing JSON export".into(),
            current: 1,
            total: 4,
            detail: "Reading Instagram JSON archive...".into(),
            ..Default::default()
        });
        let (threads, msgs) = json::parse_json_export(&mut conn, archive_root)?;
        let vault_media = media_content::scan_media_vault(&conn, archive_root)?;
        progress(IngestProgress {
            stage: "Building search index".into(),
            current: 3,
            total: 4,
            detail: "Computing daily stats & FTS5...".into(),
            ..Default::default()
        });
        rebuild_derived_tables(&conn)?;
        let elapsed_ms = t0.elapsed().as_millis() as u64;
        set_meta(&conn, "last_indexed_at", &chrono::Utc::now().timestamp().to_string())?;
        set_meta(&conn, "total_parse_ms", &elapsed_ms.to_string())?;
        progress(IngestProgress {
            stage: "Done".into(),
            current: 4,
            total: 4,
            detail: format!("Indexed {msgs} messages in {elapsed_ms} ms"),
            done: true,
            error: None,
        });
        return Ok(IngestReport {
            elapsed_ms,
            threads,
            messages: msgs,
            stories: 0,
            posts: 0,
            vault_media,
            activities: 0,
            connections: 0,
        });
    }

    set_meta(&conn, "export_format", "html")?;

    // Stage 1: Media resolver index
    progress(IngestProgress {
        stage: "Mapping media files".into(),
        current: 1,
        total: 6,
        detail: "Indexing root & nested media folders...".into(),
        ..Default::default()
    });
    let resolver = html::MediaResolver::new(archive_root);

    // Stage 2: Profile & change history
    progress(IngestProgress {
        stage: "Parsing profile".into(),
        current: 2,
        total: 6,
        detail: "Reading profile info & Time Machine change log...".into(),
        ..Default::default()
    });
    let owner = profile::parse_profile(&conn, archive_root, &resolver)?;

    // Stage 3: Stories & posts
    progress(IngestProgress {
        stage: "Parsing stories & posts".into(),
        current: 3,
        total: 6,
        detail: "Merging stories with insights & parsing posts...".into(),
        ..Default::default()
    });
    let tx = conn.transaction()?;
    let (stories, posts) = media_content::parse_stories_and_posts(&tx, archive_root, &resolver)?;
    tx.commit()?;

    // Stage 4: Direct Messages (parallel chunked streaming)
    let (threads, msgs) =
        messages::parse_and_insert_messages(&mut conn, archive_root, &owner.aliases, |cur, tot, msg| {
            progress(IngestProgress {
                stage: "Parsing direct messages".into(),
                current: cur,
                total: tot.max(1),
                detail: msg.to_string(),
                ..Default::default()
            });
        })?;

    // Stage 5: Activity, Connections, Searches, Logins, Story Interactions
    progress(IngestProgress {
        stage: "Parsing activity & social graph".into(),
        current: 4,
        total: 6,
        detail: "Comments, saved, story likes, polls, followers, logins...".into(),
        ..Default::default()
    });
    let (activities, connections) =
        activity::parse_all_activity_and_connections(&mut conn, archive_root)?;

    // Stage 6: Disk media vault scan (catches extensionless / unlinked photos!)
    progress(IngestProgress {
        stage: "Scanning media vault".into(),
        current: 5,
        total: 6,
        detail: "Detecting unreferenced & extensionless media via magic bytes...".into(),
        ..Default::default()
    });
    let tx_v = conn.transaction()?;
    let vault_media = media_content::scan_media_vault(&tx_v, archive_root)?;
    tx_v.commit()?;

    // Stage 7: Daily stats, usage clock, FTS5 indexes
    progress(IngestProgress {
        stage: "Building search index".into(),
        current: 6,
        total: 6,
        detail: "Computing 10-year daily heatmap & FTS5 full-text index...".into(),
        ..Default::default()
    });
    rebuild_derived_tables(&conn)?;

    let files_indexed: i64 = conn
        .query_row("SELECT COUNT(*) FROM indexed_files", [], |r| r.get(0))
        .unwrap_or(0);
    let elapsed_ms = t0.elapsed().as_millis() as u64;
    set_meta(&conn, "last_indexed_at", &chrono::Utc::now().timestamp().to_string())?;
    set_meta(&conn, "total_parse_ms", &elapsed_ms.to_string())?;
    set_meta(&conn, "files_indexed", &files_indexed.to_string())?;
    set_meta(&conn, "files_skipped", "0")?;

    progress(IngestProgress {
        stage: "Complete".into(),
        current: 6,
        total: 6,
        detail: format!(
            "Indexed {msgs} msgs, {stories} stories, {posts} posts, {activities} activity rows in {:.2}s",
            elapsed_ms as f64 / 1000.0
        ),
        done: true,
        error: None,
    });

    Ok(IngestReport {
        elapsed_ms,
        threads,
        messages: msgs,
        stories,
        posts,
        vault_media,
        activities,
        connections,
    })
}
