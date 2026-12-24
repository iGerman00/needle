//! Pitch content: tuning, layered chroma and fundamental tracking.

use realfft::RealFftPlanner;

use crate::dsp::{Stft, median};

pub const RATE: f32 = 11025.0;
const SIZE: usize = 8192;
const HOP: usize = 2048;

/// Chroma layers handed to the key model, each 12 bins.
pub const LAYERS: usize = 7;
pub type Chroma = [[f32; 12]; LAYERS];

#[derive(Debug, Clone, Default)]
pub struct Tonal {
    /// Bass, mid, high, start, end, peak-hold, fundamental.
    pub chroma: Chroma,
    /// Offset from A440 in cents.
    pub tuning: f32,
    /// Share of spectral energy that sits in stable peaks, 0..1.
    pub tonalness: f32,
    /// Median fundamental in Hz, zero if none was found.
    pub f0: f32,
    /// Share of frames with a clear fundamental.
    pub voiced: f32,
    /// Fundamental movement from start to end, octaves.
    pub glide: f32,
}

pub struct TonalAnalyzer {
    stft: Stft,
    yin: Yin,
}

impl TonalAnalyzer {
    pub fn new(planner: &mut RealFftPlanner<f32>) -> Self {
        Self { stft: Stft::new(planner, SIZE), yin: Yin::new() }
    }

    /// `x` is mono at [`RATE`].
    pub fn run(&mut self, x: &[f32]) -> Tonal {
        let mut out = Tonal::default();
        if x.len() < 256 {
            return out;
        }
        let bin_hz = RATE / SIZE as f32;
        let (lo, hi) = ((38.0 / bin_hz) as usize, (3200.0 / bin_hz) as usize);

        // Frames as (pitch in semitones, weight) peaks.
        let mut frames: Vec<Vec<(f32, f32)>> = Vec::new();
        let (mut peak_energy, mut total_energy) = (0.0f64, 0.0f64);
        let mut handle = |mag: &[f32]| {
            let mut peaks = Vec::new();
            // Peaks have to clear their own neighbourhood, so broadband drums drop out.
            let w = 24;
            let mut run: f32 = mag[lo - w..lo + w].iter().sum();
            for i in lo..hi {
                total_energy += (mag[i] * mag[i]) as f64;
                let floor = run / (2 * w) as f32;
                run += mag[i + w] - mag[i - w];
                let (a, b, c) = (mag[i - 1], mag[i], mag[i + 1]);
                if b > a && b >= c && b > floor * 2.2 {
                    let (la, lb, lc) = (a.max(1e-9).ln(), b.max(1e-9).ln(), c.max(1e-9).ln());
                    let d = 0.5 * (la - lc) / (la - 2.0 * lb + lc).min(-1e-6);
                    let hz = (i as f32 + d.clamp(-0.5, 0.5)) * bin_hz;
                    peak_energy += (a * a + b * b + c * c) as f64;
                    peaks.push((69.0 + 12.0 * (hz / 440.0).log2(), b));
                }
            }
            frames.push(peaks);
        };
        if x.len() <= SIZE {
            handle(self.stft.short(x));
        } else {
            let mut s = 0;
            while s + SIZE <= x.len() {
                handle(self.stft.frame(x, s as isize));
                s += HOP;
            }
        }
        out.tonalness = if total_energy > 0.0 { (peak_energy / total_energy).min(1.0) as f32 } else { 0.0 };

        // Tuning: circular mean of how far peaks sit from the tempered grid.
        let loudest = frames.iter().flatten().map(|p| p.1).fold(0.0f32, f32::max);
        if loudest <= 0.0 {
            return out;
        }
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for &(p, m) in frames.iter().flatten().filter(|p| p.0 > 45.0) {
            let a = std::f32::consts::TAU * p;
            let w = (m / loudest).sqrt();
            re += w * a.cos();
            im += w * a.sin();
        }
        let tuning = im.atan2(re) / std::f32::consts::TAU;
        out.tuning = tuning * 100.0;

        let n = frames.len();
        let edge = (n / 8).max(1);
        for (f, peaks) in frames.iter().enumerate() {
            let mut c = [[0.0f32; 12]; 3];
            let top = peaks.iter().map(|p| p.1).fold(0.0f32, f32::max);
            if top < loudest * 0.003 {
                continue;
            }
            for &(p, m) in peaks {
                let p = p - tuning;
                let near = p.round();
                let off = p - near;
                let w = (-off * off / (2.0 * 0.18 * 0.18)).exp();
                // Compress so one loud partial does not hide the harmony.
                let v = (m / top).sqrt() * w * (top / loudest).sqrt();
                let layer = if p < 52.0 { 0 } else if p < 76.0 { 1 } else { 2 };
                c[layer][(near as i32).rem_euclid(12) as usize] += v;
            }
            for (layer, row) in c.iter().enumerate() {
                for (k, v) in row.iter().enumerate() {
                    out.chroma[layer][k] += v;
                    if f < edge {
                        out.chroma[3][k] += v;
                    }
                    if f + edge >= n {
                        out.chroma[4][k] += v;
                    }
                }
            }
            for k in 0..12 {
                let s = c[0][k] + c[1][k] + c[2][k];
                out.chroma[5][k] = out.chroma[5][k].max(s);
            }
        }

        // Fundamentals only matter for one-shots and mono lines; cap the work.
        let track = &x[..x.len().min((RATE * 16.0) as usize)];
        let f0 = self.yin.track(track);
        let voiced: Vec<(f32, f32)> = f0.iter().copied().filter(|f| f.0 > 0.0).collect();
        if !f0.is_empty() {
            out.voiced = voiced.len() as f32 / f0.len() as f32;
        }
        if !voiced.is_empty() {
            let pitches: Vec<f32> = voiced.iter().map(|f| f.0).collect();
            out.f0 = median(&mut pitches.clone());
            let q = (pitches.len() / 5).max(1);
            let start = median(&mut pitches[..q].to_vec());
            let end = median(&mut pitches[pitches.len() - q..].to_vec());
            out.glide = (end / start).log2().clamp(-4.0, 4.0);
            for (hz, w) in voiced {
                let p = 69.0 + 12.0 * (hz / 440.0).log2() - tuning;
                out.chroma[6][(p.round() as i32).rem_euclid(12) as usize] += w;
            }
        }
        for row in &mut out.chroma {
            let sum: f32 = row.iter().sum();
            if sum > 0.0 {
                row.iter_mut().for_each(|v| *v /= sum);
            }
        }
        out
    }
}

/// YIN on short frames. Returns (Hz, weight) per frame, zero Hz when unvoiced.
struct Yin {
    diff: Vec<f32>,
}

const YIN_WIN: usize = 512;
const YIN_LAG: usize = 420;

impl Yin {
    fn new() -> Self {
        Self { diff: vec![0.0; YIN_LAG] }
    }

    fn track(&mut self, x: &[f32]) -> Vec<(f32, f32)> {
        let need = YIN_WIN + YIN_LAG;
        let mut padded;
        let x = if x.len() < need {
            padded = x.to_vec();
            padded.resize(need, 0.0);
            &padded[..]
        } else {
            x
        };
        let spots = (x.len() - need) / 512 + 1;
        // At most ~120 frames spread over the sound.
        let stride = 512 * spots.div_ceil(120);
        let level = |s: usize| x[s..s + YIN_WIN].iter().map(|v| v * v).sum::<f32>();
        let starts: Vec<usize> = (0..=x.len() - need).step_by(stride).collect();
        let loud = starts.iter().map(|&s| level(s)).fold(0.0f32, f32::max);
        if loud <= 1e-9 {
            return Vec::new();
        }
        starts
            .into_iter()
            .filter_map(|s| {
                let e = level(s);
                if e < loud * 1e-4 {
                    return None;
                }
                let hz = self.pitch(&x[s..s + need]);
                Some((hz, (e / loud).sqrt()))
            })
            .collect()
    }

    fn pitch(&mut self, x: &[f32]) -> f32 {
        let a = &x[..YIN_WIN];
        let mut sum = 0.0;
        self.diff[0] = 1.0;
        for lag in 1..YIN_LAG {
            let b = &x[lag..lag + YIN_WIN];
            let mut acc = [0.0f32; 8];
            for (p, q) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
                for i in 0..8 {
                    let d = p[i] - q[i];
                    acc[i] += d * d;
                }
            }
            let d: f32 = acc.iter().sum();
            sum += d;
            self.diff[lag] = if sum > 0.0 { d * lag as f32 / sum } else { 1.0 };
        }
        let d = &self.diff;
        let mut lag = 8;
        while lag + 1 < YIN_LAG {
            if d[lag] < 0.15 {
                while lag + 1 < YIN_LAG && d[lag + 1] < d[lag] {
                    lag += 1;
                }
                if lag + 1 >= YIN_LAG {
                    return 0.0;
                }
                let (p, q, r) = (d[lag - 1], d[lag], d[lag + 1]);
                let den = p - 2.0 * q + r;
                let off = if den.abs() > 1e-9 { 0.5 * (p - r) / den } else { 0.0 };
                return RATE / (lag as f32 + off.clamp(-0.5, 0.5));
            }
            lag += 1;
        }
        0.0
    }
}
