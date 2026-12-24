//! Preview playback. The audio callback never blocks, allocates or frees.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::Release, Ordering::Acquire};
use std::sync::{Arc, Mutex, OnceLock};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use needle_core::{decode, dsp::Resampler};

/// Frames per block; under a tenth of a second, so playback starts quickly.
const BLOCK: usize = 4096;
/// Seconds decoded ahead before sound starts, or resumes after the disk fell behind.
const HEAD_START: f32 = 0.3;
const MAX_SECONDS: f64 = 15.0 * 60.0;
const NO_SEEK: u64 = u64::MAX;

/// One decoded file, filled in by a decoder thread while it already plays.
struct Track {
    blocks: Vec<OnceLock<Box<[[i16; 2]]>>>,
    ready: AtomicU64,
    finished: AtomicBool,
    cancelled: AtomicBool,
}

impl Track {
    fn at(&self, i: u64) -> [f32; 2] {
        self.blocks
            .get(i as usize / BLOCK)
            .and_then(|b| b.get())
            .and_then(|b| b.get(i as usize % BLOCK))
            .map_or([0.0; 2], |s| s.map(|v| v as f32 / 32768.0))
    }
}

struct Shared {
    next: Mutex<Option<Arc<Track>>>,
    /// Finished tracks are handed back so the interface thread frees them.
    retired: Mutex<Vec<Arc<Track>>>,
    swap: AtomicBool,
    playing: AtomicBool,
    looped: AtomicBool,
    volume: AtomicU32,
    seek: AtomicU64,
    position: AtomicU64,
    level: AtomicU32,
    ended: AtomicBool,
    broken: AtomicBool,
    /// Times the decoder could not keep up.
    stalls: AtomicU32,
}

pub struct Player {
    shared: Arc<Shared>,
    stream: Option<cpal::Stream>,
    rate: u32,
    track: Option<Arc<Track>>,
    pub path: Option<PathBuf>,
    pub error: Option<String>,
}

impl Player {
    pub fn new(volume: f32) -> Self {
        Self {
            shared: Arc::new(Shared {
                next: Mutex::new(None),
                retired: Mutex::new(Vec::with_capacity(8)),
                swap: AtomicBool::new(false),
                playing: AtomicBool::new(false),
                looped: AtomicBool::new(false),
                volume: AtomicU32::new(volume.to_bits()),
                seek: AtomicU64::new(NO_SEEK),
                position: AtomicU64::new(0),
                level: AtomicU32::new(0),
                ended: AtomicBool::new(false),
                broken: AtomicBool::new(false),
                stalls: AtomicU32::new(0),
            }),
            stream: None,
            rate: 48_000,
            track: None,
            path: None,
            error: None,
        }
    }

    /// The device opens on first use, so an idle window holds no audio resources.
    fn open(&mut self) -> Result<(), String> {
        if self.shared.broken.swap(false, Relaxed) {
            self.stream = None;
        }
        if self.stream.is_some() {
            return Ok(());
        }
        let device = cpal::default_host().default_output_device().ok_or("No audio output found")?;
        let supported = device.default_output_config().map_err(|e| format!("Audio output unavailable: {e}"))?;
        self.rate = supported.sample_rate();
        let s = &self.shared;
        let (format, size) = (supported.sample_format(), buffer_size(supported.buffer_size()));
        let mut config: cpal::StreamConfig = supported.into();
        config.buffer_size = size;
        let stream = match format {
            SampleFormat::F32 => start::<f32>(&device, config, s),
            SampleFormat::I16 => start::<i16>(&device, config, s),
            SampleFormat::I32 => start::<i32>(&device, config, s),
            SampleFormat::U16 => start::<u16>(&device, config, s),
            SampleFormat::U8 => start::<u8>(&device, config, s),
            other => return Err(format!("Audio output uses an unsupported format ({other})")),
        }
        .map_err(|e| format!("Audio output unavailable: {e}"))?;
        self.stream = Some(stream);
        Ok(())
    }

    pub fn play(&mut self, path: &Path, looped: bool) {
        if let Err(e) = self.open() {
            self.error = Some(e);
            return;
        }
        self.error = None;
        if let Some(t) = self.track.take() {
            t.cancelled.store(true, Relaxed);
        }
        let blocks = (MAX_SECONDS * self.rate as f64) as usize / BLOCK + 2;
        let track = Arc::new(Track {
            blocks: (0..blocks).map(|_| OnceLock::new()).collect(),
            ready: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        });
        let (t, p, rate) = (track.clone(), path.to_path_buf(), self.rate);
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fill(&t, &p, rate)));
            t.finished.store(true, Release);
        });
        self.shared.retired.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.shared.next.lock().unwrap_or_else(|e| e.into_inner()) = Some(track.clone());
        self.shared.looped.store(looped, Relaxed);
        self.shared.position.store(0, Relaxed);
        self.shared.seek.store(NO_SEEK, Relaxed);
        self.shared.ended.store(false, Relaxed);
        self.shared.playing.store(true, Relaxed);
        self.shared.swap.store(true, Release);
        self.track = Some(track);
        self.path = Some(path.to_path_buf());
        if let Some(s) = &self.stream
            && let Err(e) = s.play()
        {
            self.error = Some(format!("Audio output unavailable: {e}"));
        }
    }

    /// Call once per frame; puts the device to sleep after the sound ends.
    pub fn tick(&mut self) {
        if self.shared.ended.swap(false, Relaxed) {
            self.shared.playing.store(false, Relaxed);
            self.shared.position.store(0, Relaxed);
            self.shared.seek.store(0, Relaxed);
        }
        if self.shared.broken.load(Relaxed) && self.playing() {
            self.shared.playing.store(false, Relaxed);
            self.error = Some("The audio output went away. Press play to reconnect.".into());
        }
    }

    pub fn toggle(&mut self) {
        let on = !self.playing();
        if on && let Err(e) = self.open() {
            self.error = Some(e);
            return;
        }
        self.shared.playing.store(on, Relaxed);
        if on && let Some(s) = &self.stream {
            let _ = s.play();
        }
    }

    #[allow(dead_code)]
    pub fn stalls(&self) -> u32 {
        self.shared.stalls.load(Relaxed)
    }

    /// Still reading the current file from disk.
    pub fn loading(&self) -> bool {
        self.playing() && self.track.as_ref().is_some_and(|t| !t.finished.load(Relaxed))
    }

    pub fn stop(&mut self) {
        self.shared.playing.store(false, Relaxed);
    }

    /// Let the hardware sleep once the fade-out is over.
    pub fn sleep(&self) {
        if let Some(s) = &self.stream {
            let _ = s.pause();
        }
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Relaxed)
    }

    pub fn set_looped(&self, on: bool) {
        self.shared.looped.store(on, Relaxed);
    }

    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.to_bits(), Relaxed);
    }

    pub fn seconds(&self) -> f32 {
        self.shared.position.load(Relaxed) as f32 / self.rate as f32
    }

    pub fn seek(&self, seconds: f32) {
        let f = (seconds.max(0.0) * self.rate as f32) as u64;
        self.shared.seek.store(f, Relaxed);
        self.shared.position.store(f, Relaxed);
    }

    /// RMS of the last block, dBFS.
    pub fn level_db(&self) -> f32 {
        if !self.playing() {
            return -90.0;
        }
        20.0 * f32::from_bits(self.shared.level.load(Relaxed)).max(1e-5).log10()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(t) = &self.track {
            t.cancelled.store(true, Relaxed);
        }
    }
}

/// Linux sound servers run every program at the smallest buffer any of them asks
/// for, and the ALSA default is tiny. Asking for a relaxed one keeps the whole
/// system from crackling; other platforms choose well by themselves.
fn buffer_size(range: &cpal::SupportedBufferSize) -> cpal::BufferSize {
    const FRAMES: u32 = 2048;
    match range {
        _ if !cfg!(target_os = "linux") => cpal::BufferSize::Default,
        cpal::SupportedBufferSize::Range { min, max } => cpal::BufferSize::Fixed(FRAMES.clamp(*min, (*max).max(*min))),
        cpal::SupportedBufferSize::Unknown => cpal::BufferSize::Fixed(FRAMES),
    }
}

/// Ask for real-time scheduling, as audio threads should have. Refusal is fine.
fn hurry() {
    #[cfg(target_os = "linux")]
    // SAFETY: plain system calls on the calling thread with a valid parameter block.
    unsafe {
        let param = libc::sched_param { sched_priority: 10 };
        if libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &param) != 0 {
            libc::setpriority(libc::PRIO_PROCESS, 0, -11);
        }
    }
}

fn fill(track: &Track, path: &Path, rate: u32) {
    let mut lanes: Option<[Resampler; 2]> = None;
    let mut split = [Vec::new(), Vec::new()];
    let mut out = [Vec::new(), Vec::new()];
    let mut index = 0;
    let mut emit = |out: &mut [Vec<f32>; 2], last: bool, limit: u64| {
        while out[0].len() >= BLOCK || (last && !out[0].is_empty()) {
            let n = out[0].len().min(BLOCK);
            let block: Box<[[i16; 2]]> =
                (0..n).map(|i| [out[0][i], out[1][i]].map(|v| (v * 32767.0).clamp(-32768.0, 32767.0) as i16)).collect();
            out.iter_mut().for_each(|o| drop(o.drain(..n)));
            let Some(slot) = track.blocks.get(index) else { return false };
            let _ = slot.set(block);
            index += 1;
            let end = ((index - 1) * BLOCK + n) as u64;
            track.ready.store(end.min(limit), Release);
        }
        true
    };
    let result = decode::decode(path, MAX_SECONDS, |x, channels, from| {
        let lanes = lanes.get_or_insert_with(|| [Resampler::new(from, rate), Resampler::new(from, rate)]);
        for (c, s) in split.iter_mut().enumerate() {
            s.clear();
            s.extend(x.iter().skip(c.min(channels - 1)).step_by(channels).map(|v| if v.is_finite() { *v } else { 0.0 }));
        }
        for c in 0..2 {
            lanes[c].push(&split[c], &mut out[c]);
        }
        emit(&mut out, false, u64::MAX) && !track.cancelled.load(Relaxed)
    });
    if let (Ok(info), Some(mut lanes)) = (result, lanes) {
        for c in 0..2 {
            lanes[c].finish(&mut out[c]);
        }
        // Exact length, so loops come round on the beat.
        let exact = (info.frames as f64 * rate as f64 / info.sample_rate as f64).round() as u64;
        emit(&mut out, true, exact);
        let have = track.ready.load(Relaxed);
        track.ready.store(have.min(exact), Release);
    }
}

fn start<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: cpal::StreamConfig, shared: &Arc<Shared>) -> Result<cpal::Stream, cpal::Error> {
    let s = shared.clone();
    let on_error = shared.clone();
    let channels = config.channels.max(1) as usize;
    let fade = (config.sample_rate as f32 * 0.004) as u64;
    let ramp = 1.0 / fade as f32;
    let head_start = (config.sample_rate as f32 * HEAD_START) as u64;
    let mut waiting = true;
    let mut hurried = false;
    let mut track: Option<Arc<Track>> = None;
    let mut pos = 0u64;
    let mut gain = 0.0f32;
    let mut smooth = 0.0f32;
    device.build_output_stream::<T, _, _>(
        config,
        move |data, _| {
            if !std::mem::replace(&mut hurried, true) {
                hurry();
            }
            let volume = f32::from_bits(s.volume.load(Relaxed));
            let looped = s.looped.load(Relaxed);
            let (mut sum, mut n) = (0.0f32, 0u32);
            for frame in data.chunks_mut(channels) {
                let swapping = s.swap.load(Acquire);
                let seeking = s.seek.load(Relaxed) != NO_SEEK;
                if let Some(t) = &track {
                    // Fade out before running dry, and wait for a head start before going on.
                    let finished = t.finished.load(Acquire);
                    let ahead = t.ready.load(Acquire).saturating_sub(pos);
                    if finished || ahead >= head_start {
                        waiting = false;
                    } else if ahead <= fade && !waiting {
                        waiting = true;
                        s.stalls.fetch_add(1, Relaxed);
                    }
                }
                let want = if s.playing.load(Relaxed) && !swapping && !seeking && !waiting { 1.0 } else { 0.0 };
                gain += (want - gain).clamp(-ramp, ramp);
                if gain <= 0.0 {
                    // Silent: the only moment it is safe to change anything.
                    if swapping && let Ok(mut next) = s.next.try_lock() {
                        let old = std::mem::replace(&mut track, next.take());
                        pos = 0;
                        waiting = true;
                        s.swap.store(false, Release);
                        drop(next);
                        if let Some(old) = old
                            && let Ok(mut r) = s.retired.try_lock()
                            && r.len() < r.capacity()
                        {
                            r.push(old);
                        }
                    } else if seeking && !swapping {
                        pos = s.seek.swap(NO_SEEK, Relaxed);
                        waiting = true;
                    }
                }
                let mut v = [0.0; 2];
                if gain > 0.0
                    && let Some(t) = &track
                {
                    let ready = t.ready.load(Acquire);
                    if pos >= ready && t.finished.load(Acquire) {
                        if looped && ready > 0 {
                            pos = 0;
                        } else {
                            s.ended.store(true, Relaxed);
                        }
                    }
                    if pos < ready {
                        v = t.at(pos);
                        pos += 1;
                    }
                }
                smooth += (volume - smooth) * 0.002;
                sum += v[0] * v[0] + v[1] * v[1];
                n += 2;
                let g = gain * smooth * smooth;
                for (c, out) in frame.iter_mut().enumerate() {
                    let x = if channels == 1 { (v[0] + v[1]) * 0.5 } else if c < 2 { v[c] } else { 0.0 };
                    *out = T::from_sample(x * g);
                }
            }
            if !s.swap.load(Relaxed) && s.seek.load(Relaxed) == NO_SEEK {
                s.position.store(pos, Relaxed);
            }
            s.level.store((sum / n.max(1) as f32).sqrt().to_bits(), Relaxed);
        },
        move |e| {
            if !matches!(e.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::DeviceChanged) {
                on_error.broken.store(true, Relaxed);
            }
        },
        None,
    )
}
