pub mod export;
pub mod player;

use crate::config::thumb_dir_for;
use gtk4::gdk;
use gtk4::gdk::prelude::TextureExt;
use gtk4::glib;
use lru::LruCache;
use sha1::{Digest, Sha1};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

struct ThumbJob {
    key: String,
    abs_path: PathBuf,
    is_video: bool,
    thumb_path: PathBuf,
    size_px: u32,
    job_gen: u64,
}

struct ThumbDone {
    key: String,
    jpeg_bytes: Vec<u8>,
    job_gen: u64,
}

struct SharedQueue {
    jobs: Mutex<VecDeque<ThumbJob>>,
    cv: Condvar,
    shutdown: AtomicBool,
    generation: AtomicU64,
}

type PendingCallbacks = Vec<Box<dyn FnOnce(Option<gdk::Texture>)>>;

#[derive(Clone)]
pub struct ThumbCache {
    thumb_dir: PathBuf,
    queue: Arc<SharedQueue>,
    mem: Rc<RefCell<LruCache<String, gdk::Texture>>>,
    pending: Rc<RefCell<std::collections::HashMap<String, PendingCallbacks>>>,
    done_rx: Arc<Mutex<VecDeque<ThumbDone>>>,
    turbo_mode: Rc<RefCell<bool>>,
    approx_bytes: Rc<RefCell<usize>>,
}

impl ThumbCache {
    pub fn new(archive_root: &Path, turbo_mode: bool) -> Self {
        let thumb_dir = thumb_dir_for(archive_root);
        let queue = Arc::new(SharedQueue {
            jobs: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
            generation: AtomicU64::new(1),
        });
        let done_rx: Arc<Mutex<VecDeque<ThumbDone>>> = Arc::new(Mutex::new(VecDeque::new()));

        // Cap worker threads low so low-end laptops stay silky smooth
        let worker_count = if turbo_mode { 2 } else { 3 };
        for i in 0..worker_count {
            let q = Arc::clone(&queue);
            let done = Arc::clone(&done_rx);
            let _ = thread::Builder::new()
                .name(format!("cg-thumb-{i}"))
                .spawn(move || worker_loop(q, done));
        }

        let max_entries = NonZeroUsize::new(if turbo_mode { 220 } else { 420 }).unwrap();
        let cache = Self {
            thumb_dir,
            queue,
            mem: Rc::new(RefCell::new(LruCache::new(max_entries))),
            pending: Rc::new(RefCell::new(std::collections::HashMap::new())),
            done_rx,
            turbo_mode: Rc::new(RefCell::new(turbo_mode)),
            approx_bytes: Rc::new(RefCell::new(0)),
        };

        // Drain completed thumbnail jobs quickly on GTK main loop
        let cache_poll = cache.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
            cache_poll.drain_done();
            glib::ControlFlow::Continue
        });

        cache
    }

    pub fn set_turbo(&self, turbo: bool) {
        *self.turbo_mode.borrow_mut() = turbo;
        let target = if turbo { 220 } else { 420 };
        self.mem.borrow_mut().resize(NonZeroUsize::new(target).unwrap());
    }

    pub fn bump_generation(&self) {
        self.queue.generation.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut j) = self.queue.jobs.lock() {
            j.clear();
        }
        self.pending.borrow_mut().clear();
    }

    pub fn cached_count(&self) -> usize {
        self.mem.borrow().len()
    }

    pub fn key_for(abs_path: &str, size_px: u32) -> String {
        let mut h = Sha1::new();
        h.update(abs_path.as_bytes());
        h.update(b":");
        h.update(size_px.to_le_bytes());
        let d = h.finalize();
        let mut hex = String::with_capacity(24);
        for b in &d[..12] {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    pub fn request<F>(&self, abs_path: &str, is_video: bool, size_px: u32, cb: F)
    where
        F: FnOnce(Option<gdk::Texture>) + 'static,
    {
        if abs_path.is_empty() {
            cb(None);
            return;
        }
        let key = Self::key_for(abs_path, size_px);
        if let Some(tex) = self.mem.borrow_mut().get(&key) {
            cb(Some(tex.clone()));
            return;
        }

        let mut pend = self.pending.borrow_mut();
        if let Some(list) = pend.get_mut(&key) {
            list.push(Box::new(cb));
            return;
        }
        pend.insert(key.clone(), vec![Box::new(cb)]);
        drop(pend);

        let thumb_path = self.thumb_dir.join(format!("{key}.jpg"));
        let job_gen = self.queue.generation.load(Ordering::Relaxed);
        let job = ThumbJob {
            key,
            abs_path: PathBuf::from(abs_path),
            is_video,
            thumb_path,
            size_px,
            job_gen,
        };
        if let Ok(mut jobs) = self.queue.jobs.lock() {
            // LIFO prioritization so currently visible scrolled viewport items load first!
            if jobs.len() > 160 {
                jobs.pop_front();
            }
            jobs.push_back(job);
            self.queue.cv.notify_one();
        }
    }

    fn drain_done(&self) {
        let mut batch = Vec::new();
        if let Ok(mut done) = self.done_rx.lock() {
            for _ in 0..48 {
                if let Some(item) = done.pop_front() {
                    batch.push(item);
                } else {
                    break;
                }
            }
        }
        if batch.is_empty() {
            return;
        }
        let cur_gen = self.queue.generation.load(Ordering::Relaxed);
        for item in batch {
            let tex = if item.jpeg_bytes.is_empty() {
                None
            } else {
                let bytes = glib::Bytes::from(&item.jpeg_bytes);
                gdk::Texture::from_bytes(&bytes).ok()
            };
            if let Some(ref t) = tex {
                let est = (t.width().max(1) * t.height().max(1) * 4) as usize;
                let mut mem = self.mem.borrow_mut();
                mem.put(item.key.clone(), t.clone());
                *self.approx_bytes.borrow_mut() = mem.len() * est;
            }
            if item.job_gen == cur_gen
                && let Some(cbs) = self.pending.borrow_mut().remove(&item.key)
            {
                for cb in cbs {
                    cb(tex.clone());
                }
            } else {
                self.pending.borrow_mut().remove(&item.key);
            }
        }
    }

    pub fn shutdown(&self) {
        self.queue.shutdown.store(true, Ordering::Relaxed);
        self.queue.cv.notify_all();
    }
}

fn worker_loop(queue: Arc<SharedQueue>, done_rx: Arc<Mutex<VecDeque<ThumbDone>>>) {
    loop {
        let job = {
            let Ok(mut jobs) = queue.jobs.lock() else {
                break;
            };
            while jobs.is_empty() && !queue.shutdown.load(Ordering::Relaxed) {
                jobs = match queue.cv.wait(jobs) {
                    Ok(j) => j,
                    Err(_) => return,
                };
            }
            if queue.shutdown.load(Ordering::Relaxed) {
                return;
            }
            // Pop from front so top-to-bottom visible grid tiles always load in reading order!
            jobs.pop_front()
        };

        let Some(job) = job else {
            continue;
        };
        if job.job_gen != queue.generation.load(Ordering::Relaxed) {
            continue;
        }

        let jpeg_bytes = if job.thumb_path.is_file() {
            fs::read(&job.thumb_path).unwrap_or_default()
        } else {
            let generated = if job.is_video {
                generate_video_thumb(&job.abs_path, &job.thumb_path, job.size_px)
            } else {
                generate_image_thumb(&job.abs_path, &job.thumb_path, job.size_px)
            };
            if generated {
                fs::read(&job.thumb_path).unwrap_or_default()
            } else {
                Vec::new()
            }
        };

        if let Ok(mut done) = done_rx.lock() {
            done.push_back(ThumbDone {
                key: job.key,
                jpeg_bytes,
                job_gen: job.job_gen,
            });
        }
    }
}

fn generate_image_thumb(src: &Path, dst: &Path, size_px: u32) -> bool {
    if !src.is_file() {
        return false;
    }
    // Fast pure-Rust decode via `image` crate (supports extensionless files via content sniffing!)
    if let Ok(reader) = image::ImageReader::open(src)
        && let Ok(guessed) = reader.with_guessed_format()
        && let Ok(img) = guessed.decode()
    {
        let thumb = img.thumbnail(size_px, size_px);
        let rgb = thumb.to_rgb8();
        let mut buf = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 80);
        if enc
            .encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .is_ok()
        {
            if let Some(p) = dst.parent() {
                let _ = fs::create_dir_all(p);
            }
            return fs::write(dst, buf).is_ok();
        }
    }
    // Fallback for HEIC / JXL / tricky formats via ffmpeg
    ffmpeg_thumb(src, dst, size_px, false)
}

fn generate_video_thumb(src: &Path, dst: &Path, size_px: u32) -> bool {
    if !src.is_file() {
        return false;
    }
    ffmpeg_thumb(src, dst, size_px, true)
}

fn ffmpeg_thumb(src: &Path, dst: &Path, size_px: u32, seek: bool) -> bool {
    if let Some(p) = dst.parent() {
        let _ = fs::create_dir_all(p);
    }
    let scale = format!("scale='min({size_px},iw)':'min({size_px},ih)':force_original_aspect_ratio=decrease");
    let mut cmd = Command::new("ffmpeg");
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .arg("-y")
        .arg("-loglevel")
        .arg("error");
    if seek {
        cmd.arg("-ss").arg("0.4");
    }
    cmd.arg("-i")
        .arg(src)
        .arg("-frames:v")
        .arg("1")
        .arg("-vf")
        .arg(&scale)
        .arg("-q:v")
        .arg("4")
        .arg("-f")
        .arg("mjpeg")
        .arg(dst);
    if let Ok(st) = cmd.status()
        && st.success()
        && dst.is_file()
    {
        return true;
    }
    // Retry video at 0.0s for ultra-short clips
    if seek {
        let mut cmd2 = Command::new("ffmpeg");
        cmd2.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .arg("-y")
            .arg("-loglevel")
            .arg("error")
            .arg("-i")
            .arg(src)
            .arg("-frames:v")
            .arg("1")
            .arg("-vf")
            .arg(&scale)
            .arg("-q:v")
            .arg("4")
            .arg("-f")
            .arg("mjpeg")
            .arg(dst);
        return cmd2.status().is_ok_and(|s| s.success()) && dst.is_file();
    }
    false
}

/// Open a file externally (mpv for media when available, otherwise OS default handler).
pub fn open_external(path: &str) {
    if path.is_empty() {
        return;
    }
    let lower = path.to_ascii_lowercase();
    let is_av = lower.ends_with(".mp4")
        || lower.ends_with(".mov")
        || lower.ends_with(".ogg")
        || lower.ends_with(".aac")
        || lower.ends_with(".wav")
        || lower.ends_with(".webm");
    if is_av
        && Command::new("mpv")
            .arg("--force-window=yes")
            .arg(path)
            .spawn()
            .is_ok()
    {
        return;
    }
    #[cfg(windows)]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", path]).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

pub fn reveal_in_file_manager(path: &str) {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer").arg(format!("/select,{path}")).spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(parent) = Path::new(path).parent() {
            let _ = Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

pub fn open_url(url: &str) {
    if url.starts_with("http://") || url.starts_with("https://") {
        #[cfg(windows)]
        {
            let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = Command::new("xdg-open").arg(url).spawn();
        }
    }
}
