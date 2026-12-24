pub const SCHEMA_VERSION: &str = "2";

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS indexed_files (
    rel_path     TEXT PRIMARY KEY,
    size_bytes   INTEGER NOT NULL,
    mtime_sec    INTEGER NOT NULL,
    category     TEXT NOT NULL,
    record_count INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS profile_changes (
    id          INTEGER PRIMARY KEY,
    field       TEXT NOT NULL,
    old_val     TEXT NOT NULL DEFAULT '',
    new_val     TEXT NOT NULL DEFAULT '',
    ts_sec      INTEGER NOT NULL DEFAULT 0,
    day_int     INTEGER NOT NULL DEFAULT 0,
    source_file TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_profile_changes_field_ts ON profile_changes(field, ts_sec, id);
CREATE INDEX IF NOT EXISTS idx_profile_changes_day ON profile_changes(day_int);

CREATE TABLE IF NOT EXISTS media (
    id              INTEGER PRIMARY KEY,
    rel_path        TEXT NOT NULL UNIQUE,
    basename        TEXT NOT NULL,
    source_cat      TEXT NOT NULL,
    media_kind      TEXT NOT NULL,
    mime            TEXT NOT NULL DEFAULT '',
    size_bytes      INTEGER NOT NULL DEFAULT 0,
    width           INTEGER NOT NULL DEFAULT 0,
    height          INTEGER NOT NULL DEFAULT 0,
    duration_ms     INTEGER NOT NULL DEFAULT 0,
    ts_sec          INTEGER NOT NULL DEFAULT 0,
    day_int         INTEGER NOT NULL DEFAULT 0,
    is_linked       INTEGER NOT NULL DEFAULT 0,
    is_extless      INTEGER NOT NULL DEFAULT 0,
    caption         TEXT NOT NULL DEFAULT '',
    title           TEXT NOT NULL DEFAULT '',
    device_id       TEXT NOT NULL DEFAULT '',
    camera_pos      TEXT NOT NULL DEFAULT '',
    latitude        REAL NOT NULL DEFAULT 0,
    longitude       REAL NOT NULL DEFAULT 0,
    subtitles_path  TEXT NOT NULL DEFAULT '',
    reactions_count INTEGER NOT NULL DEFAULT 0,
    is_archived     INTEGER NOT NULL DEFAULT 0,
    is_draft        INTEGER NOT NULL DEFAULT 0,
    source_file     TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_media_cat_day ON media(source_cat, day_int DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_media_kind_day ON media(media_kind, day_int DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_media_day ON media(day_int DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_media_linked ON media(is_linked, source_cat);
CREATE INDEX IF NOT EXISTS idx_media_extless ON media(is_extless, day_int DESC);
CREATE INDEX IF NOT EXISTS idx_media_ts ON media(ts_sec DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_media_basename ON media(basename);

CREATE TABLE IF NOT EXISTS posts (
    id                  INTEGER PRIMARY KEY,
    post_kind           TEXT NOT NULL,
    title               TEXT NOT NULL DEFAULT '',
    caption             TEXT NOT NULL DEFAULT '',
    url                 TEXT NOT NULL DEFAULT '',
    owner_username      TEXT NOT NULL DEFAULT '',
    owner_name          TEXT NOT NULL DEFAULT '',
    hashtags            TEXT NOT NULL DEFAULT '',
    media_ids           TEXT NOT NULL DEFAULT '',
    media_paths         TEXT NOT NULL DEFAULT '',
    primary_media_id    INTEGER,
    subtitles_path      TEXT NOT NULL DEFAULT '',
    place               TEXT NOT NULL DEFAULT '',
    latitude            REAL NOT NULL DEFAULT 0,
    longitude           REAL NOT NULL DEFAULT 0,
    is_archived         INTEGER NOT NULL DEFAULT 0,
    is_draft            INTEGER NOT NULL DEFAULT 0,
    is_published        INTEGER NOT NULL DEFAULT 1,
    is_paid_partnership INTEGER NOT NULL DEFAULT 0,
    is_ai_generated     INTEGER NOT NULL DEFAULT 0,
    file_size_bytes     INTEGER NOT NULL DEFAULT 0,
    width               INTEGER NOT NULL DEFAULT 0,
    height              INTEGER NOT NULL DEFAULT 0,
    duration_ms         INTEGER NOT NULL DEFAULT 0,
    ts_sec              INTEGER NOT NULL DEFAULT 0,
    day_int             INTEGER NOT NULL DEFAULT 0,
    source_file         TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_posts_kind_day ON posts(post_kind, day_int DESC, ts_sec DESC);
CREATE INDEX IF NOT EXISTS idx_posts_day ON posts(day_int DESC, ts_sec DESC);
CREATE INDEX IF NOT EXISTS idx_posts_ts ON posts(ts_sec DESC, id DESC);

CREATE TABLE IF NOT EXISTS stories (
    id              INTEGER PRIMARY KEY,
    media_id        INTEGER,
    media_rel_path  TEXT NOT NULL DEFAULT '',
    media_kind      TEXT NOT NULL DEFAULT 'video',
    title           TEXT NOT NULL DEFAULT '',
    caption         TEXT NOT NULL DEFAULT '',
    device_id       TEXT NOT NULL DEFAULT '',
    camera_pos      TEXT NOT NULL DEFAULT '',
    source_type     TEXT NOT NULL DEFAULT '',
    music_genre     TEXT NOT NULL DEFAULT '',
    reactions_count INTEGER NOT NULL DEFAULT 0,
    ts_sec          INTEGER NOT NULL DEFAULT 0,
    day_int         INTEGER NOT NULL DEFAULT 0,
    hour_of_day     INTEGER NOT NULL DEFAULT 0,
    source_file     TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_stories_day ON stories(day_int DESC, ts_sec DESC);
CREATE INDEX IF NOT EXISTS idx_stories_ts ON stories(ts_sec DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_stories_media ON stories(media_id);

CREATE TABLE IF NOT EXISTS threads (
    id                INTEGER PRIMARY KEY,
    folder_key        TEXT NOT NULL UNIQUE,
    category          TEXT NOT NULL,
    title             TEXT NOT NULL,
    title_norm        TEXT NOT NULL,
    is_group          INTEGER NOT NULL DEFAULT 0,
    participants_json TEXT NOT NULL DEFAULT '[]',
    message_count     INTEGER NOT NULL DEFAULT 0,
    media_count       INTEGER NOT NULL DEFAULT 0,
    audio_count       INTEGER NOT NULL DEFAULT 0,
    link_count        INTEGER NOT NULL DEFAULT 0,
    first_ts          INTEGER NOT NULL DEFAULT 0,
    last_ts           INTEGER NOT NULL DEFAULT 0,
    first_day         INTEGER NOT NULL DEFAULT 0,
    last_day          INTEGER NOT NULL DEFAULT 0,
    last_preview      TEXT NOT NULL DEFAULT '',
    last_sender       TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_threads_cat_ts ON threads(category, last_ts DESC);
CREATE INDEX IF NOT EXISTS idx_threads_ts ON threads(last_ts DESC);
CREATE INDEX IF NOT EXISTS idx_threads_count ON threads(message_count DESC);
CREATE INDEX IF NOT EXISTS idx_threads_title ON threads(title_norm);
CREATE INDEX IF NOT EXISTS idx_threads_days ON threads(first_day, last_day);

CREATE TABLE IF NOT EXISTS messages (
    id          INTEGER PRIMARY KEY,
    thread_id   INTEGER NOT NULL,
    sender      TEXT NOT NULL DEFAULT '',
    is_me       INTEGER NOT NULL DEFAULT 0,
    text        TEXT NOT NULL DEFAULT '',
    msg_kind    TEXT NOT NULL DEFAULT 'text',
    media_path  TEXT NOT NULL DEFAULT '',
    media_id    INTEGER,
    share_title TEXT NOT NULL DEFAULT '',
    share_owner TEXT NOT NULL DEFAULT '',
    share_url   TEXT NOT NULL DEFAULT '',
    reactions   TEXT NOT NULL DEFAULT '',
    call_info   TEXT NOT NULL DEFAULT '',
    ts_sec      INTEGER NOT NULL DEFAULT 0,
    day_int     INTEGER NOT NULL DEFAULT 0,
    hour_of_day INTEGER NOT NULL DEFAULT 0,
    dow         INTEGER NOT NULL DEFAULT 0,
    seq_in_file INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_msg_thread_ts ON messages(thread_id, ts_sec DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_msg_thread_kind ON messages(thread_id, msg_kind, ts_sec DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_msg_day ON messages(day_int, thread_id, ts_sec);
CREATE INDEX IF NOT EXISTS idx_msg_ts ON messages(ts_sec DESC, id DESC);

CREATE TABLE IF NOT EXISTS activity (
    id          INTEGER PRIMARY KEY,
    kind        TEXT NOT NULL,
    actor       TEXT NOT NULL DEFAULT '',
    actor_norm  TEXT NOT NULL DEFAULT '',
    title       TEXT NOT NULL DEFAULT '',
    body        TEXT NOT NULL DEFAULT '',
    extra_json  TEXT NOT NULL DEFAULT '',
    url         TEXT NOT NULL DEFAULT '',
    media_path  TEXT NOT NULL DEFAULT '',
    collection  TEXT NOT NULL DEFAULT '',
    hashtags    TEXT NOT NULL DEFAULT '',
    ts_sec      INTEGER NOT NULL DEFAULT 0,
    day_int     INTEGER NOT NULL DEFAULT 0,
    hour_of_day INTEGER NOT NULL DEFAULT 0,
    source_file TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_act_kind_day ON activity(kind, day_int DESC, ts_sec DESC);
CREATE INDEX IF NOT EXISTS idx_act_day ON activity(day_int DESC, ts_sec DESC);
CREATE INDEX IF NOT EXISTS idx_act_actor ON activity(actor_norm, kind);
CREATE INDEX IF NOT EXISTS idx_act_collection ON activity(collection, ts_sec DESC);

CREATE TABLE IF NOT EXISTS connections (
    id            INTEGER PRIMARY KEY,
    list_kind     TEXT NOT NULL,
    username      TEXT NOT NULL,
    username_norm TEXT NOT NULL,
    display_name  TEXT NOT NULL DEFAULT '',
    url           TEXT NOT NULL DEFAULT '',
    contact       TEXT NOT NULL DEFAULT '',
    ts_sec        INTEGER NOT NULL DEFAULT 0,
    day_int       INTEGER NOT NULL DEFAULT 0,
    source_file   TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_conn_kind_user ON connections(list_kind, username_norm);
CREATE INDEX IF NOT EXISTS idx_conn_kind_day ON connections(list_kind, day_int DESC, ts_sec DESC);
CREATE INDEX IF NOT EXISTS idx_conn_user ON connections(username_norm);

CREATE TABLE IF NOT EXISTS daily_stats (
    day_int            INTEGER PRIMARY KEY,
    msgs_sent          INTEGER NOT NULL DEFAULT 0,
    msgs_recv          INTEGER NOT NULL DEFAULT 0,
    active_threads     INTEGER NOT NULL DEFAULT 0,
    stories            INTEGER NOT NULL DEFAULT 0,
    posts              INTEGER NOT NULL DEFAULT 0,
    archived_posts     INTEGER NOT NULL DEFAULT 0,
    comments           INTEGER NOT NULL DEFAULT 0,
    saved              INTEGER NOT NULL DEFAULT 0,
    story_likes        INTEGER NOT NULL DEFAULT 0,
    story_views        INTEGER NOT NULL DEFAULT 0,
    story_interactions INTEGER NOT NULL DEFAULT 0,
    logins             INTEGER NOT NULL DEFAULT 0,
    searches           INTEGER NOT NULL DEFAULT 0,
    profile_changes    INTEGER NOT NULL DEFAULT 0,
    media_files        INTEGER NOT NULL DEFAULT 0,
    total_events       INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS hour_dow_stats (
    dow     INTEGER NOT NULL,
    hour    INTEGER NOT NULL,
    msgs    INTEGER NOT NULL DEFAULT 0,
    stories INTEGER NOT NULL DEFAULT 0,
    comments INTEGER NOT NULL DEFAULT 0,
    story_likes INTEGER NOT NULL DEFAULT 0,
    saved   INTEGER NOT NULL DEFAULT 0,
    total   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(dow, hour)
);

CREATE TABLE IF NOT EXISTS bookmarks (
    id          INTEGER PRIMARY KEY,
    entity_type TEXT NOT NULL,
    entity_id   INTEGER NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    tags        TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL DEFAULT 0,
    UNIQUE(entity_type, entity_id)
);

CREATE TABLE IF NOT EXISTS thread_tags (
    thread_id   INTEGER PRIMARY KEY,
    is_pinned   INTEGER NOT NULL DEFAULT 0,
    is_hidden   INTEGER NOT NULL DEFAULT 0,
    custom_note TEXT NOT NULL DEFAULT ''
);

-- External-content FTS5 tables (zero duplicated text on disk!)
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    text,
    share_title,
    share_owner,
    sender,
    content='messages',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE VIRTUAL TABLE IF NOT EXISTS activity_fts USING fts5(
    actor,
    title,
    body,
    collection,
    hashtags,
    url,
    content='activity',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE VIRTUAL TABLE IF NOT EXISTS posts_fts USING fts5(
    title,
    caption,
    owner_username,
    hashtags,
    place,
    content='posts',
    content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
"#;
