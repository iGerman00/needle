//! Onset strength and tempo hypotheses. The model in `verdict` picks between them.

use realfft::RealFftPlanner;

use crate::dsp::{Stft, autocorrelation, sample_at};

pub const RATE: f32 = 22050.0;
pub const HOP: usize = 220;
pub const FPS: f32 = RATE / HOP as f32;
pub const FFT: usize = 1024;
pub const MELS: usize = 40;

/// Features per tempo hypothesis.
pub const FEATURES: usize = 36;

const MIN_BPM: f32 = 58.0;
const MAX_BPM: f32 = 205.0;

#[derive(Debug, Clone)]
pub struct Candidate {
    pub bpm: f32,
    pub features: [f32; FEATURES],
}

#[derive(Debug, Clone, Default)]
pub struct Rhythm {
    pub candidates: Vec<Candidate>,
    pub onsets: Vec<f32>,
    /// Strength of the best periodicity, 0..1.
    pub pulse: f32,
}

/// Log-mel frames shared by the rhythm and timbre stages.
pub struct MelFrames {
    pub frames: Vec<[f32; MELS]>,
    pub energy: Vec<f32>,
    /// Spectral centroid, Hz.
    pub centroid: Vec<f32>,
    pub flatness: Vec<f32>,
}

pub struct MelAnalyzer {
    stft: Stft,
    /// For each FFT bin: left mel band and the share it takes.
    map: Vec<(usize, f32)>,
}

fn hz_to_mel(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

impl MelAnalyzer {
    pub fn new(planner: &mut RealFftPlanner<f32>) -> Self {
        let (lo, hi) = (hz_to_mel(20.0), hz_to_mel(RATE / 2.0));
        let map = (0..=FFT / 2)
            .map(|i| {
                let m = (hz_to_mel(i as f32 * RATE / FFT as f32) - lo) / (hi - lo) * (MELS - 1) as f32;
                let m = m.clamp(0.0, (MELS - 1) as f32 - 1e-3);
                (m as usize, 1.0 - m.fract())
            })
            .collect();
        Self { stft: Stft::new(planner, FFT), map }
    }

    pub fn run(&mut self, x: &[f32]) -> MelFrames {
        let n = x.len() / HOP + 1;
        let mut out = MelFrames {
            frames: Vec::with_capacity(n),
            energy: Vec::with_capacity(n),
            centroid: Vec::with_capacity(n),
            flatness: Vec::with_capacity(n),
        };
        for f in 0..n {
            let mag = self.stft.frame(x, (f * HOP) as isize - (FFT / 2) as isize);
            let mut mel = [0.0f32; MELS];
            let (mut e, mut c, mut logs) = (0.0f32, 0.0f32, 0.0f32);
            for (i, &m) in mag.iter().enumerate() {
                let p = m * m;
                let (b, w) = self.map[i];
                mel[b] += p * w;
                mel[b + 1] += p * (1.0 - w);
                e += p;
                c += p * i as f32;
            }
            for m in mel {
                logs += (m + 1e-9).ln();
            }
            out.frames.push(mel);
            out.energy.push(e);
            out.centroid.push(if e > 1e-9 { c / e * RATE / FFT as f32 } else { 0.0 });
            let arith = mel.iter().sum::<f32>() / MELS as f32 + 1e-9;
            out.flatness.push((logs / MELS as f32).exp() / arith);
        }
        out
    }
}

struct Envelopes {
    all: Vec<f32>,
    low: Vec<f32>,
    high: Vec<f32>,
}

fn envelopes(m: &MelFrames) -> Envelopes {
    let n = m.frames.len();
    let top = m.frames.iter().flatten().copied().fold(0.0f32, f32::max).max(1e-9);
    let gain = 3000.0 / top;
    let logs: Vec<[f32; MELS]> = m.frames.iter().map(|f| f.map(|v| (1.0 + gain * v).ln())).collect();
    let mut env = [vec![0.0f32; n], vec![0.0; n], vec![0.0; n]];
    let quiet = [0.0f32; MELS];
    for i in 0..n {
        let prev = if i >= 2 { &logs[i - 2] } else { &quiet };
        for b in 0..MELS {
            let d = (logs[i][b] - prev[b]).max(0.0);
            env[0][i] += d;
            if b < 6 {
                env[1][i] += d;
            } else if b >= 24 {
                env[2][i] += d;
            }
        }
    }
    let [all, low, high] = env.map(|e| tidy(&e));
    Envelopes { all, low, high }
}

/// Remove the local average and smooth over a frame, leaving only events.
fn tidy(e: &[f32]) -> Vec<f32> {
    let n = e.len();
    let half = (FPS * 0.4) as usize;
    let mut cum = vec![0.0f64; n + 1];
    for i in 0..n {
        cum[i + 1] = cum[i] + e[i] as f64;
    }
    let raw: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
            (e[i] - ((cum[b] - cum[a]) / (b - a) as f64) as f32).max(0.0)
        })
        .collect();
    (0..n)
        .map(|i| {
            let g = |j: isize| raw.get((i as isize + j) as usize).copied().unwrap_or(0.0);
            0.4 * raw[i] + 0.24 * (g(-1) + g(1)) + 0.06 * (g(-2) + g(2))
        })
        .collect()
}

fn pick_onsets(env: &[f32]) -> Vec<f32> {
    let top = env.iter().copied().fold(0.0f32, f32::max);
    if top < 1.0 {
        return Vec::new();
    }
    let mut out: Vec<f32> = Vec::new();
    for i in 0..env.len() {
        let v = env[i];
        let left = i == 0 || env[i - 1] < v;
        let right = i + 1 == env.len() || env[i + 1] <= v;
        if v > top * 0.18 && left && right {
            let t = i as f32 / FPS;
            if out.last().is_none_or(|l| t - l > 0.045) {
                out.push(t);
            }
        }
    }
    out
}

fn tent(x: f32, width: f32) -> f32 {
    (-(x * x) / (2.0 * width * width)).exp()
}

/// Strongest value within a frame of `pos`, so slightly off lags still count.
fn near(acf: &[f32], pos: f32) -> f32 {
    sample_at(acf, pos).max(sample_at(acf, pos - 1.0)).max(sample_at(acf, pos + 1.0)).max(-0.5)
}

/// Follow a period out to long lags, where its error shrinks.
fn refine(acf: &[f32], mut period: f32) -> f32 {
    let mut k = 1.0;
    while k * period + 4.0 < acf.len() as f32 && k <= 64.0 {
        let c = (k * period).round() as usize;
        let r = 2usize;
        if c <= r {
            break;
        }
        let best = (c - r..=c + r).max_by(|a, b| acf[*a].total_cmp(&acf[*b])).unwrap_or(c);
        if best > c - r && best < c + r && acf[best] > 0.08 {
            let (a, b, d) = (acf[best - 1], acf[best], acf[best + 1]);
            let den = a - 2.0 * b + d;
            let off = if den < -1e-9 { (0.5 * (a - d) / den).clamp(-0.5, 0.5) } else { 0.0 };
            period = (best as f32 + off) / k;
        }
        k *= 2.0;
    }
    period
}

pub fn analyze(planner: &mut RealFftPlanner<f32>, mel: &MelFrames, seconds: f32) -> Rhythm {
    let env = envelopes(mel);
    let onsets = pick_onsets(&env.all);
    let mut out = Rhythm { onsets, ..Default::default() };
    let n = env.all.len();
    if seconds < 0.8 || n < 60 {
        return out;
    }
    let max_lag = n.min((FPS * 40.0) as usize);
    let center = |e: &[f32]| {
        let m = e.iter().sum::<f32>() / e.len() as f32;
        e.iter().map(|v| v - m).collect::<Vec<_>>()
    };
    let all = autocorrelation(planner, &center(&env.all), max_lag);
    let low = autocorrelation(planner, &center(&env.low), max_lag);
    let high = autocorrelation(planner, &center(&env.high), max_lag);

    // Comb score over a log-spaced tempo grid.
    let steps = 360;
    let grid: Vec<f32> = (0..steps).map(|i| MIN_BPM * (MAX_BPM / MIN_BPM).powf(i as f32 / (steps - 1) as f32)).collect();
    let comb: Vec<f32> = grid
        .iter()
        .map(|bpm| {
            let p = 60.0 * FPS / bpm;
            let (mut s, mut w) = (0.0, 0.0);
            for (k, g) in [(0.5, 0.5), (1.0, 1.0), (2.0, 1.0), (4.0, 0.9), (8.0, 0.6)] {
                if k * p < max_lag as f32 - 2.0 {
                    s += g * near(&all, k * p);
                    w += g;
                }
            }
            if w > 0.0 { s / w } else { 0.0 }
        })
        .collect();
    let mut peaks: Vec<usize> = (1..steps - 1).filter(|&i| comb[i] > comb[i - 1] && comb[i] >= comb[i + 1]).collect();
    peaks.sort_by(|a, b| comb[*b].total_cmp(&comb[*a]));
    peaks.truncate(7);
    out.pulse = peaks.first().map_or(0.0, |&i| comb[i].clamp(0.0, 1.0));

    let mut bpms: Vec<(f32, bool)> = Vec::new();
    // Loops are cut to whole beats, so their length names the tempo exactly.
    if seconds < 70.0 {
        for beats in [2, 3, 4, 6, 8, 12, 16, 20, 24, 28, 32, 40, 48, 56, 64, 80, 96, 112, 128] {
            let b = 60.0 * beats as f32 / seconds;
            if (MIN_BPM..=MAX_BPM).contains(&b) {
                bpms.push((b, true));
            }
        }
    }
    for i in peaks {
        let p = refine(&all, 60.0 * FPS / grid[i]);
        for ratio in [1.0, 2.0, 0.5, 1.5, 2.0 / 3.0, 0.75, 4.0 / 3.0] {
            let b = 60.0 * FPS / p * ratio;
            if (MIN_BPM..=MAX_BPM).contains(&b) {
                bpms.push((b, false));
            }
        }
    }
    let mut kept: Vec<f32> = Vec::new();
    for (b, from_length) in bpms {
        // Lengths carry millisecond padding; pull those onto the round tempo.
        let b = if from_length && (b - b.round()).abs() < b * 0.0025 { b.round() } else { b };
        if kept.iter().all(|k| (k / b - 1.0).abs() > 0.004) {
            kept.push(b);
        }
    }

    let stats = Context {
        log_len: seconds.ln(),
        onset_rate: out.onsets.len() as f32 / seconds,
        best: out.pulse.max(1e-3),
        seconds,
    };
    out.candidates = kept
        .into_iter()
        .map(|bpm| Candidate { bpm, features: describe(bpm, &all, &low, &high, &env, &stats) })
        .collect();
    out
}

struct Context {
    log_len: f32,
    onset_rate: f32,
    best: f32,
    seconds: f32,
}

fn describe(bpm: f32, all: &[f32], low: &[f32], high: &[f32], env: &Envelopes, c: &Context) -> [f32; FEATURES] {
    let p = 60.0 * FPS / bpm;
    let beats = c.seconds * bpm / 60.0;
    let whole = |unit: f32| tent((beats / unit - (beats / unit).round().max(1.0)) * unit, 0.03 + beats * 0.0006);
    let octave = beats.max(0.1).log2();
    let (on, off) = fold(&env.all, p);
    let (low_on, low_off) = fold(&env.low, p);
    let (bar_on, bar_off) = fold(&env.low, p * 4.0);
    let short = if c.seconds < 70.0 { 1.0 } else { 0.0 };
    let l = (bpm / 120.0).log2();
    [
        near(all, p / 4.0), near(all, p / 2.0), near(all, p), near(all, 2.0 * p), near(all, 4.0 * p),
        near(all, 8.0 * p), near(all, 16.0 * p), near(all, p / 3.0), near(all, 2.0 * p / 3.0), near(all, 1.5 * p),
        near(all, 3.0 * p), near(all, 0.75 * p), near(low, p / 2.0), near(low, p), near(low, 2.0 * p),
        near(low, 4.0 * p), near(low, 1.5 * p), near(high, p / 4.0), near(high, p / 2.0), near(high, p),
        near(high, 2.0 * p), on, off, low_on, low_off, bar_on, bar_off,
        short * tent((octave - octave.round()) * 2f32.powf(octave.round()), 0.03 + beats * 0.0006),
        short * whole(4.0),
        short * whole(1.0),
        tent(bpm - bpm.round(), 0.06),
        l,
        l * l,
        c.log_len / 5.0,
        (c.onset_rate * 60.0 / bpm).min(8.0) / 4.0,
        near(all, p) / c.best,
    ]
}

/// Fold the envelope over one period: share of energy on the best phase, and
/// share exactly opposite it.
fn fold(env: &[f32], period: f32) -> (f32, f32) {
    const BINS: usize = 24;
    let mut h = [0.0f32; BINS];
    let mut total = 0.0;
    for (i, v) in env.iter().enumerate() {
        let ph = (i as f32 / period).fract();
        h[((ph * BINS as f32) as usize).min(BINS - 1)] += v;
        total += v;
    }
    if total <= 0.0 {
        return (0.0, 0.0);
    }
    let at = |i: usize| h[i % BINS] + 0.5 * (h[(i + 1) % BINS] + h[(i + BINS - 1) % BINS]);
    let best = (0..BINS).max_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap_or(0);
    (at(best) / total, at(best + BINS / 2) / total)
}
