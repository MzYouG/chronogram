use crate::models::*;
use anyhow::Result;
use std::fmt::Write;
use std::fs;
use std::path::Path;

pub fn export_day_digest_markdown(digest: &DayDigestExport, out_path: &Path) -> Result<()> {
    let mut md = String::with_capacity(8192);
    let date_pretty = day_int_to_pretty(digest.day_int);
    writeln!(md, "# Instagram Time Machine — {date_pretty}")?;
    writeln!(md)?;
    writeln!(md, "## Profile Snapshot")?;
    writeln!(md, "- **Username**: @{}", digest.profile.username)?;
    writeln!(md, "- **Name**: {}", digest.profile.name)?;
    if !digest.profile.bio.is_empty() {
        writeln!(md, "- **Bio**: {}", digest.profile.bio.replace('\n', " / "))?;
    }
    writeln!(
        md,
        "- **Stats as of this day**: {} posts · {} archived · {} followers · {} following · {} stories",
        digest.profile.posts_count,
        digest.profile.archived_count,
        digest.profile.followers_count,
        digest.profile.following_count,
        digest.profile.stories_count
    )?;
    writeln!(md)?;
    writeln!(md, "## Activity Summary")?;
    writeln!(
        md,
        "- Messages: **{}** ({} sent, {} received) across **{}** threads",
        digest.stats.msgs_sent + digest.stats.msgs_recv,
        digest.stats.msgs_sent,
        digest.stats.msgs_recv,
        digest.stats.active_threads
    )?;
    writeln!(
        md,
        "- Stories posted: **{}** · Posts: **{}** · Archived: **{}**",
        digest.stats.stories, digest.stats.posts, digest.stats.archived_posts
    )?;
    writeln!(
        md,
        "- Comments: **{}** · Saved: **{}** · Story likes: **{}** · Story interactions: **{}**",
        digest.stats.comments,
        digest.stats.saved,
        digest.stats.story_likes,
        digest.stats.story_interactions
    )?;
    writeln!(md)?;
    if !digest.stories.is_empty() {
        writeln!(md, "## Stories Posted ({})", digest.stories.len())?;
        for s in &digest.stories {
            writeln!(
                md,
                "- `{}` **{}** ({}, {} reactions) — `{}`",
                format_ts_time(s.ts_sec),
                if s.title.is_empty() { "(no caption)" } else { &s.title },
                s.media_kind,
                s.reactions_count,
                s.abs_path
            )?;
        }
        writeln!(md)?;
    }
    if !digest.posts.is_empty() {
        writeln!(md, "## Posts ({})", digest.posts.len())?;
        for p in &digest.posts {
            writeln!(
                md,
                "- [{}] **{}** — {}",
                p.post_kind,
                if p.title.is_empty() { "(untitled)" } else { &p.title },
                p.caption.replace('\n', " ")
            )?;
        }
        writeln!(md)?;
    }
    if !digest.activities.is_empty() {
        writeln!(md, "## Highlights & Interactions ({})", digest.activities.len())?;
        for a in &digest.activities {
            writeln!(
                md,
                "- `{}` `{}` **{}**: {} {}",
                format_ts_time(a.ts_sec),
                a.kind,
                a.actor,
                a.body.replace('\n', " "),
                a.url
            )?;
        }
        writeln!(md)?;
    }
    if !digest.messages_sample.is_empty() {
        writeln!(md, "## Messages Log ({} shown)", digest.messages_sample.len())?;
        for m in &digest.messages_sample {
            writeln!(
                md,
                "- `{}` **[{}]** {}: {}",
                format_ts_time(m.ts_sec),
                m.thread_title,
                m.sender,
                if !m.text.is_empty() {
                    m.text.replace('\n', " ")
                } else {
                    format!("[{}] {}", m.msg_kind, m.share_title)
                }
            )?;
        }
    }
    fs::write(out_path, md)?;
    Ok(())
}

pub fn export_search_results_csv(results: &[SearchResult], out_path: &Path) -> Result<()> {
    let mut csv = String::from("type,match_kind,score,date,timestamp,title,subtitle,snippet,url,media_path\n");
    for r in results {
        let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\"").replace('\n', " "));
        writeln!(
            csv,
            "{},{},{:.3},{},{},{},{},{},{},{}",
            esc(&r.entity_type),
            esc(r.match_kind.as_str()),
            r.score,
            day_int_to_string(r.day_int),
            r.ts_sec,
            esc(&r.title),
            esc(&r.subtitle),
            esc(&r.snippet),
            esc(&r.url),
            esc(&r.media_path),
        )?;
    }
    fs::write(out_path, csv)?;
    Ok(())
}

pub fn export_connections_csv(items: &[ConnectionItem], out_path: &Path) -> Result<()> {
    let mut csv = String::from("list,username,display_name,date,url,contact\n");
    for c in items {
        let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\"").replace('\n', " "));
        writeln!(
            csv,
            "{},{},{},{},{},{}",
            esc(&c.list_kind),
            esc(&c.username),
            esc(&c.display_name),
            day_int_to_string(c.day_int),
            esc(&c.url),
            esc(&c.contact),
        )?;
    }
    fs::write(out_path, csv)?;
    Ok(())
}

pub fn export_interval_digest_markdown(
    scope: DateScope,
    stats: &DayStats,
    stories: &[StoryItem],
    posts: &[PostItem],
    out_path: &Path,
) -> Result<()> {
    let mut md = String::with_capacity(4096);
    writeln!(md, "# Chronogram Report — {}", scope.label())?;
    writeln!(md)?;
    writeln!(md, "- **Messages**: {} ({} sent, {} received)", stats.msgs_sent + stats.msgs_recv, stats.msgs_sent, stats.msgs_recv)?;
    writeln!(md, "- **Stories**: {} · **Posts**: {} · **Archived**: {}", stats.stories, stats.posts, stats.archived_posts)?;
    writeln!(md, "- **Comments**: {} · **Saved**: {} · **Story Likes**: {} · **Story Views**: {}", stats.comments, stats.saved, stats.story_likes, stats.story_views)?;
    writeln!(md, "- **Logins**: {} · **Searches**: {}", stats.logins, stats.searches)?;
    if !stories.is_empty() {
        writeln!(md, "\n## Stories ({})\n", stories.len())?;
        for s in stories.iter().take(100) {
            writeln!(md, "- `{}` {} (`{}`)", day_int_to_string(s.day_int), s.title, s.abs_path)?;
        }
    }
    if !posts.is_empty() {
        writeln!(md, "\n## Posts ({})\n", posts.len())?;
        for p in posts.iter().take(100) {
            writeln!(md, "- `{}` [{}] **{}** — {}", day_int_to_string(p.day_int), p.post_kind, p.title, p.caption.replace('\n', " "))?;
        }
    }
    fs::write(out_path, md)?;
    Ok(())
}
