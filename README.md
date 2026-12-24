# Chronogram

Fast, low-memory Linux native Instagram archive viewer & **Time Machine** written in **Rust** (`GTK4` + `libadwaita` + `GStreamer` + `SQLite FTS5`).

Designed to make **10+ years of daily Instagram usage** feel instantaneous on modest laptops while keeping your original export folder **strictly read-only**.

## Key Features

- **GPU Fluid Mode** (default when Vulkan/DRI GPU is available), **Turbo Low-Power Mode**, and **Reduced Motion Mode**: hardware-accelerated `GskVulkanRenderer` springs & crossfades (`opacity`/`transform` only, zero layout animations), bounded LRU texture cache, throttled background thumbnail pool (2 workers), and lazy video decoding.
- **Dynamic Panel & Integrated Window Controls**: draggable `gtk4::WindowHandle` CSD top chrome with explicit **Reduce (Minimize)**, **Resize (Maximize/Restore + preset sizes & Fullscreen `F11`)**, and **Exit (Close)** buttons, collapsible expanded ↔ compact icon rail (`Ctrl+B`, auto-compacts at `< 1080px`), scroll-reactive frosted topbar edge, and lazy-populated popovers.
- **Live App-Level DPI / UI Scale Controller**: instant `75%–175%` (`72–168 DPI`) scaling from the topbar pill, Panel menu, Archive Manager dialog, `Ctrl++` / `Ctrl+−` / `Ctrl+Shift+0`, or CLI `--scale` / `--dpi` (persisted in `config.json` without restarting).
- **Full History by Default + Archive Calendar Interval Picker**: opens on the entire archive timeline; click the calendar pill to pick an exact day (**Time Machine**), an inclusive **Interval (`From → To`)**, or cumulative **"As Of Day"**:
  - Rolls back `profile_changes.html` to show your **exact Username, Full Name, Bio, and Bio Link** on that date.
  - Shows Stories posted that day in the top Story Ring bar, Posts, DM threads active that day, Activity highlights, Follows gained/added, Logins, Searches, and **"On This Day in Other Years"**.
  - Interactive monthly **Archive Calendar Popover** with mini story/post thumbnails, continuous interval capsule highlighting, presets, and activity density rings.
- **Hybrid FTS5 + Fuzzy & Chronological Search Engine (`Ctrl+K`)**: zero-bloat search engine combining Unicode diacritic-folded **FTS5 BM25** with **`fts5vocab` fuzzy typo recovery** (Damerau-Levenshtein, Jaro-Winkler, trigram Dice), **inline operators** (`from:`, `in:`, `has:`, `is:`, `type:`, `after:`, `before:`, `on:`, `year:`, `month:`, `time:`, `"phrase"`, `-exclude`, `~fuzzy`), structured facet filters, **clickable chronological density sparkline**, grouped timeline headers, safe Pango highlight markup, and CSV export (with score & match kind).
- **Authentic Instagram Replica Views**:
  - **Home Feed**: Story rings strip (full 9:16 **Story Viewer** with segmented progress bars & inline GStreamer video), Posts/Archived/Reposts feed.
  - **Explore & Media Vault**: True virtualized `GtkGridView` with infinite scroll, multi-facet filters (`Posts`, `Stories`, `Archived`, `DM Photos`, `DM Videos`, `Voice Notes`, `Unlinked Vault`, `No-Ext Photos` detected by magic bytes, `★ Saved`), and full **Lightbox Inspector** with EXIF metadata and inline video/audio playback.
  - **Reels**: Vertical 9:16 video viewer with inline playback, scrub, mute, bookmark, and Jump to Day.
  - **Messages (Direct)**: Two-pane replica with **unified fuzzy conversation + message-content search** directly in the Messages search bar, quick filters (`Media`, `Voice`, `Links`, `Sent`, `~Fuzzy`), fuzzy in-chat search, `ⓘ` Chat Details & Shared Media drawer, virtualized `GtkListView`, O(log N) cursor pagination, inline photo/video previews, **inline voice-note playback** (`.mp4`/`.ogg`/`.aac`/`.wav`), shared Reel/Post cards, reaction chips, pin threads, and `📅 Date` jumper.
  - **Activity & Social**: Connections diff (`Mutuals`, `Not Following Back`, `Fans Only`, `Close Friends`, `Blocked`, `Restricted`, `Unfollowed`, `Requests`, `Contacts`), Story Interactions (likes, views, polls, questions, quizzes, countdowns, sliders), Comments, Saved & Collections, Account & Logs (profile changes, logins, searches, ads, videos watched).
  - **Insights & Analytics**: Native Cairo **clickable multi-year Activity Heatmap** (click any day → Time Machine!), Yearly stacked volume bars, 7×24 Usage Clock, Storage Breakdown, Top Conversations, Top Reactions.
  - **Profile**: Avatar, `@username`, bio, counters (exact as-of Time Machine date), year highlight rings, Posts/Archived/Other/Reposts/Stories Grid/Profile History tabs.
- **Local Overlay (Read-Only Archive)**: Star/bookmark items, pin conversations, export any Time Machine day digest to **Markdown**, and export search results to **CSV**.
- **Format Support**: Meta **HTML exports** (primary, handles split `media/` vs `your_instagram_activity/media/` paths & extensionless files via magic bytes) + **JSON export fallback** (with Latin-1/UTF-8 mojibake decoding).

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+K` | Global Hybrid FTS5 + Fuzzy Search |
| `Ctrl+B` | Toggle compact icon rail sidebar |
| `Ctrl+T` | Cycle GPU Fluid → Turbo → Reduced Motion |
| `Ctrl+D` | Toggle IG Dark / IG Light theme |
| `Ctrl+0` | Reset date scope to Full History |
| `Ctrl++` / `Ctrl+−` / `Ctrl+Shift+0` | Adjust / reset live app DPI scale |
| `F11` | Toggle Fullscreen |
| `Alt+1` … `Alt+8` | Switch views (Home → Profile) |
| `Space` / `←` / `→` / `Esc` | Play/Pause, Prev/Next, Close in Story Viewer & Lightbox |

## CLI Usage

```bash
chronogram                                  # Launch GUI (reopens last archive)
chronogram --archive /home/youg/Insta       # Open a specific export folder
chronogram --day 2023-10-10 --page home     # Jump directly into Time Machine
chronogram --range 2023-06-01:2023-08-31    # Open an Archive Calendar interval
chronogram --dpi 120 --page search          # Launch at 125% DPI directly on Search
chronogram --scale 1.15 --page messages     # Launch at 115% scale on Messages
chronogram --turbo --page messages          # Open Messages in Turbo Mode
chronogram --ingest-only --archive <DIR>    # Build/update SQLite index headlessly
chronogram --bench --archive <DIR>          # Run ingestion & hybrid search benchmarks
chronogram --scale-test                     # Run 2M-message / 10-year stress test
```

## Measured Benchmarks (Release Build)

- **Real Archive (`/home/youg/Insta`, 6.2 GB, 22,295 files, 2020–2026)**:
  - Cold ingest (619,080 msgs, 797 threads, 1,854 stories, 172 posts, 13,399 activity, 1,088 connections, 21,358 media, FTS5): **11.5 s**, peak RSS **171.7 MB**, DB **177.0 MB** (incl. `idx_msg_kind_ts`)
  - Hybrid Fuzzy search (`"bonjor"` → `bonjour`, `bonjourr`, `bonjour🙃`): **32.1 ms** (115 hits)
  - Operator search (`has:audio` / `from:me has:media`): **3.0 ms** / **22.9 ms**
  - Time Machine full day snapshot: **38.8 ms** (cold) / **15–20 ms** (warm)
  - Top thread (158,223 msgs) page 100: **1.71 ms**
  - Connections diff: **0.61 ms**
- **Synthetic 10-Year Scale Test (2,000,000 msgs, 3,650 days, 1,000 threads, 10,000 stories)**:
  - Peak RSS: **168.7 MB**, DB: **517.4 MB**
  - 10-year heatmap stats: **2.8 ms**
  - Hybrid Fuzzy (`"bonjor linx"` → `bonjour`, `linux`) on 2M msgs: **658 ms** (100 hits)
  - Time Machine snapshot + bio rollback: **18.9 ms**
  - Thread page 120: **0.46 ms**

## Data Locations

- Source archive: **never modified** (read-only)
- SQLite index & exports: `~/.local/share/chronogram/`
- Thumbnail cache: `~/.cache/chronogram/thumbs/`
- Config: `~/.config/chronogram/config.json`
