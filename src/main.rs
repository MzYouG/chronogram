mod config;
mod db;
mod media;
mod models;
mod parser;
mod ui;

use gtk4::prelude::*;
use std::path::PathBuf;

fn parse_day_arg(s: &str) -> Option<i32> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 8 {
        digits.parse().ok()
    } else {
        None
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut archive_arg: Option<PathBuf> = None;
    let mut ingest_only = false;
    let mut rebuild = false;
    let mut bench = false;
    let mut scale_test = false;
    let mut start_day: Option<i32> = None;
    let mut start_range: Option<(i32, i32)> = None;
    let mut force_turbo: Option<bool> = None;
    let mut force_scale: Option<f64> = None;
    let mut start_page = models::AppPage::Feed;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--archive" | "-a" => {
                if let Some(p) = args.get(i + 1) {
                    archive_arg = Some(PathBuf::from(p));
                    i += 1;
                }
            }
            "--day" => {
                if let Some(d) = args.get(i + 1) {
                    start_day = parse_day_arg(d);
                    i += 1;
                }
            }
            "--range" => {
                if let Some(r) = args.get(i + 1) {
                    let mut parts = r.split([':', ',']);
                    if let (Some(a), Some(b)) = (parts.next().and_then(parse_day_arg), parts.next().and_then(parse_day_arg)) {
                        start_range = Some((a.min(b), a.max(b)));
                    }
                    i += 1;
                }
            }
            "--page" => {
                if let Some(pg) = args.get(i + 1) {
                    start_page = match pg.to_ascii_lowercase().as_str() {
                        "search" => models::AppPage::Search,
                        "explore" => models::AppPage::Explore,
                        "reels" => models::AppPage::Reels,
                        "messages" | "dm" => models::AppPage::Messages,
                        "activity" => models::AppPage::Activity,
                        "insights" => models::AppPage::Insights,
                        "profile" => models::AppPage::Profile,
                        _ => models::AppPage::Feed,
                    };
                    i += 1;
                }
            }
            "--turbo" => force_turbo = Some(true),
            "--standard" => force_turbo = Some(false),
            "--scale" => {
                if let Some(s) = args.get(i + 1).and_then(|v| v.parse::<f64>().ok()) {
                    force_scale = Some(config::clamp_ui_scale(s));
                    i += 1;
                }
            }
            "--dpi" => {
                if let Some(d) = args.get(i + 1).and_then(|v| v.parse::<f64>().ok()) {
                    force_scale = Some(config::clamp_ui_scale(d / 96.0));
                    i += 1;
                }
            }
            "--ingest-only" => ingest_only = true,
            "--rebuild" => rebuild = true,
            "--bench" => bench = true,
            "--scale-test" => scale_test = true,
            "--help" | "-h" => {
                println!(
                    "Chronogram — Fast Linux native Instagram archive & Time Machine\n\
                     Usage: chronogram [OPTIONS]\n\
                       -a, --archive <DIR>       Open Instagram export folder (read-only)\n\
                       --day <YYYY-MM-DD>        Launch directly in Time Machine mode on that day\n\
                       --range <A:B>             Launch with an active Archive Calendar interval\n\
                       --page <VIEW>             Start view (home|search|explore|reels|messages|activity|insights|profile)\n\
                       --scale <0.75..1.75>      Override app UI scale factor\n\
                       --dpi <72..168>           Override app DPI (96 = 100%)\n\
                       --turbo                   Force Turbo Low-Power Mode\n\
                       --standard                Force GPU Fluid Mode\n\
                       --ingest-only             Build/update SQLite index headlessly and exit\n\
                       --rebuild                 Force full re-index from source HTML/JSON\n\
                       --bench                   Run ingestion + hybrid search + query benchmarks\n\
                       --scale-test              Run 2M-message / 10-year stress test"
                );
                return;
            }
            _ => {}
        }
        i += 1;
    }

    if scale_test {
        run_10_year_scale_test();
        return;
    }

    if ingest_only || bench {
        let Some(root) = archive_arg
            .or_else(|| config::load_config().active_archive.map(PathBuf::from))
            .filter(|p| p.is_dir())
        else {
            eprintln!("Error: pass --archive <DIR> pointing to an Instagram export folder.");
            std::process::exit(1);
        };
        let db_path = config::db_path_for(&root);
        println!("Archive: {}", root.display());
        println!("DB path: {}", db_path.display());

        let rep = parser::ingest_archive(&root, &db_path, rebuild, |p| {
            if p.done || p.current % 160 == 0 || p.current == 0 || p.current == p.total {
                println!("  [{}] {}/{} — {}", p.stage, p.current, p.total, p.detail);
            }
        })
        .expect("ingest failed");

        println!(
            "Ingest report: {} ms | threads={} msgs={} stories={} posts={} vault={} act={} conn={} | RSS={:.1} MB",
            rep.elapsed_ms,
            rep.threads,
            rep.messages,
            rep.stories,
            rep.posts,
            rep.vault_media,
            rep.activities,
            rep.connections,
            config::current_rss_mb()
        );

        let conn = db::open_reader(&db_path).expect("open reader");
        let meta = db::queries::load_archive_meta(&conn);
        let counts = db::queries::load_archive_counts(&conn);
        println!(
            "Meta: user=@{} name='{}' bio_len={} photo='{}' aliases={} range={}..{} format={}",
            meta.owner_username,
            meta.owner_name,
            meta.owner_bio.len(),
            meta.owner_profile_photo,
            meta.owner_aliases.len(),
            meta.first_day_int,
            meta.last_day_int,
            meta.export_format
        );
        println!("Counts: {:?}", counts);
        let db_bytes = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
        println!("DB size: {}", models::format_bytes(db_bytes as i64));

        let t1 = std::time::Instant::now();
        let days = db::queries::load_daily_stats(&conn);
        println!("Bench load_daily_stats ({} days): {:?}", days.len(), t1.elapsed());

        let t2 = std::time::Instant::now();
        let (res, _) = db::queries::global_search(&conn, &meta.archive_root, "bonjour", "all", None, None, 100);
        println!("Bench FTS5 'bonjour': {} hits in {:?}", res.len(), t2.elapsed());

        let t2b = std::time::Instant::now();
        let (res2, _) = db::queries::global_search(&conn, &meta.archive_root, "weekend", "all", None, None, 100);
        println!("Bench FTS5 'weekend': {} hits in {:?}", res2.len(), t2b.elapsed());

        let fz_resp = db::search_engine::hybrid_search(
            &conn,
            &meta.archive_root,
            "bonjor",
            &models::SearchFilter::default(),
        );
        println!(
            "Bench Hybrid Fuzzy 'bonjor': {} hits (fuzzy_fb={}, exp={:?}) in {:.1} ms",
            fz_resp.results.len(),
            fz_resp.used_fuzzy_fallback,
            fz_resp.fuzzy_expansions.iter().take(3).collect::<Vec<_>>(),
            fz_resp.elapsed_ms
        );

        let op_resp = db::search_engine::hybrid_search(
            &conn,
            &meta.archive_root,
            "has:audio",
            &models::SearchFilter::default(),
        );
        println!(
            "Bench Operator 'has:audio': {} hits ({} timeline buckets) in {:.1} ms",
            op_resp.results.len(),
            op_resp.timeline.len(),
            op_resp.elapsed_ms
        );

        let op2_resp = db::search_engine::hybrid_search(
            &conn,
            &meta.archive_root,
            "from:me has:media",
            &models::SearchFilter::default(),
        );
        println!(
            "Bench Operator 'from:me has:media': {} hits ({} timeline buckets) in {:.1} ms",
            op2_resp.results.len(),
            op2_resp.timeline.len(),
            op2_resp.elapsed_ms
        );

        let t3 = std::time::Instant::now();
        let mid_day = if days.len() > 2 { days[days.len() / 2].day_int } else { meta.last_day_int };
        let snap = db::queries::build_time_machine_snapshot(&conn, &meta.archive_root, mid_day, false);
        println!(
            "Bench TimeMachine day={}: user=@{} bio_len={} stories={} posts={} threads={} highlights={} followers_as_of={} in {:?}",
            mid_day,
            snap.profile.username,
            snap.profile.bio.len(),
            snap.stories_24h.len(),
            snap.posts.len(),
            snap.threads.len(),
            snap.highlights.len(),
            snap.profile.followers_count,
            t3.elapsed()
        );

        let t4 = std::time::Instant::now();
        let threads = db::queries::load_threads(&conn, None, "", true, false, false, false, None, None, 5);
        if let Some(top) = threads.first() {
            let msgs = db::queries::load_messages_page(&conn, &meta.archive_root, top.id, None, None, "", None, None, 100);
            println!(
                "Bench top thread ({} msgs) page 100: {} rows in {:?}",
                top.message_count,
                msgs.len(),
                t4.elapsed()
            );
        }

        let t5 = std::time::Instant::now();
        let (_, total_unlinked) = db::queries::load_media_page(
            &conn,
            &meta.archive_root,
            models::MediaFilter::VaultUnlinked,
            "",
            None,
            None,
            None,
            100,
            0,
        );
        println!("Bench vault unlinked query: {} items in {:?}", total_unlinked, t5.elapsed());

        let t6 = std::time::Instant::now();
        let conn_sum = db::queries::load_connections_summary_counts(&conn);
        println!("Bench connections diff {:?} in {:?}", conn_sum, t6.elapsed());

        // Verify exact media linkage stats
        let story_missing: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM stories WHERE media_rel_path = ''",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        println!("Story media missing links: {story_missing}");
        let story_with_rx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM stories WHERE reactions_count > 0",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        println!("Stories with insights reactions > 0: {story_with_rx}");
        return;
    }

    // Detect GPU & select hardware-accelerated GSK renderer (Vulkan -> NGL -> Cairo) before GTK init!
    let gpu_info = ui::gpu::detect_and_configure_gpu();

    let app = libadwaita::Application::builder()
        .application_id("io.github.chronogram.App")
        .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
        .build();

    let arch_c = archive_arg.clone();
    app.connect_activate(move |a| {
        ui::build_and_run_window(
            a,
            arch_c.clone(),
            start_day,
            start_range,
            force_turbo,
            force_scale,
            start_page,
            gpu_info.clone(),
        );
    });
    // Pass empty slice so GTK doesn't choke on our custom CLI flags!
    app.run_with_args::<&str>(&[]);
}

/// Synthetic 10-year heavy daily Instagram stress test:
/// 2,000,000 DM messages across 3,650 consecutive days & 1,000 threads + 10,000 stories + 25,000 media items.
fn run_10_year_scale_test() {
    use chrono::{Datelike, NaiveDate, TimeZone, Utc};
    use rusqlite::params;

    let dir = config::cache_dir().join("scale_test");
    let _ = std::fs::create_dir_all(&dir);
    let db_path = dir.join("ten_year_2m.sqlite");
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(dir.join("ten_year_2m.sqlite-wal"));
    let _ = std::fs::remove_file(dir.join("ten_year_2m.sqlite-shm"));

    println!("=== 10-YEAR SCALE TEST (2,000,000 msgs / 3,650 days / 1,000 threads) ===");
    let t0 = std::time::Instant::now();
    let mut conn = db::open_writer(&db_path).expect("open writer");
    db::set_meta(&conn, "archive_root", "/tmp/scale_test").unwrap();
    db::set_meta(&conn, "owner_username", "stress_user").unwrap();
    db::set_meta(&conn, "owner_name", "Stress Tester").unwrap();
    db::set_meta(&conn, "owner_bio", "Final bio after 10 years").unwrap();

    let start = NaiveDate::from_ymd_opt(2016, 1, 1).unwrap();
    let total_msgs = 2_000_000usize;
    let total_threads = 1_000usize;

    {
        let tx = conn.transaction().unwrap();
        let mut t_stmt = tx
            .prepare("INSERT INTO threads(folder_key,category,title,title_norm,message_count,first_ts,last_ts,first_day,last_day) VALUES(?1,'inbox',?2,?3,2000,1451606400,1767225600,20160101,20251228)")
            .unwrap();
        for t in 0..total_threads {
            let name = format!("friend_{t:04}");
            t_stmt.execute(params![format!("inbox/{name}"), name, name]).unwrap();
        }
        drop(t_stmt);

        let mut pc = tx
            .prepare("INSERT INTO profile_changes(field,old_val,new_val,ts_sec,day_int) VALUES('Profile Bio Text',?1,?2,?3,?4)")
            .unwrap();
        for y in 2016..=2025 {
            let day = y * 10000 + 601;
            let ts = Utc.with_ymd_and_hms(y, 6, 1, 12, 0, 0).unwrap().timestamp();
            pc.execute(params![format!("Bio year {}", y - 1), format!("Bio year {y}"), ts, day]).unwrap();
        }
        drop(pc);

        let words = [
            "bonjour", "paris", "london", "coffee", "weekend", "photo", "concert", "football",
            "coding", "rust", "linux", "sunset", "memory", "birthday", "travel", "music",
        ];
        let mut m_stmt = tx
            .prepare("INSERT INTO messages(thread_id,sender,is_me,text,msg_kind,ts_sec,day_int,hour_of_day,dow,seq_in_file) VALUES(?1,?2,?3,?4,'text',?5,?6,?7,?8,?9)")
            .unwrap();
        for i in 0..total_msgs {
            let day_off = (i % 3650) as u64;
            let nd = start.checked_add_days(chrono::Days::new(day_off)).unwrap();
            let day_int = nd.year() * 10000 + nd.month() as i32 * 100 + nd.day() as i32;
            let hr = (i % 24) as i32;
            let dow = nd.weekday().num_days_from_monday() as i32;
            let ts = Utc.with_ymd_and_hms(nd.year(), nd.month(), nd.day(), hr as u32, (i % 60) as u32, 0).unwrap().timestamp();
            let tid = ((i / 2000) % total_threads) as i64 + 1;
            let is_me = (i & 1) as i64;
            let sender = if is_me == 1 { "stress_user" } else { "peer" };
            let txt = format!("{} {} day {} msg {}", words[i % words.len()], words[(i * 7) % words.len()], day_int, i);
            m_stmt.execute(params![tid, sender, is_me, txt, ts, day_int, hr, dow, (i % 2000) as i32]).unwrap();
        }
        drop(m_stmt);

        let mut s_stmt = tx
            .prepare("INSERT INTO stories(media_rel_path,media_kind,title,reactions_count,ts_sec,day_int,hour_of_day) VALUES('media/s.mp4','video',?1,?2,?3,?4,18)")
            .unwrap();
        for i in 0..10_000usize {
            let nd = start.checked_add_days(chrono::Days::new((i % 3650) as u64)).unwrap();
            let day_int = nd.year() * 10000 + nd.month() as i32 * 100 + nd.day() as i32;
            let ts = Utc.with_ymd_and_hms(nd.year(), nd.month(), nd.day(), 18, 0, 0).unwrap().timestamp();
            s_stmt.execute(params![format!("Story #{i}"), (i % 40) as i32, ts, day_int]).unwrap();
        }
        drop(s_stmt);
        tx.commit().unwrap();
    }
    println!("Inserted 2M msgs + 10K stories in {:?}", t0.elapsed());

    let t_idx = std::time::Instant::now();
    db::rebuild_derived_tables(&conn).unwrap();
    println!("Rebuilt daily_stats + FTS5 + ANALYZE in {:?}", t_idx.elapsed());

    let sz = std::fs::metadata(&db_path).map(|m| m.len() as i64).unwrap_or(0);
    println!("2M-msg DB size: {} | RSS: {:.1} MB", models::format_bytes(sz), config::current_rss_mb());

    let r = db::open_reader(&db_path).unwrap();
    let t1 = std::time::Instant::now();
    let days = db::queries::load_daily_stats(&r);
    println!("  load_daily_stats ({} days): {:?}", days.len(), t1.elapsed());

    let t2 = std::time::Instant::now();
    let (hits, _) = db::queries::global_search(&r, "/tmp/scale_test", "rust linux", "messages", None, None, 100);
    println!("  FTS5 'rust linux' on 2M msgs: {} hits in {:?}", hits.len(), t2.elapsed());

    let fz = db::search_engine::hybrid_search(
        &r,
        "/tmp/scale_test",
        "bonjor linx",
        &models::SearchFilter {
            scope: "messages".into(),
            ..Default::default()
        },
    );
    println!(
        "  Hybrid Fuzzy 'bonjor linx' on 2M msgs: {} hits (exp={:?}) in {:.1} ms",
        fz.results.len(),
        fz.fuzzy_expansions.iter().take(4).collect::<Vec<_>>(),
        fz.elapsed_ms
    );

    let t3 = std::time::Instant::now();
    let snap = db::queries::build_time_machine_snapshot(&r, "/tmp/scale_test", 20200615, false);
    println!(
        "  TimeMachine 2020-06-15 (bio='{}'): {} msgs, {} stories, {} threads in {:?}",
        snap.profile.bio,
        snap.stats.msgs_sent + snap.stats.msgs_recv,
        snap.stories_24h.len(),
        snap.threads.len(),
        t3.elapsed()
    );

    let t4 = std::time::Instant::now();
    let page = db::queries::load_messages_page(&r, "/tmp/scale_test", 500, None, None, "", None, None, 120);
    println!("  Thread #500 page 120: {} rows in {:?}", page.len(), t4.elapsed());

    // Cleanup temp DB
    let _ = std::fs::remove_dir_all(&dir);
}
