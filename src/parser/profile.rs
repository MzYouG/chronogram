use crate::db::set_meta;
use crate::parser::html::{
    MediaResolver, extract_attr_values, extract_base_href, extract_h2, extract_kv_pairs,
    main_slice, parse_meta_date, split_pam_cards,
};
use anyhow::Result;
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub struct OwnerIdentity {
    pub aliases: HashSet<String>,
}

pub fn parse_profile(
    conn: &Connection,
    root: &Path,
    resolver: &MediaResolver,
) -> Result<OwnerIdentity> {
    let mut username = String::new();
    let mut name = String::new();
    let mut bio = String::new();
    let mut bio_link = String::new();
    let mut gender = String::new();
    let mut dob = String::new();
    let mut is_private = false;
    let mut profile_photo = String::new();
    let mut aliases: HashSet<String> = HashSet::new();

    // 1. personal_information.html
    let pi_rel = "personal_information/personal_information/personal_information.html";
    let pi_path = root.join(pi_rel);
    if pi_path.is_file()
        && let Ok(html) = fs::read_to_string(&pi_path)
    {
        let base = extract_base_href(&html);
        let dir = "personal_information/personal_information";
        for card in split_pam_cards(main_slice(&html)) {
            for r in extract_attr_values(card, "src") {
                if let Some(resolved) = resolver.resolve(dir, &base, &r) {
                    profile_photo = resolved;
                    break;
                }
            }
            for (k, v) in extract_kv_pairs(card) {
                let kl = k.to_ascii_lowercase();
                let val = v.trim().to_string();
                if val.is_empty() {
                    continue;
                }
                match kl.as_str() {
                    "username" => username = val,
                    "name" => name = val,
                    "bio" => bio = val,
                    "gender" => gender = val,
                    "date of birth" => dob = val,
                    "private account" => {
                        is_private = val.eq_ignore_ascii_case("true") || val.eq_ignore_ascii_case("yes");
                    }
                    "website" | "external url" => bio_link = val,
                    _ => {}
                }
            }
        }
    }

    // 2. profile_changes.html (critical for Time Machine reconstruction!)
    let pc_rel = "personal_information/personal_information/profile_changes.html";
    let pc_path = root.join(pc_rel);
    let mut pc_count = 0usize;
    if pc_path.is_file()
        && let Ok(html) = fs::read_to_string(&pc_path)
    {
        let mut stmt = conn.prepare(
            "INSERT INTO profile_changes(field, old_val, new_val, ts_sec, day_int, source_file)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for card in split_pam_cards(main_slice(&html)) {
            let mut field = extract_h2(card);
            let mut old_val = String::new();
            let mut new_val = String::new();
            let mut ts_sec = 0i64;
            let mut day_int = 0i32;

            for (k, v) in extract_kv_pairs(card) {
                let kl = k.to_ascii_lowercase();
                if kl == "changed" && !v.is_empty() {
                    field = v.trim().to_string();
                } else if kl.contains("previous") {
                    old_val = v.trim().to_string();
                } else if kl.contains("new") {
                    new_val = v.trim().to_string();
                } else if kl.contains("date") || kl.contains("time") {
                    if let Some((ts, day, _, _)) = parse_meta_date(&v) {
                        ts_sec = ts;
                        day_int = day;
                    }
                }
            }
            if field.is_empty() && old_val.is_empty() && new_val.is_empty() {
                continue;
            }
            // Add historical Profile Name & Username to owner aliases for DM `is_me` accuracy!
            let fl = field.to_ascii_lowercase();
            if fl.contains("profile name") || fl.contains("username") {
                if !old_val.is_empty() {
                    aliases.insert(old_val.to_lowercase());
                }
                if !new_val.is_empty() {
                    aliases.insert(new_val.to_lowercase());
                }
            }
            stmt.execute(params![field, old_val, new_val, ts_sec, day_int, pc_rel])?;
            pc_count += 1;
        }
        let sz = fs::metadata(&pc_path).map(|m| m.len() as i64).unwrap_or(0);
        let mt = fs::metadata(&pc_path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let _ = conn.execute(
            "INSERT OR REPLACE INTO indexed_files(rel_path, size_bytes, mtime_sec, category, record_count)
             VALUES(?1, ?2, ?3, 'profile_changes', ?4)",
            params![pc_rel, sz, mt, pc_count as i64],
        );
    }

    // 3. instagram_profile_information.html (store extra summary metadata in activity)
    let ipi_rel = "personal_information/personal_information/instagram_profile_information.html";
    let ipi_path = root.join(ipi_rel);
    if ipi_path.is_file()
        && let Ok(html) = fs::read_to_string(&ipi_path)
    {
        for card in split_pam_cards(main_slice(&html)) {
            for (k, v) in extract_kv_pairs(card) {
                if !k.is_empty() && !v.is_empty() {
                    let (ts, day, hour, _) = parse_meta_date(&v).unwrap_or((0, 0, 0, 0));
                    let _ = conn.execute(
                        "INSERT INTO activity(kind, actor, actor_norm, title, body, ts_sec, day_int, hour_of_day, source_file)
                         VALUES('device_info', '', '', ?1, ?2, ?3, ?4, ?5, ?6)",
                        params![k, v, ts, day, hour, ipi_rel],
                    );
                }
            }
        }
    }

    if !username.is_empty() {
        aliases.insert(username.to_lowercase());
    }
    if !name.is_empty() {
        aliases.insert(name.to_lowercase());
    }
    // Also grab most recent bio link if personal_information lacked one
    if bio_link.is_empty()
        && let Ok(link) = conn.query_row(
            "SELECT new_val FROM profile_changes WHERE LOWER(field) LIKE '%link%' AND new_val != '' ORDER BY ts_sec DESC LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        )
    {
        bio_link = link;
    }

    let aliases_vec: Vec<String> = aliases.iter().cloned().collect();
    set_meta(conn, "owner_username", &username)?;
    set_meta(conn, "owner_name", &name)?;
    set_meta(conn, "owner_bio", &bio)?;
    set_meta(conn, "owner_bio_link", &bio_link)?;
    set_meta(conn, "owner_gender", &gender)?;
    set_meta(conn, "owner_dob", &dob)?;
    set_meta(conn, "owner_private", if is_private { "1" } else { "0" })?;
    set_meta(conn, "owner_profile_photo", &profile_photo)?;
    set_meta(conn, "owner_aliases_json", &serde_json::to_string(&aliases_vec)?)?;

    Ok(OwnerIdentity { aliases })
}
