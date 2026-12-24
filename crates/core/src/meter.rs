//! Level metering: BS.1770 loudness, true peak, stereo image.

use serde::{Deserialize, Serialize};

const FLOOR_DB: f32 = -70.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Levels {
    /// Integrated loudness, LUFS.
    pub lufs: f32,
    /// True peak, dBTP.
    pub peak_db: f32,
    /// Peak-to-RMS ratio, dB.
    pub crest_db: f32,
    /// 0 is mono, 1 is fully decorrelated or out of phase.
    pub width: f32,
    /// Share of energy above 10 kHz.
    pub air: f32,
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }

    fn shelf(rate: f64) -> Self {
        let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
        let k = (std::f64::consts::PI * f0 / rate).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        }
    }

    fn highpass(rate: f64) -> Self {
        let (f0, q) = (38.13547087602444, 0.5003270373238773);
        let k = (std::f64::consts::PI * f0 / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [1.0, -2.0, 1.0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        }
    }

    fn high_10k(rate: f64) -> Self {
        let f = (10_000.0f64).min(rate * 0.45);
        let k = (std::f64::consts::PI * f / rate).tan();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let a0 = 1.0 + k / q + k * k;
        Self {
            b: [1.0 / a0, -2.0 / a0, 1.0 / a0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        }
    }
}

const TP_TAPS: usize = 24;

pub struct Meter {
    weight: Vec<[Biquad; 2]>,
    air: Biquad,
    hop: usize,
    fill: usize,
    acc: f64,
    hops: Vec<f64>,
    peak: f32,
    sum_sq: f64,
    side: f64,
    mid: f64,
    air_sq: f64,
    mono_sq: f64,
    n: u64,
    tail: Vec<f32>,
    fir: [[f32; TP_TAPS]; 3],
}

impl Meter {
    pub fn new(rate: u32, channels: usize) -> Self {
        let r = rate as f64;
        let mut fir = [[0.0; TP_TAPS]; 3];
        for (p, row) in fir.iter_mut().enumerate() {
            let frac = (p + 1) as f32 / 4.0;
            for (i, v) in row.iter_mut().enumerate() {
                let x = i as f32 - (TP_TAPS as f32 / 2.0 - 1.0) - frac;
                let px = std::f32::consts::PI * x;
                *v = px.sin() / px * (0.5 + 0.5 * (px / (TP_TAPS as f32 / 2.0)).cos());
            }
        }
        Self {
            weight: vec![[Biquad::shelf(r), Biquad::highpass(r)]; channels],
            air: Biquad::high_10k(r),
            hop: (rate as usize / 10).max(1),
            fill: 0,
            acc: 0.0,
            hops: Vec::new(),
            peak: 0.0,
            sum_sq: 0.0,
            side: 0.0,
            mid: 0.0,
            air_sq: 0.0,
            mono_sq: 0.0,
            n: 0,
            tail: vec![0.0; TP_TAPS * channels],
            fir,
        }
    }

    /// Feed interleaved samples; the mono fold is appended to `mono`.
    pub fn push(&mut self, x: &[f32], channels: usize, mono: &mut Vec<f32>) {
        for frame in x.chunks_exact(channels) {
            let mut m = 0.0f64;
            for (c, &s) in frame.iter().enumerate() {
                let s = if s.is_finite() { s as f64 } else { 0.0 };
                m += s;
                self.sum_sq += s * s;
                let [shelf, hp] = &mut self.weight[c];
                let w = hp.run(shelf.run(s));
                self.acc += w * w;
            }
            m /= channels as f64;
            if channels >= 2 {
                let (l, r) = (frame[0] as f64, frame[1] as f64);
                if l.is_finite() && r.is_finite() {
                    self.mid += (l + r) * (l + r);
                    self.side += (l - r) * (l - r);
                }
            }
            let a = self.air.run(m);
            self.air_sq += a * a;
            self.mono_sq += m * m;
            mono.push(m as f32);
            self.fill += 1;
            if self.fill == self.hop {
                self.hops.push(self.acc / self.hop as f64);
                self.acc = 0.0;
                self.fill = 0;
            }
        }
        self.n += (x.len() / channels) as u64;
        self.true_peak(x, channels);
    }

    /// Four-times oversampled peak. Interpolation only runs next to samples that
    /// could beat the current maximum, which skips almost the entire file.
    fn true_peak(&mut self, x: &[f32], ch: usize) {
        let carry = self.tail.len();
        let at = |i: usize| if i < carry { self.tail[i] } else { x[i - carry] };
        let frames = (carry + x.len()) / ch;
        let mut peak = self.peak;
        for v in x {
            let v = v.abs();
            if v.is_finite() && v > peak {
                peak = v;
            }
        }
        for f in 0..frames.saturating_sub(TP_TAPS) {
            for c in 0..ch {
                let mid = f + TP_TAPS / 2 - 1;
                let a = at(mid * ch + c).abs().max(at((mid + 1) * ch + c).abs());
                if a < peak * 0.75 || a < 1e-4 {
                    continue;
                }
                for row in &self.fir {
                    let v: f32 = row.iter().enumerate().map(|(i, k)| k * at((f + i) * ch + c)).sum();
                    if v.is_finite() {
                        peak = peak.max(v.abs());
                    }
                }
            }
        }
        self.peak = peak;
        if x.len() >= carry {
            let start = x.len() - carry;
            self.tail.copy_from_slice(&x[start..]);
        } else {
            self.tail.drain(..x.len());
            self.tail.extend_from_slice(x);
        }
    }

    pub fn finish(self) -> Levels {
        let channels = self.weight.len().max(1) as f64;
        let to_lufs = |p: f64| if p > 1e-10 { (-0.691 + 10.0 * p.log10()) as f32 } else { FLOOR_DB };
        let blocks: Vec<f64> = self.hops.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
        let lufs = if blocks.is_empty() {
            // Shorter than one gating block: loudness over what exists.
            let total = self.hops.iter().sum::<f64>() * self.hop as f64 + self.acc;
            to_lufs(total / (self.n.max(1) as f64))
        } else {
            let gate = |min: f64| {
                let (s, n) = blocks.iter().filter(|b| **b > min).fold((0.0, 0u32), |(s, n), b| (s + b, n + 1));
                if n == 0 { 0.0 } else { s / n as f64 }
            };
            let abs = 10f64.powf((-70.0 + 0.691) / 10.0);
            let rel = gate(abs) * 0.1;
            to_lufs(gate(abs.max(rel)))
        };
        let db = |v: f64| if v > 1e-7 { 20.0 * v.log10() as f32 } else { FLOOR_DB };
        let rms = (self.sum_sq / (self.n.max(1) as f64 * channels)).sqrt();
        let peak_db = db(self.peak as f64);
        Levels {
            lufs: lufs.max(FLOOR_DB),
            peak_db,
            crest_db: (peak_db - db(rms)).clamp(0.0, 60.0),
            width: if self.mid + self.side > 0.0 {
                (2.0 * self.side / (self.mid + self.side)).min(1.0) as f32
            } else {
                0.0
            },
            air: if self.mono_sq > 0.0 { (self.air_sq / self.mono_sq).min(1.0) as f32 } else { 0.0 },
        }
    }
}
