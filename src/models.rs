use serde::{Deserialize, Serialize};

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchiveMeta {
    pub archive_root: String,
    pub export_format: String,
    pub owner_username: String,
    pub owner_name: String,
    pub owner_bio: String,
    pub owner_bio_link: String,
    pub owner_gender: String,
    pub owner_dob: String,
    pub owner_private: bool,
    pub owner_profile_photo: String,
    pub owner_aliases: Vec<String>,
    pub first_day_int: i32,
    pub last_day_int: i32,
    pub last_indexed_at: i64,
    pub total_parse_ms: u64,
    pub files_indexed: u64,
    pub files_skipped: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchiveCounts {
    pub messages: i64,
    pub threads: i64,
    pub stories: i64,
    pub posts: i64,
    pub archived_posts: i64,
    pub other_content: i64,
    pub reposts: i64,
    pub media_total: i64,
    pub media_bytes: i64,
    pub media_unlinked: i64,
    pub media_extless: i64,
    pub comments: i64,
    pub saved: i64,
    pub story_likes: i64,
    pub story_views: i64,
    pub story_interactions: i64,
    pub followers: i64,
    pub following: i64,
    pub profile_changes: i64,
    pub logins: i64,
    pub searches: i64,
    pub active_days: i64,
    pub bookmarks: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ProfileChange {
    pub id: i64,
    pub field: String,
    pub old_val: String,
    pub new_val: String,
    pub ts_sec: i64,
    pub day_int: i32,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ProfileSnapshot {
    pub as_of_day: Option<i32>,
    pub username: String,
    pub name: String,
    pub bio: String,
    pub bio_link: String,
    pub profile_photo_abs: Option<String>,
    pub is_private: bool,
    pub posts_count: i64,
    pub archived_count: i64,
    pub followers_count: i64,
    pub following_count: i64,
    pub stories_count: i64,
    pub changes_on_day: Vec<ProfileChange>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct MediaItem {
    pub id: i64,
    pub rel_path: String,
    pub abs_path: String,
    pub basename: String,
    pub source_cat: String,
    pub media_kind: String,
    pub mime: String,
    pub size_bytes: i64,
    pub width: i32,
    pub height: i32,
    pub duration_ms: i64,
    pub ts_sec: i64,
    pub day_int: i32,
    pub is_linked: bool,
    pub is_extless: bool,
    pub caption: String,
    pub title: String,
    pub device_id: String,
    pub camera_pos: String,
    pub latitude: f64,
    pub longitude: f64,
    pub subtitles_path: String,
    pub reactions_count: i32,
    pub is_archived: bool,
    pub is_draft: bool,
    pub is_bookmarked: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct PostItem {
    pub id: i64,
    pub post_kind: String,
    pub title: String,
    pub caption: String,
    pub url: String,
    pub owner_username: String,
    pub owner_name: String,
    pub hashtags: String,
    pub primary_media_id: Option<i64>,
    pub primary_media_path: Option<String>,
    pub primary_media_kind: Option<String>,
    pub media_paths: Vec<String>,
    pub subtitles_path: String,
    pub place: String,
    pub latitude: f64,
    pub longitude: f64,
    pub is_archived: bool,
    pub is_draft: bool,
    pub is_published: bool,
    pub ts_sec: i64,
    pub day_int: i32,
    pub is_bookmarked: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct StoryItem {
    pub id: i64,
    pub media_id: Option<i64>,
    pub abs_path: String,
    pub media_kind: String,
    pub title: String,
    pub caption: String,
    pub device_id: String,
    pub camera_pos: String,
    pub source_type: String,
    pub music_genre: String,
    pub reactions_count: i32,
    pub ts_sec: i64,
    pub day_int: i32,
    pub hour_of_day: i32,
    pub is_bookmarked: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ThreadSummary {
    pub id: i64,
    pub folder_key: String,
    pub category: String,
    pub title: String,
    pub is_group: bool,
    pub participants: Vec<String>,
    pub message_count: i64,
    pub media_count: i64,
    pub audio_count: i64,
    pub link_count: i64,
    pub first_ts: i64,
    pub last_ts: i64,
    pub first_day: i32,
    pub last_day: i32,
    pub last_preview: String,
    pub last_sender: String,
    pub is_pinned: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct MessageRow {
    pub id: i64,
    pub thread_id: i64,
    pub thread_title: String,
    pub sender: String,
    pub is_me: bool,
    pub text: String,
    pub msg_kind: String,
    pub media_path: String,
    pub media_id: Option<i64>,
    pub share_title: String,
    pub share_owner: String,
    pub share_url: String,
    pub reactions: String,
    pub call_info: String,
    pub ts_sec: i64,
    pub day_int: i32,
    pub hour_of_day: i32,
    pub is_bookmarked: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ActivityItem {
    pub id: i64,
    pub kind: String,
    pub actor: String,
    pub title: String,
    pub body: String,
    pub extra_json: String,
    pub url: String,
    pub media_path: String,
    pub collection: String,
    pub hashtags: String,
    pub ts_sec: i64,
    pub day_int: i32,
    pub hour_of_day: i32,
    pub is_bookmarked: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ConnectionItem {
    pub id: i64,
    pub list_kind: String,
    pub username: String,
    pub display_name: String,
    pub url: String,
    pub contact: String,
    pub ts_sec: i64,
    pub day_int: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DayStats {
    pub day_int: i32,
    pub msgs_sent: i64,
    pub msgs_recv: i64,
    pub active_threads: i64,
    pub stories: i64,
    pub posts: i64,
    pub archived_posts: i64,
    pub comments: i64,
    pub saved: i64,
    pub story_likes: i64,
    pub story_views: i64,
    pub story_interactions: i64,
    pub logins: i64,
    pub searches: i64,
    pub profile_changes: i64,
    pub media_files: i64,
    pub total_events: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct TimeMachineSnapshot {
    pub day_int: i32,
    pub cumulative: bool,
    pub stats: DayStats,
    pub profile: ProfileSnapshot,
    pub stories_24h: Vec<StoryItem>,
    pub posts: Vec<PostItem>,
    pub threads: Vec<ThreadSummary>,
    pub highlights: Vec<ActivityItem>,
    pub follows_gained: Vec<ConnectionItem>,
    pub following_added: Vec<ConnectionItem>,
    pub searches: Vec<ActivityItem>,
    pub logins: Vec<ActivityItem>,
    pub other_years_same_md: Vec<(i32, DayStats)>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct HourDowCell {
    pub dow: i32,
    pub hour: i32,
    pub total: i64,
    pub msgs: i64,
    pub stories: i64,
}

#[derive(Debug, Clone, Default)]
pub struct StorageBucket {
    pub label: String,
    pub count: i64,
    pub bytes: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchMatchKind {
    #[default]
    Exact,
    Phrase,
    Prefix,
    Fuzzy,
    Operator,
}

impl SearchMatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SearchMatchKind::Exact => "exact",
            SearchMatchKind::Phrase => "phrase",
            SearchMatchKind::Prefix => "prefix",
            SearchMatchKind::Fuzzy => "fuzzy",
            SearchMatchKind::Operator => "filter",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            SearchMatchKind::Phrase => 5,
            SearchMatchKind::Exact => 4,
            SearchMatchKind::Prefix => 3,
            SearchMatchKind::Fuzzy => 2,
            SearchMatchKind::Operator => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchFuzzyMode {
    Strict,
    #[default]
    Hybrid,
    Fuzzy,
}

impl SearchFuzzyMode {
    pub fn from_key(s: &str) -> Self {
        match s {
            "strict" => SearchFuzzyMode::Strict,
            "fuzzy" => SearchFuzzyMode::Fuzzy,
            _ => SearchFuzzyMode::Hybrid,
        }
    }

    pub fn as_key(self) -> &'static str {
        match self {
            SearchFuzzyMode::Strict => "strict",
            SearchFuzzyMode::Hybrid => "hybrid",
            SearchFuzzyMode::Fuzzy => "fuzzy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchSort {
    #[default]
    Relevance,
    Newest,
    Oldest,
    Timeline,
    Sender,
}

impl SearchSort {
    pub fn from_key(s: &str) -> Self {
        match s {
            "newest" => SearchSort::Newest,
            "oldest" => SearchSort::Oldest,
            "timeline" => SearchSort::Timeline,
            "sender" => SearchSort::Sender,
            _ => SearchSort::Relevance,
        }
    }

    pub fn as_key(self) -> &'static str {
        match self {
            SearchSort::Relevance => "relevance",
            SearchSort::Newest => "newest",
            SearchSort::Oldest => "oldest",
            SearchSort::Timeline => "timeline",
            SearchSort::Sender => "sender",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeOfDayFilter {
    #[default]
    Any,
    Night,     // 00..=05
    Morning,   // 06..=11
    Afternoon, // 12..=17
    Evening,   // 18..=23
}

impl TimeOfDayFilter {
    pub fn hour_bounds(self) -> Option<(i32, i32)> {
        match self {
            TimeOfDayFilter::Any => None,
            TimeOfDayFilter::Night => Some((0, 5)),
            TimeOfDayFilter::Morning => Some((6, 11)),
            TimeOfDayFilter::Afternoon => Some((12, 17)),
            TimeOfDayFilter::Evening => Some((18, 23)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DirectionFilter {
    #[default]
    All,
    Sent,
    Received,
}

#[derive(Debug, Clone)]
pub struct SearchFilter {
    pub scope: String,
    pub exact_day: Option<i32>,
    pub day_from: Option<i32>,
    pub day_to: Option<i32>,
    pub sender: String,
    pub thread_query: String,
    pub direction: DirectionFilter,
    pub msg_kind: String, // "", "text", "media", "photo", "video", "audio", "share", "call"
    pub has_media: bool,
    pub has_audio: bool,
    pub has_link: bool,
    pub has_reaction: bool,
    pub bookmarked_only: bool,
    pub min_len: usize,
    pub time_of_day: TimeOfDayFilter,
    pub fuzzy_mode: SearchFuzzyMode,
    pub sort: SearchSort,
    pub limit: i64,
}

impl Default for SearchFilter {
    fn default() -> Self {
        Self {
            scope: "all".into(),
            exact_day: None,
            day_from: None,
            day_to: None,
            sender: String::new(),
            thread_query: String::new(),
            direction: DirectionFilter::All,
            msg_kind: String::new(),
            has_media: false,
            has_audio: false,
            has_link: false,
            has_reaction: false,
            bookmarked_only: false,
            min_len: 0,
            time_of_day: TimeOfDayFilter::Any,
            fuzzy_mode: SearchFuzzyMode::Hybrid,
            sort: SearchSort::Relevance,
            limit: 200,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchTimelineBucket {
    pub label: String,
    pub day_from: i32,
    pub day_to: i32,
    pub count: i64,
}

#[derive(Debug, Clone, Default)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub total_estimated: usize,
    pub elapsed_ms: f64,
    pub fuzzy_expansions: Vec<(String, String)>,
    pub active_filter_chips: Vec<String>,
    pub timeline: Vec<SearchTimelineBucket>,
    pub used_fuzzy_fallback: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SearchResult {
    pub entity_type: String,
    pub entity_id: i64,
    pub thread_id: i64,
    pub title: String,
    pub subtitle: String,
    pub snippet: String,
    pub media_path: String,
    pub url: String,
    pub ts_sec: i64,
    pub day_int: i32,
    pub score: f32,
    pub match_kind: SearchMatchKind,
    pub matched_terms: Vec<String>,
    pub is_me: bool,
    pub msg_kind: String,
    #[allow(dead_code)]
    pub hour_of_day: i32,
}

#[derive(Debug, Clone, Default)]
pub struct IngestProgress {
    pub stage: String,
    pub current: usize,
    pub total: usize,
    pub detail: String,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaProvenance {
    #[default]
    Unknown,
    IgCamera,
    Uploaded,
    AppEffects,
    Reshare,
    DmSent,
    DmReceived,
}

impl MediaProvenance {
    pub fn short_badge(self) -> &'static str {
        match self {
            MediaProvenance::IgCamera => "IG CAM",
            MediaProvenance::Uploaded => "UPLOAD",
            MediaProvenance::AppEffects => "FX",
            MediaProvenance::Reshare => "RESHARE",
            MediaProvenance::DmSent => "SENT DM",
            MediaProvenance::DmReceived => "DM",
            MediaProvenance::Unknown => "",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaProvenance::IgCamera => "Taken with Instagram Camera",
            MediaProvenance::Uploaded => "Uploaded from Gallery / Library",
            MediaProvenance::AppEffects => "Instagram Creative Tool / Effect",
            MediaProvenance::Reshare => "Reshared Post / Reel",
            MediaProvenance::DmSent => "Sent in DM (Meta strips camera/gallery tag)",
            MediaProvenance::DmReceived => "Received in DM",
            MediaProvenance::Unknown => "Unclassified / Archive File",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GalleryAlbumKind {
    AllMedia,
    Photos,
    Videos,
    VoiceNotes,
    GifsStickers,
    Posts,
    Archived,
    Stories,
    ResharedStories,
    UnlinkedVault,
    Extless,
    Favorites,
    // User's own media & capture-origin splits
    YourAll,
    YourIgCameraVideos,
    YourIgCameraPhotos,
    YourUploadedVideos,
    YourUploadedPhotos,
    YourAppEffectsVideos,
    YourDmSentVideos,
    YourDmSentPhotos,
    // Smart groupings
    Year(i32),
    Person { sender: String, is_me: bool },
}

#[derive(Debug, Clone)]
pub struct GalleryAlbumSummary {
    pub kind: GalleryAlbumKind,
    pub title: String,
    pub subtitle: String,
    pub count: i64,
    pub bytes: i64,
    pub cover_path: String,
    pub cover_is_video: bool,
}

#[derive(Debug, Clone)]
pub struct PersonMediaSummary {
    pub sender: String,
    pub is_me: bool,
    pub total: i64,
    pub photos: i64,
    pub videos: i64,
    pub audio: i64,
    pub cover_path: String,
    pub cover_is_video: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UserCaptureBreakdown {
    pub ig_cam_videos: i64,
    pub ig_cam_photos: i64,
    pub uploaded_videos: i64,
    pub uploaded_photos: i64,
    pub app_effect_videos: i64,
    pub reshared_stories: i64,
    pub dm_sent_videos: i64,
    pub dm_sent_photos: i64,
    pub total_user_items: i64,
}

#[derive(Debug, Clone, Default)]
pub struct GalleryItem {
    pub media: MediaItem,
    pub sender: String,
    pub thread_title: String,
    pub is_me: bool,
    pub provenance: MediaProvenance,
    pub source_type: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaFilter {
    All,
    Posts,
    Stories,
    Archived,
    DmPhotos,
    DmVideos,
    DmAudio,
    VaultUnlinked,
    Extless,
    ImagesOnly,
    VideosOnly,
    Bookmarked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionViewKind {
    Followers,
    Following,
    Mutuals,
    NotFollowingBack,
    FansOnly,
    CloseFriends,
    Favorited,
    Blocked,
    Restricted,
    HideStoryFrom,
    RecentlyUnfollowed,
    PendingRequests,
    RecentRequests,
    ReceivedRequests,
    RemovedSuggestions,
    CustomLists,
    SyncedContacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateScope {
    /// Default: full archive history (e.g. 2020–2026 / 10+ years)
    AllHistory,
    /// Exact single day (Instagram Time Machine / Archive day view)
    SingleDay(i32),
    /// Inclusive interval [from, to] (Instagram Archive calendar interval)
    Range { from: i32, to: i32 },
    /// Cumulative Time Machine snapshot up to `day` (no future spoilers)
    AsOf(i32),
}

impl DateScope {
    /// Returns `(exact_day, range_from, range_to)` SQL bounds.
    /// For `AsOf(d)` -> `(None, None, Some(d))`, `Range { from, to }` -> `(None, Some(from), Some(to))`.
    pub fn bounds(self) -> (Option<i32>, Option<i32>, Option<i32>) {
        match self {
            DateScope::AllHistory => (None, None, None),
            DateScope::SingleDay(d) => (Some(d), None, None),
            DateScope::Range { from, to } => {
                let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
                (None, Some(lo), Some(hi))
            }
            DateScope::AsOf(d) => (None, None, Some(d)),
        }
    }

    pub fn is_all(self) -> bool {
        matches!(self, DateScope::AllHistory)
    }

    pub fn primary_day(self) -> Option<i32> {
        match self {
            DateScope::AllHistory => None,
            DateScope::SingleDay(d) | DateScope::AsOf(d) => Some(d),
            DateScope::Range { to, .. } => Some(to),
        }
    }

    pub fn label(self) -> String {
        match self {
            DateScope::AllHistory => "Full History".to_string(),
            DateScope::SingleDay(d) => day_int_to_pretty(d),
            DateScope::Range { from, to } => {
                let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
                format!("{} – {}", day_int_to_short(lo), day_int_to_short(hi))
            }
            DateScope::AsOf(d) => format!("As of {}", day_int_to_short(d)),
        }
    }
}

pub fn day_int_to_short(day: i32) -> String {
    if day <= 0 {
        return "—".to_string();
    }
    let y = day / 10000;
    let m = ((day / 100) % 100) as usize;
    let d = day % 100;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mn = if (1..=12).contains(&m) { MONTHS[m - 1] } else { "?" };
    format!("{mn} {d}, '{:02}", y % 100)
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ThreadStats {
    pub total_msgs: i64,
    pub sent_msgs: i64,
    pub recv_msgs: i64,
    pub media_msgs: i64,
    pub audio_msgs: i64,
    pub share_msgs: i64,
    pub call_msgs: i64,
    pub first_day: i32,
    pub last_day: i32,
    pub peak_day: i32,
    pub peak_day_count: i64,
    pub top_reactions: Vec<(String, i64)>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct DmContentHit {
    pub msg_id: i64,
    pub thread_id: i64,
    pub thread_title: String,
    pub sender: String,
    pub is_me: bool,
    pub snippet: String,
    pub msg_kind: String,
    pub ts_sec: i64,
    pub day_int: i32,
    pub score: f32,
    pub match_kind: SearchMatchKind,
    pub matched_terms: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct MonthThumbCell {
    pub day_int: i32,
    pub story_count: i64,
    pub post_count: i64,
    pub msg_count: i64,
    pub thumb_path: String,
    pub is_video: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPage {
    Feed,
    Search,
    Explore,
    Reels,
    Messages,
    Activity,
    Insights,
    Profile,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct BookmarkRow {
    pub entity_type: String,
    pub entity_id: i64,
    pub note: String,
    pub tags: String,
    pub created_at: i64,
    pub title: String,
    pub preview: String,
    pub day_int: i32,
    pub thread_id: i64,
    pub media_path: String,
}

#[derive(Debug, Clone, Default)]
pub struct DayDigestExport {
    pub day_int: i32,
    pub profile: ProfileSnapshot,
    pub stats: DayStats,
    pub stories: Vec<StoryItem>,
    pub posts: Vec<PostItem>,
    pub messages_sample: Vec<MessageRow>,
    pub activities: Vec<ActivityItem>,
}

pub fn day_int_to_string(day: i32) -> String {
    if day <= 0 {
        return "—".to_string();
    }
    let y = day / 10000;
    let m = (day / 100) % 100;
    let d = day % 100;
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn day_int_to_pretty(day: i32) -> String {
    if day <= 0 {
        return "Unknown date".to_string();
    }
    let y = day / 10000;
    let m = ((day / 100) % 100) as usize;
    let d = day % 100;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mn = if (1..=12).contains(&m) {
        MONTHS[m - 1]
    } else {
        "???"
    };
    format!("{mn} {d}, {y}")
}

pub fn format_ts(ts: i64) -> String {
    use chrono::{DateTime, Utc};
    if ts <= 0 {
        return "—".to_string();
    }
    DateTime::<Utc>::from_timestamp(ts, 0)
        .map(|dt| dt.format("%b %d, %Y %H:%M").to_string())
        .unwrap_or_else(|| "—".to_string())
}

pub fn format_ts_time(ts: i64) -> String {
    use chrono::{DateTime, Utc};
    if ts <= 0 {
        return String::new();
    }
    DateTime::<Utc>::from_timestamp(ts, 0)
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn format_bytes(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b < 1024.0 {
        format!("{b:.0} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_compact(n: i64) -> String {
    let abs = n.abs() as f64;
    if abs >= 1_000_000.0 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if abs >= 10_000.0 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        // thin thousands separator
        let s = n.to_string();
        let bytes = s.as_bytes();
        let mut out = String::with_capacity(s.len() + 4);
        let neg = bytes.first() == Some(&b'-');
        let digits = if neg { &bytes[1..] } else { bytes };
        if neg {
            out.push('-');
        }
        for (i, ch) in digits.iter().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(*ch as char);
        }
        out
    }
}
