use crate::models::*;
use rusqlite::{Connection, params, params_from_iter};
use std::path::Path;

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

const SQL_IG_CAMERA: &str = "(EXISTS (SELECT 1 FROM stories s WHERE s.media_id = m.id AND s.source_type IN ('3','ANDROID_ADVANCED_CAMERA')) OR m.camera_pos IN ('front','back'))";
const SQL_UPLOADED: &str = "EXISTS (SELECT 1 FROM stories s WHERE s.media_id = m.id AND s.source_type IN ('4','ANDROID_GALLERY','ANDROID_SHARE_INTENT','LIBRARY'))";
const SQL_APP_EFFECTS: &str = "EXISTS (SELECT 1 FROM stories s WHERE s.media_id = m.id AND s.source_type = '6')";
const SQL_RESHARE: &str = "EXISTS (SELECT 1 FROM stories s WHERE s.media_id = m.id AND s.source_type IN ('feed_reshare','reel_reshare'))";
const SQL_YOUR_ALL: &str = "(m.source_cat IN ('story','post','archived_post','other_content','profile_photo','instant') OR EXISTS (SELECT 1 FROM messages ms WHERE ms.media_id = m.id AND ms.is_me = 1))";
const SQL_DM_SENT_VID: &str = "EXISTS (SELECT 1 FROM messages ms WHERE ms.media_id = m.id AND ms.is_me = 1 AND ms.msg_kind = 'video')";
const SQL_DM_SENT_PHO: &str = "EXISTS (SELECT 1 FROM messages ms WHERE ms.media_id = m.id AND ms.is_me = 1 AND ms.msg_kind = 'photo')";

fn push_scope_conds(
    conds: &mut Vec<String>,
    vals: &mut Vec<rusqlite::types::Value>,
    scope: DateScope,
    year_filter: Option<i32>,
) {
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
    if let Some(y) = year_filter {
        conds.push("m.day_int >= ? AND m.day_int <= ?".into());
        vals.push((y * 10000 + 101).into());
        vals.push((y * 10000 + 1231).into());
    }
}

fn push_album_conds(
    conds: &mut Vec<String>,
    vals: &mut Vec<rusqlite::types::Value>,
    album: &GalleryAlbumKind,
) {
    match album {
        GalleryAlbumKind::AllMedia => {}
        GalleryAlbumKind::Photos => conds.push("m.media_kind IN ('image','gif')".into()),
        GalleryAlbumKind::Videos => conds.push("m.media_kind = 'video'".into()),
        GalleryAlbumKind::VoiceNotes => conds.push("m.media_kind = 'audio'".into()),
        GalleryAlbumKind::GifsStickers => conds.push("m.source_cat IN ('dm_gif','sticker') OR m.media_kind = 'gif'".into()),
        GalleryAlbumKind::Posts => conds.push("m.source_cat IN ('post','other_content','profile_photo','instant')".into()),
        GalleryAlbumKind::Archived => conds.push("(m.source_cat = 'archived_post' OR m.is_archived = 1)".into()),
        GalleryAlbumKind::Stories => conds.push("m.source_cat = 'story'".into()),
        GalleryAlbumKind::ResharedStories => conds.push(SQL_RESHARE.into()),
        GalleryAlbumKind::UnlinkedVault => conds.push("m.is_linked = 0".into()),
        GalleryAlbumKind::Extless => conds.push("m.is_extless = 1".into()),
        GalleryAlbumKind::Favorites => conds.push("EXISTS (SELECT 1 FROM bookmarks b WHERE b.entity_type = 'media' AND b.entity_id = m.id)".into()),
        GalleryAlbumKind::YourAll => conds.push(SQL_YOUR_ALL.into()),
        GalleryAlbumKind::YourIgCameraVideos => {
            conds.push("m.media_kind = 'video'".into());
            conds.push(SQL_IG_CAMERA.into());
        }
        GalleryAlbumKind::YourIgCameraPhotos => {
            conds.push("m.media_kind IN ('image','gif')".into());
            conds.push(SQL_IG_CAMERA.into());
        }
        GalleryAlbumKind::YourUploadedVideos => {
            conds.push("m.media_kind = 'video'".into());
            conds.push(SQL_UPLOADED.into());
        }
        GalleryAlbumKind::YourUploadedPhotos => {
            conds.push("m.media_kind IN ('image','gif')".into());
            conds.push(SQL_UPLOADED.into());
        }
        GalleryAlbumKind::YourAppEffectsVideos => {
            conds.push("m.media_kind = 'video'".into());
            conds.push(SQL_APP_EFFECTS.into());
        }
        GalleryAlbumKind::YourDmSentVideos => conds.push(SQL_DM_SENT_VID.into()),
        GalleryAlbumKind::YourDmSentPhotos => conds.push(SQL_DM_SENT_PHO.into()),
        GalleryAlbumKind::Year(y) => {
            conds.push("m.day_int >= ? AND m.day_int <= ?".into());
            vals.push((*y * 10000 + 101).into());
            vals.push((*y * 10000 + 1231).into());
        }
        GalleryAlbumKind::Person { sender, is_me } => {
            if *is_me {
                conds.push(SQL_YOUR_ALL.into());
            } else {
                conds.push("EXISTS (SELECT 1 FROM messages ms WHERE ms.media_id = m.id AND ms.sender = ? AND ms.is_me = 0)".into());
                vals.push(sender.clone().into());
            }
        }
    }
}

pub fn classify_provenance(source_type: &str, camera_pos: &str, source_cat: &str, is_me_msg: bool, has_msg: bool) -> MediaProvenance {
    if matches!(source_type, "3" | "ANDROID_ADVANCED_CAMERA") || matches!(camera_pos, "front" | "back") {
        MediaProvenance::IgCamera
    } else if matches!(source_type, "4" | "ANDROID_GALLERY" | "ANDROID_SHARE_INTENT" | "LIBRARY") {
        MediaProvenance::Uploaded
    } else if source_type == "6" {
        MediaProvenance::AppEffects
    } else if matches!(source_type, "feed_reshare" | "reel_reshare") {
        MediaProvenance::Reshare
    } else if has_msg && is_me_msg {
        MediaProvenance::DmSent
    } else if has_msg {
        MediaProvenance::DmReceived
    } else if source_cat == "dm_video" || source_cat == "dm_photo" || source_cat == "dm_audio" {
        MediaProvenance::DmReceived
    } else {
        MediaProvenance::Unknown
    }
}

fn build_album_summary(
    conn: &Connection,
    archive_root: &str,
    kind: GalleryAlbumKind,
    title: &str,
    subtitle: &str,
    scope: DateScope,
) -> GalleryAlbumSummary {
    let mut conds = Vec::new();
    let mut vals = Vec::new();
    push_album_conds(&mut conds, &mut vals, &kind);
    push_scope_conds(&mut conds, &mut vals, scope, None);
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let stats_sql = format!(
        "SELECT COUNT(*), COALESCE(SUM(m.size_bytes), 0) FROM media m {where_sql}"
    );
    let (count, bytes): (i64, i64) = conn
        .query_row(&stats_sql, params_from_iter(vals.clone()), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap_or((0, 0));

    let (cover_path, cover_is_video) = if count > 0 {
        let mut c_conds = conds.clone();
        c_conds.push("m.media_kind IN ('image','video','gif')".into());
        c_conds.push("m.source_cat != 'dm_audio'".into());
        c_conds.push("m.rel_path NOT LIKE '%/audio/%'".into());
        let cw = format!("WHERE {}", c_conds.join(" AND "));
        let cover_sql = format!(
            "SELECT m.rel_path, m.media_kind FROM media m {cw} ORDER BY m.is_linked DESC, m.ts_sec DESC, m.id DESC LIMIT 1"
        );
        conn.query_row(&cover_sql, params_from_iter(vals), |r| {
            let rel: String = r.get(0)?;
            let mk: String = r.get(1)?;
            Ok((resolve_abs(archive_root, &rel), mk == "video"))
        })
        .unwrap_or_default()
    } else {
        (String::new(), false)
    };

    GalleryAlbumSummary {
        kind,
        title: title.to_string(),
        subtitle: subtitle.to_string(),
        count,
        bytes,
        cover_path,
        cover_is_video,
    }
}

/// Returns `(media_type_albums, your_capture_albums, year_albums)` for the iOS Albums view.
pub fn load_album_summaries(
    conn: &Connection,
    archive_root: &str,
    scope: DateScope,
) -> (Vec<GalleryAlbumSummary>, Vec<GalleryAlbumSummary>, Vec<GalleryAlbumSummary>) {
    let media_specs: &[(GalleryAlbumKind, &str, &str)] = &[
        (GalleryAlbumKind::AllMedia, "All Media", "Full archive library"),
        (GalleryAlbumKind::Photos, "Photos", "Images & GIFs"),
        (GalleryAlbumKind::Videos, "Videos", "All video clips"),
        (GalleryAlbumKind::VoiceNotes, "Voice Notes", "DM audio clips"),
        (GalleryAlbumKind::Posts, "Posts & Feed", "Published content"),
        (GalleryAlbumKind::Stories, "Stories", "Story archive"),
        (GalleryAlbumKind::Archived, "Archived", "Hidden posts"),
        (GalleryAlbumKind::ResharedStories, "Reshares", "Feed & reel reshares"),
        (GalleryAlbumKind::GifsStickers, "GIFs & Stickers", "Animated reactions"),
        (GalleryAlbumKind::UnlinkedVault, "Unlinked Vault", "Orphan disk files"),
        (GalleryAlbumKind::Extless, "No-Ext Files", "Magic-byte detected"),
        (GalleryAlbumKind::Favorites, "Favorites", "Starred & saved"),
    ];
    let media_types: Vec<GalleryAlbumSummary> = media_specs
        .iter()
        .map(|(k, t, s)| build_album_summary(conn, archive_root, k.clone(), t, s, scope))
        .filter(|a| a.count > 0 || matches!(a.kind, GalleryAlbumKind::AllMedia | GalleryAlbumKind::Favorites))
        .collect();

    let your_specs: &[(GalleryAlbumKind, &str, &str)] = &[
        (GalleryAlbumKind::YourAll, "All Your Media", "Stories, posts & sent DMs"),
        (GalleryAlbumKind::YourIgCameraVideos, "IG Camera Videos", "Recorded in-app with Instagram"),
        (GalleryAlbumKind::YourUploadedVideos, "Uploaded Videos", "Uploaded from phone gallery"),
        (GalleryAlbumKind::YourIgCameraPhotos, "IG Camera Photos", "Shot with Instagram Camera"),
        (GalleryAlbumKind::YourUploadedPhotos, "Uploaded Photos", "Uploaded from gallery or share"),
        (GalleryAlbumKind::YourAppEffectsVideos, "App Effect Videos", "Instagram creative tools & effects"),
        (GalleryAlbumKind::YourDmSentVideos, "DM Sent Videos", "Meta omits camera vs upload tag"),
        (GalleryAlbumKind::YourDmSentPhotos, "DM Sent Photos", "Meta omits camera vs upload tag"),
    ];
    let your_capture: Vec<GalleryAlbumSummary> = your_specs
        .iter()
        .map(|(k, t, s)| build_album_summary(conn, archive_root, k.clone(), t, s, scope))
        .collect();

    let years: Vec<i32> = conn
        .prepare("SELECT DISTINCT day_int / 10000 AS y FROM media WHERE day_int >= 20100101 AND day_int <= 20351231 ORDER BY y DESC")
        .ok()
        .and_then(|mut st| {
            st.query_map([], |r| r.get(0))
                .ok()
                .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();
    let year_albums: Vec<GalleryAlbumSummary> = years
        .into_iter()
        .map(|y| {
            build_album_summary(
                conn,
                archive_root,
                GalleryAlbumKind::Year(y),
                &y.to_string(),
                "Year album",
                scope,
            )
        })
        .filter(|a| a.count > 0)
        .collect();

    (media_types, your_capture, year_albums)
}

/// Exact provenance split for the user's own videos & photos.
pub fn load_user_capture_breakdown(conn: &Connection, scope: DateScope) -> UserCaptureBreakdown {
    let count_for = |kind: GalleryAlbumKind| -> i64 {
        let mut conds = Vec::new();
        let mut vals = Vec::new();
        push_album_conds(&mut conds, &mut vals, &kind);
        push_scope_conds(&mut conds, &mut vals, scope, None);
        let where_sql = if conds.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conds.join(" AND "))
        };
        let sql = format!("SELECT COUNT(*) FROM media m {where_sql}");
        conn.query_row(&sql, params_from_iter(vals), |r| r.get(0))
            .unwrap_or(0)
    };
    UserCaptureBreakdown {
        ig_cam_videos: count_for(GalleryAlbumKind::YourIgCameraVideos),
        ig_cam_photos: count_for(GalleryAlbumKind::YourIgCameraPhotos),
        uploaded_videos: count_for(GalleryAlbumKind::YourUploadedVideos),
        uploaded_photos: count_for(GalleryAlbumKind::YourUploadedPhotos),
        app_effect_videos: count_for(GalleryAlbumKind::YourAppEffectsVideos),
        reshared_stories: count_for(GalleryAlbumKind::ResharedStories),
        dm_sent_videos: count_for(GalleryAlbumKind::YourDmSentVideos),
        dm_sent_photos: count_for(GalleryAlbumKind::YourDmSentPhotos),
        total_user_items: count_for(GalleryAlbumKind::YourAll),
    }
}

/// People & Senders gallery (with "You (All Your Media)" pinned first!).
pub fn load_people_media(
    conn: &Connection,
    archive_root: &str,
    scope: DateScope,
    search: &str,
) -> Vec<PersonMediaSummary> {
    let mut out = Vec::new();
    let q_low = search.trim().to_lowercase();

    // Pinned "You" card aggregating stories + posts + sent DMs
    let me_summary = build_album_summary(
        conn,
        archive_root,
        GalleryAlbumKind::YourAll,
        "You",
        "All your media",
        scope,
    );
    if me_summary.count > 0 && (q_low.is_empty() || "you me self".contains(&q_low)) {
        let mut p_conds = vec![SQL_YOUR_ALL.to_string(), "m.media_kind IN ('image','gif')".to_string()];
        let mut p_vals = Vec::new();
        push_scope_conds(&mut p_conds, &mut p_vals, scope, None);
        let photos: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM media m WHERE {}", p_conds.join(" AND ")),
                params_from_iter(p_vals),
                |r| r.get(0),
            )
            .unwrap_or(0);
        let mut v_conds = vec![SQL_YOUR_ALL.to_string(), "m.media_kind = 'video'".to_string()];
        let mut v_vals = Vec::new();
        push_scope_conds(&mut v_conds, &mut v_vals, scope, None);
        let videos: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM media m WHERE {}", v_conds.join(" AND ")),
                params_from_iter(v_vals),
                |r| r.get(0),
            )
            .unwrap_or(0);
        out.push(PersonMediaSummary {
            sender: "You".into(),
            is_me: true,
            total: me_summary.count,
            photos,
            videos,
            audio: 0,
            cover_path: me_summary.cover_path,
            cover_is_video: me_summary.cover_is_video,
        });
    }

    let mut conds = vec!["ms.media_id IS NOT NULL".to_string(), "ms.is_me = 0".to_string(), "ms.sender != ''".to_string()];
    let mut vals: Vec<rusqlite::types::Value> = Vec::new();
    let (exact, df, dt) = scope.bounds();
    if let Some(d) = exact {
        conds.push("ms.day_int = ?".into());
        vals.push(d.into());
    } else {
        if let Some(a) = df {
            conds.push("ms.day_int >= ?".into());
            vals.push(a.into());
        }
        if let Some(b) = dt {
            conds.push("ms.day_int > 0 AND ms.day_int <= ?".into());
            vals.push(b.into());
        }
    }
    if !q_low.is_empty() {
        conds.push("LOWER(ms.sender) LIKE ?".into());
        vals.push(format!("%{q_low}%").into());
    }
    let sql = format!(
        "SELECT ms.sender,
                COUNT(*) AS total,
                SUM(CASE WHEN ms.msg_kind IN ('photo','gif','sticker') THEN 1 ELSE 0 END) AS photos,
                SUM(CASE WHEN ms.msg_kind = 'video' THEN 1 ELSE 0 END) AS videos,
                SUM(CASE WHEN ms.msg_kind = 'audio' THEN 1 ELSE 0 END) AS audio,
                MAX(CASE WHEN ms.msg_kind IN ('photo','video','gif') THEN ms.media_path ELSE '' END) AS sample_path
         FROM messages ms
         WHERE {}
         GROUP BY ms.sender
         ORDER BY total DESC
         LIMIT 120",
        conds.join(" AND ")
    );
    if let Ok(mut stmt) = conn.prepare(&sql)
        && let Ok(rows) = stmt.query_map(params_from_iter(vals), |r| {
            let sender: String = r.get(0)?;
            let total: i64 = r.get(1)?;
            let photos: i64 = r.get(2)?;
            let videos: i64 = r.get(3)?;
            let audio: i64 = r.get(4)?;
            let sample: String = r.get(5)?;
            let is_vid = sample.to_ascii_lowercase().ends_with(".mp4");
            Ok(PersonMediaSummary {
                sender,
                is_me: false,
                total,
                photos,
                videos,
                audio,
                cover_path: resolve_abs(archive_root, &sample),
                cover_is_video: is_vid,
            })
        })
    {
        // Better cover lookup for top 48 senders (newest actual visual media)
        let mut items: Vec<PersonMediaSummary> = rows.flatten().collect();
        for p in items.iter_mut().take(48) {
            if p.photos + p.videos > 0
                && let Ok((rel, mk)) = conn.query_row(
                    "SELECT m.rel_path, m.media_kind
                     FROM messages ms JOIN media m ON m.id = ms.media_id
                     WHERE ms.sender = ?1 AND ms.is_me = 0 AND m.media_kind IN ('image','video','gif')
                     ORDER BY ms.ts_sec DESC LIMIT 1",
                    params![p.sender],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
            {
                p.cover_path = resolve_abs(archive_root, &rel);
                p.cover_is_video = mk == "video";
            }
        }
        out.extend(items);
    }
    out
}

/// Paginated iOS gallery query supporting albums, user filtering, and provenance sub-filters.
#[allow(clippy::too_many_arguments)]
pub fn load_gallery_page(
    conn: &Connection,
    archive_root: &str,
    album: &GalleryAlbumKind,
    sub_filter: &str, // "all", "photos", "videos", "audio", "ig_cam", "uploaded", "reshare"
    search: &str,
    scope: DateScope,
    year_filter: Option<i32>,
    limit: i64,
    offset: i64,
) -> (Vec<GalleryItem>, i64) {
    let mut conds = Vec::new();
    let mut vals = Vec::new();

    push_album_conds(&mut conds, &mut vals, album);
    push_scope_conds(&mut conds, &mut vals, scope, year_filter);

    match sub_filter {
        "photos" => conds.push("m.media_kind IN ('image','gif')".into()),
        "videos" => conds.push("m.media_kind = 'video'".into()),
        "audio" => conds.push("m.media_kind = 'audio'".into()),
        "ig_cam" => conds.push(SQL_IG_CAMERA.into()),
        "uploaded" => conds.push(SQL_UPLOADED.into()),
        "fx" => conds.push(SQL_APP_EFFECTS.into()),
        "reshare" => conds.push(SQL_RESHARE.into()),
        "unlinked" => conds.push("m.is_linked = 0".into()),
        "extless" => conds.push("m.is_extless = 1".into()),
        "saved" => conds.push("EXISTS (SELECT 1 FROM bookmarks b WHERE b.entity_type='media' AND b.entity_id = m.id)".into()),
        _ => {}
    }

    let q = search.trim().to_lowercase();
    if !q.is_empty() {
        conds.push("(LOWER(m.basename) LIKE ? OR LOWER(m.caption) LIKE ? OR LOWER(m.rel_path) LIKE ?)".into());
        let like = format!("%{q}%");
        vals.push(like.clone().into());
        vals.push(like.clone().into());
        vals.push(like.into());
    }

    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    let count_sql = format!("SELECT COUNT(*) FROM media m {where_sql}");
    let total: i64 = conn
        .query_row(&count_sql, params_from_iter(vals.clone()), |r| r.get(0))
        .unwrap_or(0);

    let order_sql = if matches!(album, GalleryAlbumKind::AllMedia) && sub_filter == "all" {
        "ORDER BY m.is_linked DESC, m.ts_sec DESC, m.id DESC"
    } else {
        "ORDER BY m.ts_sec DESC, m.id DESC"
    };

    let sql = format!(
        "SELECT m.id, m.rel_path, m.basename, m.source_cat, m.media_kind, m.mime, m.size_bytes,
                m.width, m.height, m.duration_ms, m.ts_sec, m.day_int, m.is_linked, m.is_extless,
                m.caption, m.title, m.device_id, m.camera_pos, m.latitude, m.longitude,
                m.subtitles_path, m.reactions_count, m.is_archived, m.is_draft,
                (SELECT 1 FROM bookmarks b WHERE b.entity_type='media' AND b.entity_id = m.id LIMIT 1) IS NOT NULL,
                COALESCE((SELECT s.source_type FROM stories s WHERE s.media_id = m.id LIMIT 1), ''),
                COALESCE((SELECT ms.sender FROM messages ms WHERE ms.media_id = m.id LIMIT 1), ''),
                COALESCE((SELECT ms.is_me FROM messages ms WHERE ms.media_id = m.id LIMIT 1), -1),
                COALESCE((SELECT t.title FROM messages ms JOIN threads t ON t.id = ms.thread_id WHERE ms.media_id = m.id LIMIT 1), '')
         FROM media m
         {where_sql}
         {order_sql}
         LIMIT ? OFFSET ?"
    );
    let mut query_vals = vals;
    query_vals.push(limit.into());
    query_vals.push(offset.into());

    let items = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map(params_from_iter(query_vals), |r| {
                let rel: String = r.get(1)?;
                let source_cat: String = r.get(3)?;
                let camera_pos: String = r.get(17)?;
                let source_type: String = r.get(25)?;
                let sender: String = r.get(26)?;
                let is_me_raw: i64 = r.get(27)?;
                let thread_title: String = r.get(28)?;
                let has_msg = is_me_raw >= 0;
                let is_me = is_me_raw == 1;
                let provenance = classify_provenance(&source_type, &camera_pos, &source_cat, is_me, has_msg);
                Ok(GalleryItem {
                    media: MediaItem {
                        id: r.get(0)?,
                        abs_path: resolve_abs(archive_root, &rel),
                        rel_path: rel,
                        basename: r.get(2)?,
                        source_cat,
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
                        camera_pos,
                        latitude: r.get(18)?,
                        longitude: r.get(19)?,
                        subtitles_path: r.get(20)?,
                        reactions_count: r.get(21)?,
                        is_archived: r.get::<_, i64>(22)? != 0,
                        is_draft: r.get::<_, i64>(23)? != 0,
                        is_bookmarked: r.get::<_, i64>(24)? != 0,
                    },
                    sender,
                    thread_title,
                    is_me,
                    provenance,
                    source_type,
                })
            })
            .ok()
            .map(|it| it.flatten().collect())
        })
        .unwrap_or_default();

    (items, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::SCHEMA_SQL;

    #[test]
    fn splits_ig_camera_vs_uploaded_vs_dm_videos_accurately() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_SQL).unwrap();

        conn.execute_batch(
            "INSERT INTO threads(id,folder_key,category,title,title_norm) VALUES(1,'inbox/alice','inbox','Alice','alice');
             INSERT INTO media(id,rel_path,basename,source_cat,media_kind,camera_pos,is_linked,ts_sec,day_int) VALUES
               (1,'s/cam_vid.mp4','cam_vid.mp4','story','video','back',1,100,20260101),
               (2,'s/up_vid.mp4','up_vid.mp4','story','video','unknown',1,200,20260102),
               (3,'s/fx_vid.mp4','fx_vid.mp4','story','video','unknown',1,300,20260103),
               (4,'s/cam_pho.jpg','cam_pho.jpg','story','image','front',1,400,20260104),
               (5,'s/gal_pho.jpg','gal_pho.jpg','story','image','unknown',1,500,20260105),
               (6,'s/reshare.mp4','reshare.mp4','story','video','unknown',1,600,20260106),
               (7,'m/dm_me.mp4','dm_me.mp4','dm_video','video','',1,700,20260107),
               (8,'m/dm_alice.jpg','dm_alice.jpg','dm_photo','image','',1,800,20260108);
             INSERT INTO stories(id,media_id,media_rel_path,media_kind,source_type,camera_pos,ts_sec,day_int) VALUES
               (1,1,'s/cam_vid.mp4','video','3','back',100,20260101),
               (2,2,'s/up_vid.mp4','video','4','unknown',200,20260102),
               (3,3,'s/fx_vid.mp4','video','6','unknown',300,20260103),
               (4,4,'s/cam_pho.jpg','image','ANDROID_ADVANCED_CAMERA','front',400,20260104),
               (5,5,'s/gal_pho.jpg','image','ANDROID_GALLERY','unknown',500,20260105),
               (6,6,'s/reshare.mp4','video','reel_reshare','unknown',600,20260106);
             INSERT INTO messages(id,thread_id,sender,is_me,msg_kind,media_path,media_id,ts_sec,day_int) VALUES
               (1,1,'Me',1,'video','m/dm_me.mp4',7,700,20260107),
               (2,1,'Alice',0,'photo','m/dm_alice.jpg',8,800,20260108);"
        ).unwrap();

        let bd = load_user_capture_breakdown(&conn, DateScope::AllHistory);
        assert_eq!(bd.ig_cam_videos, 1);
        assert_eq!(bd.uploaded_videos, 1);
        assert_eq!(bd.app_effect_videos, 1);
        assert_eq!(bd.ig_cam_photos, 1);
        assert_eq!(bd.uploaded_photos, 1);
        assert_eq!(bd.reshared_stories, 1);
        assert_eq!(bd.dm_sent_videos, 1);
        assert_eq!(bd.total_user_items, 7);

        let (ig_vids, n) = load_gallery_page(&conn, "/tmp", &GalleryAlbumKind::YourIgCameraVideos, "all", "", DateScope::AllHistory, None, 50, 0);
        assert_eq!(n, 1);
        assert_eq!(ig_vids[0].media.id, 1);
        assert_eq!(ig_vids[0].provenance, MediaProvenance::IgCamera);

        let (alice, na) = load_gallery_page(&conn, "/tmp", &GalleryAlbumKind::Person { sender: "Alice".into(), is_me: false }, "all", "", DateScope::AllHistory, None, 50, 0);
        assert_eq!(na, 1);
        assert_eq!(alice[0].media.id, 8);
        assert_eq!(alice[0].provenance, MediaProvenance::DmReceived);

        let people = load_people_media(&conn, "/tmp", DateScope::AllHistory, "");
        assert_eq!(people.len(), 2);
        assert!(people[0].is_me);
        assert_eq!(people[1].sender, "Alice");
    }
}
