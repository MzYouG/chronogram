use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gtk4::gdk;
use gtk4::glib;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

struct FrameSlot {
    width: i32,
    height: i32,
    data: Vec<u8>,
    dirty: bool,
    eos: bool,
}

/// Reusable single-pipeline GStreamer video & voice-note player.
/// Renders frames directly into a `gtk4::Picture` with ZERO external windows
/// and tears down to `gst::State::Null` when stopped (low-RAM friendly!).
pub struct MediaPlayer {
    pipeline: Option<gst::Element>,
    slot: Arc<Mutex<FrameSlot>>,
    picture: Option<gtk4::Picture>,
    timer: Option<glib::SourceId>,
    audio_only: bool,
    looping: bool,
    muted: bool,
    rate: f64,
    uri: String,
    playing: bool,
    on_progress: Option<Rc<dyn Fn(f64, f64, bool)>>, // (pos_sec, dur_sec, ended)
}

impl MediaPlayer {
    pub fn init_gstreamer() {
        let _ = gst::init();
    }

    pub fn new() -> Self {
        Self::init_gstreamer();
        Self {
            pipeline: None,
            slot: Arc::new(Mutex::new(FrameSlot {
                width: 0,
                height: 0,
                data: Vec::new(),
                dirty: false,
                eos: false,
            })),
            picture: None,
            timer: None,
            audio_only: false,
            looping: false,
            muted: false,
            rate: 1.0,
            uri: String::new(),
            playing: false,
            on_progress: None,
        }
    }

    pub fn stop(&mut self) {
        if let Some(src) = self.timer.take() {
            src.remove();
        }
        if let Some(pipe) = self.pipeline.take() {
            let _ = pipe.set_state(gst::State::Null);
        }
        if let Ok(mut s) = self.slot.lock() {
            s.dirty = false;
            s.eos = false;
            s.data.clear();
        }
        self.playing = false;
        self.uri.clear();
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Some(ref p) = self.pipeline {
            p.set_property("mute", muted);
        }
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
        if let Some(ref p) = self.pipeline {
            let pos = p
                .query_position::<gst::ClockTime>()
                .unwrap_or(gst::ClockTime::ZERO);
            let _ = p.seek(
                rate,
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                pos,
                gst::SeekType::None,
                gst::ClockTime::NONE,
            );
        }
    }

    pub fn current_uri(&self) -> &str {
        &self.uri
    }

    pub fn toggle_pause(&mut self) -> bool {
        if let Some(ref p) = self.pipeline {
            if self.playing {
                let _ = p.set_state(gst::State::Paused);
                self.playing = false;
            } else {
                let _ = p.set_state(gst::State::Playing);
                self.playing = true;
            }
        }
        self.playing
    }

    pub fn seek_seconds(&self, sec: f64) {
        if let Some(ref p) = self.pipeline {
            let target = gst::ClockTime::from_nseconds((sec.max(0.0) * 1_000_000_000.0) as u64);
            let _ = p.seek(
                self.rate,
                gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                gst::SeekType::Set,
                target,
                gst::SeekType::None,
                gst::ClockTime::NONE,
            );
        }
    }

    pub fn play_media(
        self_rc: &Rc<RefCell<Self>>,
        path: &str,
        picture: Option<gtk4::Picture>,
        audio_only: bool,
        looping: bool,
        on_progress: Option<Rc<dyn Fn(f64, f64, bool)>>,
    ) -> bool {
        if !Path::new(path).is_file() {
            return false;
        }
        let Ok(uri) = glib::filename_to_uri(path, None) else {
            return false;
        };
        let mut this = self_rc.borrow_mut();
        this.stop();
        this.audio_only = audio_only;
        this.looping = looping;
        this.picture = picture;
        this.on_progress = on_progress;
        this.uri = path.to_string();

        let pipe = gst::ElementFactory::make("playbin3")
            .build()
            .or_else(|_| gst::ElementFactory::make("playbin").build());
        let Ok(pipe) = pipe else {
            return false;
        };
        pipe.set_property("uri", uri.as_str());
        pipe.set_property("mute", this.muted);

        if audio_only {
            if let Ok(fake) = gst::ElementFactory::make("fakesink").build() {
                pipe.set_property("video-sink", &fake);
            }
        } else {
            let Ok(appsink_el) = gst::ElementFactory::make("appsink").build() else {
                return false;
            };
            let Ok(appsink) = appsink_el.clone().downcast::<gst_app::AppSink>() else {
                return false;
            };
            let caps = gst::Caps::builder("video/x-raw")
                .field("format", "RGBA")
                .build();
            appsink.set_caps(Some(&caps));
            appsink.set_max_buffers(1);
            appsink.set_drop(true);
            appsink.set_sync(true);

            let slot_cb = Arc::clone(&this.slot);
            appsink.set_callbacks(
                gst_app::AppSinkCallbacks::builder()
                    .new_sample(move |sink| {
                        let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                        let Some(caps) = sample.caps() else {
                            return Ok(gst::FlowSuccess::Ok);
                        };
                        let Ok(info) = gst_video::VideoInfo::from_caps(caps) else {
                            return Ok(gst::FlowSuccess::Ok);
                        };
                        let Some(buf) = sample.buffer() else {
                            return Ok(gst::FlowSuccess::Ok);
                        };
                        let Ok(map) = buf.map_readable() else {
                            return Ok(gst::FlowSuccess::Ok);
                        };
                        if let Ok(mut s) = slot_cb.lock() {
                            s.width = info.width() as i32;
                            s.height = info.height() as i32;
                            s.data.clear();
                            s.data.extend_from_slice(map.as_slice());
                            s.dirty = true;
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .eos(move |_| {})
                    .build(),
            );
            pipe.set_property("video-sink", &appsink_el);
        }

        let _ = pipe.set_state(gst::State::Playing);
        this.pipeline = Some(pipe);
        this.playing = true;

        let weak_self = Rc::downgrade(self_rc);
        let timer = glib::timeout_add_local(std::time::Duration::from_millis(33), move || {
            let Some(rc) = weak_self.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let (do_loop, ended, pos, dur, cb_opt, pic_opt) = {
                let mut st = rc.borrow_mut();
                let mut dl = false;
                let mut en = false;
                let (p_val, d_val);
                if let Some(ref p) = st.pipeline {
                    if let Some(bus) = p.bus() {
                        while let Some(msg) = bus.pop() {
                            match msg.view() {
                                gst::MessageView::Eos(_) => {
                                    if st.looping {
                                        dl = true;
                                    } else {
                                        en = true;
                                    }
                                }
                                gst::MessageView::Error(_) => {
                                    en = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    if dl {
                        let _ = p.seek_simple(
                            gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                            gst::ClockTime::ZERO,
                        );
                    }
                    p_val = p
                        .query_position::<gst::ClockTime>()
                        .map(|t| t.nseconds() as f64 / 1e9)
                        .unwrap_or(0.0);
                    d_val = p
                        .query_duration::<gst::ClockTime>()
                        .map(|t| t.nseconds() as f64 / 1e9)
                        .unwrap_or(0.0);
                } else {
                    return glib::ControlFlow::Break;
                }
                if en {
                    st.playing = false;
                }
                let pic = if !st.audio_only {
                    st.picture.clone()
                } else {
                    None
                };
                let cb = st.on_progress.clone();
                (dl, en, p_val, d_val, cb, pic)
            };
            let _ = do_loop;

            if let Some(pic) = pic_opt {
                let frame_opt = {
                    let st = rc.borrow();
                    if let Ok(mut s) = st.slot.lock()
                        && s.dirty
                        && s.width > 0
                        && s.height > 0
                    {
                        s.dirty = false;
                        Some((s.width, s.height, s.data.clone()))
                    } else {
                        None
                    }
                };
                if let Some((w, h, bytes)) = frame_opt {
                    let stride = (w * 4) as usize;
                    if bytes.len() >= stride * h as usize {
                        let gbytes = glib::Bytes::from(&bytes);
                        let tex = gdk::MemoryTexture::new(
                            w,
                            h,
                            gdk::MemoryFormat::R8g8b8a8,
                            &gbytes,
                            stride,
                        );
                        pic.set_paintable(Some(&tex));
                    }
                }
            }

            if let Some(cb) = cb_opt {
                cb(pos, dur, ended);
            }
            if ended {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        this.timer = Some(timer);
        true
    }
}

impl Drop for MediaPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}
