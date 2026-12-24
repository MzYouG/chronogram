# Chronogram

Fast, low-memory Linux native Instagram archive viewer & **Time Machine** written in **Rust** (`GTK4` + `libadwaita` + `GStreamer` + `SQLite FTS5`).

Designed to make **10+ years of daily Instagram usage** feel instantaneous on modest laptops while keeping your original export folder **strictly read-only**.

## Key Features

- **⚡ Turbo Mode** (default workhorse): flat zero-overhead UI, bounded LRU texture cache, throttled background thumbnail pool (2 workers), lazy video decoding, and instant full-archive browsing.
- **🕰 Time Machine Mode**: pick any day from your archive to reconstruct Instagram as it existed on that exact day (or cumulative **"As Of Day"** without future spoilers):
  - Rolls back `profile_changes.html` to show your **exact Username, Full Name, Bio, and Bio Link** on that date.
  - Shows Stories posted that day in the top Story Ring bar, Posts, DM threads active that day, Activity highlights, Follows gained/added, Logins, Searches, and **"On This Day in Other Years"**.
  - Interactive monthly **Calendar Popover** with activity density dots, `◀ Prev Active` / `Next Active ▶`, timeline scrubber slider, and Surprise Day.
- **Authentic Instagram Replica Views**:
  - **Home Feed**: Story rings strip (full 9:16 **Story Viewer** with segmented progress bars & inline GStreamer video), Posts/Archived/Reposts feed.
  - **Search & Filter (`Ctrl+K`)**: Accent-insensitive Unicode **FTS5** search across messages, posts, stories, activity, users, hashtags, and media with date range + CSV export.
  - **Explore & Media Vault**: True virtualized `GtkGridView` with infinite scroll, multi-facet filters (`Posts`, `Stories`, `Archived`, `DM Photos`, `DM Videos`, `Voice Notes`, `Unlinked Vault`, `No-Ext Photos` detected by magic bytes, `★ Saved`), and full **Lightbox Inspector** with EXIF metadata and inline video/audio playback.
  - **Reels**: Vertical 9:16 video viewer with inline playback, scrub, mute, bookmark, and Jump to Day.
  - **Messages (Direct)**: Two-pane replica with virtualized thread & message `GtkListView`, O(log N) cursor pagination, inline photo/video previews, **inline voice-note playback** (`.mp4`/`.ogg`/`.aac`/`.wav`), shared Reel/Post cards, reaction chips, pin threads, in-chat search, and `📅 Date` jumper.
  - **Activity & Social**: Connections diff (`Mutuals`, `Not Following Back`, `Fans Only`, `Close Friends`, `Blocked`, `Restricted`, `Unfollowed`, `Requests`, `Contacts`), Story Interactions (likes, views, polls, questions, quizzes, countdowns, sliders), Comments, Saved & Collections, Account & Logs (profile changes, logins, searches, ads, videos watched).
  - **Insights & Analytics**: Native Cairo **clickable multi-year Activity Heatmap** (click any day → Time Machine!), Yearly stacked volume bars, 7×24 Usage Clock, Storage Breakdown, Top Conversations, Top Reactions.
  - **Profile**: Avatar, `@username`, bio, counters (exact as-of Time Machine date), year highlight rings, Posts/Archived/Other/Reposts/Stories Grid/Profile History tabs.
- **Local Overlay (Read-Only Archive)**: Star/bookmark items, pin conversations, export any Time Machine day digest to **Markdown**, and export search results to **CSV**.
- **Format Support**: Meta **HTML exports** (primary, handles split `media/` vs `your_instagram_activity/media/` paths & extensionless files via magic bytes) + **JSON export fallback** (with Latin-1/UTF-8 mojibake decoding).

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+K` | Global FTS5 Search |
| `Ctrl+T` | Toggle Turbo Mode ↔ Time Machine |
| `Ctrl+D` | Toggle IG Dark / IG Light theme |
| `Alt+1` … `Alt+8` | Switch views (Home → Profile) |
| `Space` / `←` / `→` / `Esc` | Play/Pause, Prev/Next, Close in Story Viewer & Lightbox |

## CLI Usage

```bash
chronogram                                  # Launch GUI (reopens last archive)
chronogram --archive /home/youg/Insta       # Open a specific export folder
chronogram --day 2023-10-10 --page home     # Jump directly into Time Machine
chronogram --turbo --page messages          # Open Messages in Turbo Mode
chronogram --ingest-only --archive <DIR>    # Build/update SQLite index headlessly
chronogram --bench --archive <DIR>          # Run ingestion & query benchmarks
chronogram --scale-test                     # Run 2M-message / 10-year stress test
```

## Measured Benchmarks (Release Build)

- **Real Archive (`/home/youg/Insta`, 6.2 GB, 22,295 files, 2020–2026)**:
  - Cold ingest (619,080 msgs, 797 threads, 1,854 stories, 172 posts, 13,399 activity, 1,088 connections, 21,358 media, FTS5): **11.5 s**, peak RSS **171.7 MB**, DB **166.2 MB**
  - FTS5 search: **2.8–4.0 ms**
  - Time Machine full day snapshot: **15.4 ms**
  - Top thread (158,223 msgs) page 100: **0.77 ms**
  - Connections diff: **0.49 ms**
- **Synthetic 10-Year Scale Test (2,000,000 msgs, 3,650 days, 1,000 threads, 10,000 stories)**:
  - Peak RSS: **144.0 MB**, DB: **481.0 MB**
  - 10-year heatmap stats: **2.9 ms**
  - FTS5 search on 2M msgs: **30.5 ms**
  - Time Machine snapshot + bio rollback: **15.9 ms**
  - Thread page 120: **0.35 ms**

## Data Locations

- Source archive: **never modified** (read-only)
- SQLite index & exports: `~/.local/share/chronogram/`
- Thumbnail cache: `~/.cache/chronogram/thumbs/`
- Config: `~/.config/chronogram/config.json`
