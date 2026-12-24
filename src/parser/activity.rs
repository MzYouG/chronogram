use crate::parser::html::{
    extract_attr_values, extract_h2, extract_hashtags, extract_kv_pairs, main_slice,
    parse_meta_date, split_pam_cards, strip_tags_compact, username_from_url,
};
use anyhow::Result;
use rusqlite::{Connection, params};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

fn record_file(conn: &Connection, rel: &str, abs: &Path, cat: &str, cnt: usize) {
    let md = fs::metadata(abs).ok();
    let sz = md.as_ref().map(|m| m.len() as i64).unwrap_or(0);
    let mt = md
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let _ = conn.execute(
        "INSERT OR REPLACE INTO indexed_files(rel_path, size_bytes, mtime_sec, category, record_count)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![rel, sz, mt, cat, cnt as i64],
    );
}

pub fn parse_all_activity_and_connections(conn: &mut Connection, root: &Path) -> Result<(usize, usize)> {
    let tx = conn.transaction()?;
    let mut act_total = 0usize;
    let mut conn_total = 0usize;

    // 1. Connections lists
    let conn_specs: &[(&str, &str)] = &[
        ("connections/followers_and_following/followers_1.html", "follower"),
        ("connections/followers_and_following/followers_2.html", "follower"),
        ("connections/followers_and_following/followers_3.html", "follower"),
        ("connections/followers_and_following/following.html", "following"),
        ("connections/followers_and_following/close_friends.html", "close_friend"),
        ("connections/followers_and_following/profiles_you've_favorited.html", "favorited"),
        ("connections/followers_and_following/blocked_profiles.html", "blocked"),
        ("connections/followers_and_following/restricted_profiles.html", "restricted"),
        ("connections/followers_and_following/hide_story_from.html", "hide_story_from"),
        ("connections/followers_and_following/recently_unfollowed_profiles.html", "recently_unfollowed"),
        ("connections/followers_and_following/pending_follow_requests.html", "pending_request"),
        ("connections/followers_and_following/recent_follow_requests.html", "recent_request"),
        ("connections/followers_and_following/follow_requests_you've_received.html", "received_request"),
        ("connections/followers_and_following/removed_suggestions.html", "removed_suggestion"),
        ("connections/followers_and_following/custom_lists.html", "custom_list"),
        ("connections/contacts/synced_contacts.html", "synced_contact"),
    ];

    {
        let mut cstmt = tx.prepare(
            "INSERT INTO connections(list_kind, username, username_norm, display_name, url, contact, ts_sec, day_int, source_file)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )?;
        for &(rel, list_kind) in conn_specs {
            let p = root.join(rel);
            if !p.is_file() {
                continue;
            }
            let Ok(html) = fs::read_to_string(&p) else {
                continue;
            };
            let mut cnt = 0usize;
            for card in split_pam_cards(main_slice(&html)) {
                let h2 = extract_h2(card);
                let url = extract_attr_values(card, "href")
                    .into_iter()
                    .find(|u| u.starts_with("http"))
                    .unwrap_or_default();
                let mut username = if !url.is_empty() {
                    username_from_url(&url)
                } else {
                    String::new()
                };
                let mut display_name = h2.clone();
                let mut contact = String::new();
                let mut ts_sec = 0i64;
                let mut day_int = 0i32;

                // Extract date from divs or table
                let kvs = extract_kv_pairs(card);
                for (k, v) in &kvs {
                    let kl = k.to_ascii_lowercase();
                    if kl.contains("username") && !v.is_empty() {
                        username = v.trim().to_string();
                    } else if kl.contains("name") && !v.is_empty() {
                        display_name = v.trim().to_string();
                    } else if kl.contains("contact") || kl.contains("phone") || kl.contains("email") {
                        if !v.is_empty() {
                            contact = v.trim().to_string();
                        }
                    } else if kl.contains("time") || kl.contains("date") {
                        if let Some((ts, d, _, _)) = parse_meta_date(v) {
                            ts_sec = ts;
                            day_int = d;
                        }
                    }
                }
                if ts_sec == 0 {
                    // Follower/following cards place date inside `<div>Nov 24, 2026 2:39 pm</div>`
                    for seg in card.split("<div>").skip(1) {
                        let txt = strip_tags_compact(seg.split("</div>").next().unwrap_or(""));
                        if let Some((ts, d, _, _)) = parse_meta_date(&txt) {
                            ts_sec = ts;
                            day_int = d;
                            break;
                        }
                    }
                }
                if username.is_empty() {
                    if !h2.is_empty() {
                        username = h2.clone();
                    } else if let Some(a_txt) = card
                        .find("<a ")
                        .and_then(|i| card[i..].find('>').map(|g| i + g + 1))
                        .and_then(|st| card[st..].find("</a>").map(|e| strip_tags_compact(&card[st..st + e])))
                        && !a_txt.is_empty()
                        && !a_txt.starts_with("http")
                    {
                        username = a_txt;
                    } else if !contact.is_empty() {
                        username = contact.clone();
                    }
                }
                if username.is_empty() && display_name.is_empty() && contact.is_empty() {
                    continue;
                }
                let un = username.to_lowercase();
                cstmt.execute(params![
                    list_kind, username, un, display_name, url, contact, ts_sec, day_int, rel
                ])?;
                cnt += 1;
                conn_total += 1;
            }
            record_file(&tx, rel, &p, list_kind, cnt);
        }
    }

    // 2. Activity & Social HTML files
    let act_specs: &[(&str, &str)] = &[
        // Comments & likes
        ("your_instagram_activity/comments/post_comments_1.html", "comment_post"),
        ("your_instagram_activity/comments/reels_comments.html", "comment_reel"),
        ("your_instagram_activity/comments/hype.html", "hype"),
        ("your_instagram_activity/likes/liked_comments.html", "liked_comment"),
        ("your_instagram_activity/likes/liked_posts.html", "liked_post"),
        // Saved
        ("your_instagram_activity/saved/saved_posts.html", "saved_post"),
        ("your_instagram_activity/saved/saved_collections.html", "saved_collection"),
        ("your_instagram_activity/saved/saved_music.html", "saved_music"),
        // Story interactions
        ("your_instagram_activity/story_interactions/story_likes.html", "story_like"),
        ("your_instagram_activity/story_interactions/stories_viewed.html", "story_view"),
        ("your_instagram_activity/story_interactions/polls.html", "poll"),
        ("your_instagram_activity/story_interactions/questions.html", "question"),
        ("your_instagram_activity/story_interactions/quizzes.html", "quiz"),
        ("your_instagram_activity/story_interactions/countdowns.html", "countdown"),
        ("your_instagram_activity/story_interactions/emoji_sliders.html", "emoji_slider"),
        ("your_instagram_activity/story_interactions/emoji_story_reactions.html", "emoji_story_reaction"),
        ("your_instagram_activity/story_interactions/avatar_story_reactions.html", "avatar_story_reaction"),
        ("your_instagram_activity/story_interactions/story_reaction_sticker_reactions.html", "story_sticker_reaction"),
        ("your_instagram_activity/story_interactions/question_media_response.html", "question_media"),
        ("your_instagram_activity/story_interactions/question_music_response.html", "question_music"),
        // Searches & links
        ("logged_information/recent_searches/profile_searches.html", "search_profile"),
        ("logged_information/recent_searches/word_or_phrase_searches.html", "search_word"),
        ("logged_information/recent_searches/recent_searches.html", "search_recent"),
        ("logged_information/link_history/link_history.html", "link_history"),
        // Security & logins
        ("security_and_login_information/login_and_profile_creation/login_activity.html", "login"),
        ("security_and_login_information/login_and_profile_creation/logout_activity.html", "logout"),
        ("security_and_login_information/login_and_profile_creation/profile_activity.html", "profile_activity"),
        ("security_and_login_information/login_and_profile_creation/profile_privacy_changes.html", "privacy_change"),
        ("security_and_login_information/login_and_profile_creation/profile_status_changes.html", "status_change"),
        ("security_and_login_information/login_and_profile_creation/signup_details.html", "device_info"),
        ("security_and_login_information/login_and_profile_creation/last_known_location.html", "device_info"),
        // Ads & viewed content
        ("ads_information/ads_and_topics/posts_viewed.html", "post_viewed"),
        ("ads_information/ads_and_topics/videos_watched.html", "video_watched"),
        ("ads_information/ads_and_topics/ads_viewed.html", "ad_viewed"),
        ("ads_information/ads_and_topics/ads_clicked.html", "ad_clicked"),
        ("ads_information/ads_and_topics/posts_you're_interested_or_not_interested_in.html", "post_interest"),
        ("ads_information/ads_and_topics/posts_you're_not_interested_in.html", "post_not_interested"),
        ("ads_information/ads_and_topics/profiles_you're_not_interested_in.html", "profile_not_interested"),
        ("ads_information/ads_and_topics/suggested_profiles_viewed.html", "suggested_profile_viewed"),
        ("ads_information/instagram_ads_and_businesses/ad_preferences.html", "ad_pref"),
        // Misc interactions
        ("personal_information/personal_information/note_and_repost_interactions.html", "note_repost_interaction"),
        ("your_instagram_activity/instants/instants_interactions.html", "instant_interaction"),
        ("your_instagram_activity/avatars_store/avatar_items.html", "avatar_item"),
        ("your_instagram_activity/gifts/your_stars_transfers.html", "stars_transfer"),
        ("your_instagram_activity/other_activity/surveys.html", "survey"),
        ("your_instagram_activity/other_activity/your_ownership_of_digital_items.html", "digital_item"),
        ("your_instagram_activity/reports/bug_reports.html", "bug_report"),
        ("apps_and_websites_off_of_instagram/apps_and_websites/expired_apps.html", "off_meta"),
        ("logged_information/past_instagram_insights/audience_insights.html", "device_info"),
        ("logged_information/past_instagram_insights/content_interactions.html", "device_info"),
        ("logged_information/past_instagram_insights/profiles_reached.html", "device_info"),
    ];

    {
        let mut astmt = tx.prepare(
            "INSERT INTO activity(kind, actor, actor_norm, title, body, extra_json, url, media_path, collection, hashtags, ts_sec, day_int, hour_of_day, source_file)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        )?;

        for &(rel, kind) in act_specs {
            let p = root.join(rel);
            if !p.is_file() {
                continue;
            }
            let Ok(html) = fs::read_to_string(&p) else {
                continue;
            };
            let mut cnt = 0usize;
            for card in split_pam_cards(main_slice(&html)) {
                let h2 = extract_h2(card);
                let url = extract_attr_values(card, "href")
                    .into_iter()
                    .find(|u| u.starts_with("http"))
                    .unwrap_or_default();
                let kvs = extract_kv_pairs(card);

                let mut actor = String::new();
                let mut title = String::new();
                let mut body_parts: Vec<String> = Vec::new();
                let mut collection = String::new();
                let mut ts_sec = 0i64;
                let mut day_int = 0i32;
                let mut hour_of_day = 0i32;
                let mut extra_pairs: Vec<(String, String)> = Vec::new();

                if kind == "saved_collection" && !h2.is_empty() && h2 != "Owner" {
                    collection = h2.clone();
                }

                for (k, v) in kvs {
                    let kl = k.to_ascii_lowercase();
                    let vt = v.trim();
                    if vt.is_empty() {
                        continue;
                    }
                    if kl == "username" || kl == "media owner" || kl == "author" {
                        if actor.is_empty() {
                            actor = vt.to_string();
                        }
                    } else if kl == "name" {
                        if actor.is_empty() {
                            actor = vt.to_string();
                        } else if collection.is_empty() && kind == "saved_collection" && vt.len() <= 50 {
                            collection = vt.to_string();
                        }
                    } else if kl == "comment" || kl == "caption" || kl == "answer" || kl == "text" || kl == "search" {
                        body_parts.push(vt.to_string());
                    } else if kl == "question" || kl == "title" || kl == "action" {
                        if title.is_empty() {
                            title = vt.to_string();
                        } else {
                            body_parts.push(format!("{k}: {vt}"));
                        }
                    } else if kl.starts_with("option ") && !kl.contains("font size") {
                        body_parts.push(format!("{k}: {vt}"));
                    } else if kl == "emoji" {
                        title = format!("Slider {vt}");
                    } else if kl == "ip address" || kl == "user agent" || kl == "cookie name" || kl == "port" || kl == "country code" || kl == "type" || kl == "privacy" {
                        extra_pairs.push((k, vt.to_string()));
                    } else if kl.contains("time") || kl.contains("date") || kl.contains("timestamp") {
                        if ts_sec == 0
                            && let Some((ts, d, h, _)) = parse_meta_date(vt)
                        {
                            ts_sec = ts;
                            day_int = d;
                            hour_of_day = h;
                        }
                    } else if kl == "url" || kl.contains("public url") {
                        // already captured
                    } else if vt.len() <= 160 && !kl.contains("color") && !kl.contains("font size") {
                        extra_pairs.push((k, vt.to_string()));
                    }
                }

                // Fallback date from footer `<div class="_3-94 _a6-o">` or any div inside card
                if ts_sec == 0 {
                    if let Some(dpos) = card.rfind("<div class=\"_3-94 _a6-o\">") {
                        let end_dt = card.floor_char_boundary(card.len().min(dpos + 120));
                        let txt = strip_tags_compact(&card[dpos + 25..end_dt]);
                        if let Some((ts, d, h, _)) = parse_meta_date(&txt) {
                            ts_sec = ts;
                            day_int = d;
                            hour_of_day = h;
                        }
                    }
                }
                if ts_sec == 0 {
                    for seg in card.split("<div>").skip(1).take(12) {
                        let txt = strip_tags_compact(seg.split("</div>").next().unwrap_or(""));
                        if let Some((ts, d, h, _)) = parse_meta_date(&txt) {
                            ts_sec = ts;
                            day_int = d;
                            hour_of_day = h;
                            break;
                        }
                    }
                }

                if actor.is_empty() && !h2.is_empty() && !matches!(h2.as_str(), "Media" | "Owner" | "Hashtags" | "Saved") {
                    actor = h2.clone();
                }
                if actor.is_empty() && !url.is_empty() {
                    actor = username_from_url(&url);
                }

                let mut body = body_parts.join(" · ");
                if body.is_empty() && !extra_pairs.is_empty() {
                    body = extra_pairs
                        .iter()
                        .take(4)
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join(" · ");
                }

                if title.is_empty() && !h2.is_empty() && h2 != actor {
                    title = h2;
                }
                let hashtags = extract_hashtags(card).join(" ");
                let extra_json = if extra_pairs.is_empty() {
                    String::new()
                } else {
                    serde_json::to_string(&extra_pairs).unwrap_or_default()
                };

                if actor.is_empty() && title.is_empty() && body.is_empty() && url.is_empty() && ts_sec == 0 {
                    continue;
                }

                let actor_norm = actor.to_lowercase();
                astmt.execute(params![
                    kind, actor, actor_norm, title, body, extra_json, url, "", collection, hashtags,
                    ts_sec, day_int, hour_of_day, rel
                ])?;
                cnt += 1;
                act_total += 1;
            }
            record_file(&tx, rel, &p, kind, cnt);
        }
    }

    tx.commit()?;
    Ok((act_total, conn_total))
}
