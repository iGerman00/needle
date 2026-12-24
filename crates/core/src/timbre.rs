//! Fixed-length description of how a sound is shaped, for the type classifier,
//! similarity search and the character dials.

use crate::dsp::{mean, median, std_dev};
use crate::meter::Levels;
use crate::rhythm::{FPS, MELS, MelFrames, Rhythm};
use crate::tonal::Tonal;

pub const FEATURES: usize = 24 + 32 * 2 + 16 * 3;

pub fn describe(mel: &MelFrames, tonal: &Tonal, rhythm: &Rhythm, levels: &Levels, seconds: f32) -> Vec<f32> {
    let e = &mel.energy;
    let n = e.len();
    let top = e.iter().copied().fold(0.0f32, f32::max).max(1e-12);
    let live: Vec<usize> = (0..n).filter(|&i| e[i] > top * 1e-4).collect();
    let (first, last) = (live.first().copied().unwrap_or(0), live.last().copied().unwrap_or(0));
    let peak = (0..n).find(|&i| e[i] >= top * 0.5).unwrap_or(0);
    let decay = |db: f32| {
        let t = top * 10f32.powf(-db / 10.0);
        (peak..n).rev().find(|&i| e[i] > t).unwrap_or(peak) - peak
    };
    let sum: f32 = e.iter().sum::<f32>().max(1e-12);
    let body = (last - first).max(1) as f32;
    let when = e.iter().enumerate().map(|(i, v)| (i.saturating_sub(first)) as f32 * v).sum::<f32>() / sum / body;
    let cent: Vec<f32> = live.iter().map(|&i| (mel.centroid[i].max(30.0) / 1000.0).log2()).collect();
    let flat: Vec<f32> = live.iter().map(|&i| mel.flatness[i]).collect();
    let loud: Vec<f32> = live.iter().map(|&i| 10.0 * (e[i] / top).log10()).collect();
    let third = (cent.len() / 3).max(1).min(cent.len());
    let drift = |v: &[f32]| if v.is_empty() { 0.0 } else { mean(&v[v.len() - third..]) - mean(&v[..third]) };
    let lt = |frames: usize| (1.0 + frames as f32).ln() / 5.0;
    let chroma_top = tonal.chroma[5].iter().copied().fold(0.0f32, f32::max);

    let mut f = Vec::with_capacity(FEATURES);
    f.extend([
        seconds.max(0.01).ln(),
        (body / FPS).max(0.01).ln(),
        lt(peak - first.min(peak)),
        lt(decay(10.0)),
        lt(decay(20.0)),
        lt(decay(40.0)),
        when,
        (1.0 + rhythm.onsets.len() as f32).ln(),
        rhythm.onsets.len() as f32 / seconds.max(0.25) / 8.0,
        rhythm.pulse,
        levels.crest_db / 12.0,
        levels.width,
        levels.air.max(1e-5).log10(),
        mean(&cent),
        std_dev(&cent),
        drift(&cent),
        mean(&flat) * 4.0,
        std_dev(&loud) / 10.0,
        drift(&loud) / 10.0,
        tonal.tonalness,
        tonal.voiced,
        if tonal.f0 > 0.0 { (tonal.f0 / 100.0).log2() } else { 0.0 },
        tonal.glide,
        chroma_top * 4.0,
    ]);

    // Spectrum: overall shape, movement, and the shape of attack, body and tail.
    let db = |v: f32| ((v + 1e-10) / 1.0).log10();
    let average = |from: usize, to: usize| {
        let mut m = [0.0f32; MELS];
        let to = to.min(n).max(from + 1).min(n.max(1));
        for fr in &mel.frames[from.min(n - 1)..to] {
            for (a, b) in m.iter_mut().zip(fr) {
                *a += b;
            }
        }
        let s: f32 = m.iter().sum::<f32>().max(1e-9);
        m.map(|v| db(v / s + 1e-6))
    };
    let whole = average(first, last + 1);
    f.extend((0..32).map(|i| resample(&whole, 32, i)));
    let logs: Vec<[f32; MELS]> = live.iter().map(|&i| mel.frames[i].map(|v| db(v / top + 1e-8))).collect();
    let mut dev = [0.0f32; MELS];
    for (b, d) in dev.iter_mut().enumerate() {
        *d = std_dev(&logs.iter().map(|l| l[b]).collect::<Vec<_>>());
    }
    f.extend((0..32).map(|i| resample(&dev, 32, i)));
    let a = (0.03 * FPS) as usize;
    for (from, to) in [(peak, peak + a), (peak + a * 2, peak + a * 7), (first + (last - first) * 3 / 4, last + 1)] {
        let m = average(from, to);
        f.extend((0..16).map(|i| resample(&m, 16, i)));
    }
    debug_assert_eq!(f.len(), FEATURES);
    for v in &mut f {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
    f
}

fn resample(x: &[f32; MELS], out: usize, i: usize) -> f32 {
    let (a, b) = (i * MELS / out, ((i + 1) * MELS).div_ceil(out).min(MELS));
    mean(&x[a..b])
}

/// Dials in 0..=1. Descriptive, computed from the signal, not a judgement of quality.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Character {
    pub energy: f32,
    pub dance: f32,
    pub bright: f32,
    pub mood: f32,
    pub punch: f32,
    pub tonal: f32,
}

pub fn character(
    mel: &MelFrames, tonal: &Tonal, rhythm: &Rhythm, levels: &Levels, seconds: f32,
    bpm: Option<f32>, major: Option<f32>,
) -> Character {
    let squash = |x: f32, mid: f32, slope: f32| 1.0 / (1.0 + (-(x - mid) * slope).exp());
    let top = mel.energy.iter().copied().fold(0.0f32, f32::max).max(1e-12);
    let mut cent: Vec<f32> = (0..mel.energy.len()).filter(|&i| mel.energy[i] > top * 1e-3).map(|i| mel.centroid[i]).collect();
    let bright = squash((median(&mut cent).max(40.0) / 1800.0).log2(), 0.0, 1.3);
    let density = rhythm.onsets.len() as f32 / seconds.max(0.5);
    let loud = squash(levels.lufs, -15.0, 0.28);
    let busy = squash(density, 4.0, 0.6);
    let energy = 0.55 * loud + 0.27 * busy + 0.18 * bright;
    let groove = bpm.map_or(0.2, |b| (-((b - 118.0) / 45.0).powi(2)).exp());
    let dance = (0.62 * squash(rhythm.pulse, 0.33, 9.0) + 0.38 * groove) * if bpm.is_some() { 1.0 } else { 0.4 };
    let mood = 0.5 * major.unwrap_or(0.5) + 0.2 * bright + 0.3 * squash(density, 3.5, 0.5);
    Character {
        energy,
        dance,
        bright,
        mood,
        punch: squash(levels.crest_db, 12.0, 0.35),
        tonal: squash(tonal.tonalness, 0.5, 7.0),
    }
}
