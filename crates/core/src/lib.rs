//! Needle's analysis engine.
//!
//! ```no_run
//! let mut engine = needle_core::Engine::new();
//! let a = engine.analyze(std::path::Path::new("loop.wav"))?;
//! println!("{:?} {:?}", a.bpm(true), a.key(true));
//! # Ok::<(), needle_core::Error>(())
//! ```
//!
//! Files are opened read-only. Nothing here writes to disk or the network.

pub mod decode;
pub mod dsp;
pub mod key;
pub mod meter;
pub mod model;
pub mod names;
pub mod rhythm;
pub mod tags;
pub mod timbre;
pub mod tonal;
mod verdict;

use std::path::Path;

use realfft::RealFftPlanner;

pub use key::{Key, Mode, Notation};
pub use meter::Levels;
pub use names::NameHint;
pub use timbre::Character;
pub use tags::Tags;
pub use verdict::{Analysis, Detected, Fix, Form, Guess, Kind, PRINT, Source, THUMB};

/// Longest stretch of one file that is analysed.
pub const MAX_SECONDS: f64 = 15.0 * 60.0;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Decode(String),
    Empty,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "could not read the file: {e}"),
            Self::Decode(e) => write!(f, "could not decode the audio: {e}"),
            Self::Empty => f.write_str("the file contains no audio"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Raw measurements, before any decision is made from them.
pub struct Evidence {
    pub stream: decode::StreamInfo,
    pub seconds: f32,
    pub levels: Levels,
    pub tonal: tonal::Tonal,
    pub rhythm: rhythm::Rhythm,
    pub timbre: Vec<f32>,
    pub mel: rhythm::MelFrames,
    pub thumb: [u8; THUMB],
}

/// Reusable analyser. Holds FFT plans and scratch space; keep one per thread.
pub struct Engine {
    planner: RealFftPlanner<f32>,
    mel: rhythm::MelAnalyzer,
    tonal: tonal::TonalAnalyzer,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::new();
        Self {
            mel: rhythm::MelAnalyzer::new(&mut planner),
            tonal: tonal::TonalAnalyzer::new(&mut planner),
            planner,
        }
    }

    pub fn analyze(&mut self, path: &Path) -> Result<Analysis, Error> {
        let evidence = self.measure(path)?;
        Ok(verdict::decide(&evidence, NameHint::from_path(path)))
    }

    /// Everything short of the final decisions. Training uses this directly.
    pub fn measure(&mut self, path: &Path) -> Result<Evidence, Error> {
        self.hear(std::fs::File::open(path)?, path, || tags::read(path))
    }

    /// Analyse a file held in memory, where there is no disk to read from. `name` counts
    /// as it does for a file: people write the key and tempo there.
    pub fn analyze_bytes(&mut self, name: &str, bytes: Vec<u8>) -> Result<Analysis, Error> {
        let path = Path::new(name);
        let tags = tags::read_from(&bytes);
        let evidence = self.hear(std::io::Cursor::new(bytes), path, || tags)?;
        Ok(verdict::decide(&evidence, NameHint::from_path(path)))
    }

    fn hear<R>(&mut self, file: R, path: &Path, tags: impl FnOnce() -> Tags) -> Result<Evidence, Error>
    where
        R: std::io::Read + std::io::Seek + Send + Sync + 'static,
    {
        let mut meter: Option<meter::Meter> = None;
        let mut resampler: Option<dsp::Resampler> = None;
        let mut mono = Vec::new();
        let mut half = Vec::new();
        let mut stream = decode::decode_from(file, path, MAX_SECONDS, |x, channels, rate| {
            mono.clear();
            meter.get_or_insert_with(|| meter::Meter::new(rate, channels)).push(x, channels, &mut mono);
            resampler
                .get_or_insert_with(|| dsp::Resampler::new(rate, rhythm::RATE as u32))
                .push(&mono, &mut half);
            true
        })?;
        let mut tags = tags();
        tags.fill(std::mem::take(&mut stream.tags));
        stream.tags = tags;
        if let Some(r) = resampler.as_mut() {
            r.finish(&mut half);
        }
        let levels = meter.map(meter::Meter::finish).unwrap_or_default();
        let mut quarter = Vec::with_capacity(half.len() / 2 + 1);
        let mut r = dsp::Resampler::new(rhythm::RATE as u32, tonal::RATE as u32);
        r.push(&half, &mut quarter);
        r.finish(&mut quarter);
        Ok(self.describe(stream, levels, &half, &quarter))
    }

    fn describe(&mut self, stream: decode::StreamInfo, levels: Levels, half: &[f32], quarter: &[f32]) -> Evidence {
        let seconds = stream.frames as f32 / stream.sample_rate.max(1) as f32;
        let mel = self.mel.run(half);
        let tonal = self.tonal.run(quarter);
        let rhythm = rhythm::analyze(&mut self.planner, &mel, seconds);
        let timbre = timbre::describe(&mel, &tonal, &rhythm, &levels, seconds);
        Evidence { seconds, levels, tonal, rhythm, timbre, mel, thumb: verdict::thumbnail(half), stream }
    }
}
