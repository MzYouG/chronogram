use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::{Path, PathBuf};

fn default_ui_scale() -> f64 {
    1.0
}

fn default_search_fuzzy_mode() -> String {
    "hybrid".to_string()
}

fn default_search_sort_mode() -> String {
    "relevance".to_string()
}

pub fn clamp_ui_scale(s: f64) -> f64 {
    if !s.is_finite() {
        return 1.0;
    }
    ((s.clamp(0.75, 1.75)) * 100.0).round() / 100.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub active_archive: Option<String>,
    pub recent_archives: Vec<String>,
    pub dark_theme: bool,
    pub turbo_mode: bool,
    pub time_machine_cumulative: bool,
    pub last_time_machine_day: Option<i32>,
    pub thumb_cache_max_mb: u64,
    pub show_telemetry: bool,
    pub autoplay_reels: bool,
    pub muted_default: bool,
    pub reduced_motion: bool,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f64,
    #[serde(default)]
    pub sidebar_compact: bool,
    #[serde(default = "default_search_fuzzy_mode")]
    pub search_fuzzy_mode: String,
    #[serde(default = "default_search_sort_mode")]
    pub search_sort_mode: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            active_archive: None,
            recent_archives: Vec::new(),
            dark_theme: true,
            turbo_mode: false, // Hardware-accelerated GPU Fluid mode by default on GPU laptops!
            time_machine_cumulative: false,
            last_time_machine_day: None,
            thumb_cache_max_mb: 512,
            show_telemetry: true,
            autoplay_reels: false,
            muted_default: false,
            reduced_motion: false,
            ui_scale: 1.0,
            sidebar_compact: false,
            search_fuzzy_mode: default_search_fuzzy_mode(),
            search_sort_mode: default_search_sort_mode(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("chronogram")
}

pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("chronogram")
}

pub fn cache_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("cache"))
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("chronogram")
}

pub fn archive_id(archive_root: &Path) -> String {
    let canon = fs::canonicalize(archive_root).unwrap_or_else(|_| archive_root.to_path_buf());
    let mut h = Sha1::new();
    h.update(canon.to_string_lossy().as_bytes());
    let digest = h.finalize();
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub fn db_path_for(archive_root: &Path) -> PathBuf {
    let dir = data_dir().join("archives");
    let _ = fs::create_dir_all(&dir);
    dir.join(format!("{}.sqlite", archive_id(archive_root)))
}

pub fn thumb_dir_for(archive_root: &Path) -> PathBuf {
    let dir = cache_dir().join("thumbs").join(archive_id(archive_root));
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_config() -> AppConfig {
    let p = config_dir().join("config.json");
    if let Ok(text) = fs::read_to_string(&p)
        && let Ok(cfg) = serde_json::from_str::<AppConfig>(&text)
    {
        return cfg;
    }
    AppConfig::default()
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    let dir = config_dir();
    fs::create_dir_all(&dir).context("create config dir")?;
    let p = dir.join("config.json");
    let json = serde_json::to_string_pretty(cfg)?;
    fs::write(p, json).context("write config.json")?;
    Ok(())
}

pub fn add_recent(cfg: &mut AppConfig, path: &Path) {
    let s = path.to_string_lossy().to_string();
    cfg.recent_archives.retain(|x| x != &s);
    cfg.recent_archives.insert(0, s.clone());
    cfg.recent_archives.truncate(12);
    cfg.active_archive = Some(s);
}

pub fn current_rss_mb() -> f64 {
    if let Ok(status) = fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:")
                && let Some(kb_str) = rest.split_whitespace().next()
                && let Ok(kb) = kb_str.parse::<f64>()
            {
                return kb / 1024.0;
            }
        }
    }
    0.0
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    total += meta.len();
                } else if meta.is_dir() {
                    total += dir_size_bytes(&entry.path());
                }
            }
        }
    }
    total
}

pub fn clear_thumb_cache(archive_root: &Path) -> u64 {
    let dir = thumb_dir_for(archive_root);
    let freed = dir_size_bytes(&dir);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    freed
}
