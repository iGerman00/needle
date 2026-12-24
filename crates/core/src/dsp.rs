//! Small signal-processing building blocks shared by the detectors.

use std::f32::consts::PI;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

/// Streaming windowed-sinc resampler to a fixed output rate.
pub struct Resampler {
    step: f64,
    pos: f64,
    half: usize,
    phases: usize,
    table: Vec<f32>,
    hist: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = from as f64 / to as f64;
        let cutoff = (1.0 / step).min(1.0) as f32 * 0.94;
        let half = ((12.0 * step.max(1.0)).ceil() as usize).min(256);
        // An integer ratio only ever lands on phase zero.
        let phases = if step.fract() == 0.0 { 1 } else { 160 };
        let taps = 2 * half;
        let mut table = Vec::with_capacity((phases + 1) * taps);
        for p in 0..=phases {
            let frac = p as f32 / phases as f32;
            let start = table.len();
            for i in 0..taps {
                let x = i as f32 - (half as f32 - 1.0) - frac;
                let s = if x.abs() < 1e-6 { 1.0 } else { (PI * x * cutoff).sin() / (PI * x * cutoff) };
                let w = 0.5 + 0.5 * (PI * x / half as f32).clamp(-PI, PI).cos();
                table.push(s * w);
            }
            let sum: f32 = table[start..].iter().sum();
            table[start..].iter_mut().for_each(|v| *v /= sum);
        }
        Self { step, pos: 0.0, half, phases, table, hist: vec![0.0; half - 1] }
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.hist.extend_from_slice(input);
        let taps = 2 * self.half;
        while (self.pos as usize) + taps <= self.hist.len() {
            let i = self.pos as usize;
            let p = ((self.pos - i as f64) * self.phases as f64).round() as usize;
            let k = &self.table[p * taps..(p + 1) * taps];
            out.push(dot(&self.hist[i..i + taps], k));
            self.pos += self.step;
        }
        let used = (self.pos as usize).min(self.hist.len());
        self.hist.drain(..used);
        self.pos -= used as f64;
    }

    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let pad = vec![0.0; self.half];
        self.push(&pad, out);
    }
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let ((ca, ra), (cb, rb)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let tail: f32 = ra.iter().zip(rb).map(|(x, y)| x * y).sum();
    for (x, y) in ca.iter().zip(cb) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    acc.iter().sum::<f32>() + tail
}

/// Hann-windowed magnitude STFT with reusable buffers.
pub struct Stft {
    pub size: usize,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    spec: Vec<Complex32>,
    scratch: Vec<Complex32>,
    pub mag: Vec<f32>,
}

impl Stft {
    pub fn new(planner: &mut RealFftPlanner<f32>, size: usize) -> Self {
        let fft = planner.plan_fft_forward(size);
        Self {
            size,
            window: hann(size),
            input: vec![0.0; size],
            spec: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            mag: vec![0.0; size / 2 + 1],
            fft,
        }
    }

    /// Magnitudes of the frame starting at `start`; samples outside `x` read as zero.
    pub fn frame(&mut self, x: &[f32], start: isize) -> &[f32] {
        for (i, v) in self.input.iter_mut().enumerate() {
            let j = start + i as isize;
            *v = if j >= 0 && (j as usize) < x.len() { x[j as usize] * self.window[i] } else { 0.0 };
        }
        self.run();
        &self.mag
    }

    /// Whole-buffer frame for input shorter than the FFT: the window fits the input.
    pub fn short(&mut self, x: &[f32]) -> &[f32] {
        let n = x.len().min(self.size);
        self.input.fill(0.0);
        for i in 0..n {
            let w = 0.5 - 0.5 * (2.0 * PI * (i as f32 + 0.5) / n as f32).cos();
            self.input[i] = x[i] * w;
        }
        self.run();
        &self.mag
    }

    fn run(&mut self) {
        self.fft
            .process_with_scratch(&mut self.input, &mut self.spec, &mut self.scratch)
            .expect("buffer sizes come from the plan");
        for (m, c) in self.mag.iter_mut().zip(&self.spec) {
            *m = c.norm();
        }
    }
}

pub fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos()).collect()
}

/// Autocorrelation for lags `0..max_lag`, corrected for shrinking overlap and
/// scaled so lag zero is one.
pub fn autocorrelation(planner: &mut RealFftPlanner<f32>, x: &[f32], max_lag: usize) -> Vec<f32> {
    let n = x.len();
    let max_lag = max_lag.min(n);
    if max_lag == 0 {
        return Vec::new();
    }
    let size = (n + max_lag).next_power_of_two();
    let fwd = planner.plan_fft_forward(size);
    let inv = planner.plan_fft_inverse(size);
    let mut buf = fwd.make_input_vec();
    buf[..n].copy_from_slice(x);
    let mut spec = fwd.make_output_vec();
    fwd.process(&mut buf, &mut spec).expect("planned size");
    for c in spec.iter_mut() {
        *c = Complex32::new(c.norm_sqr(), 0.0);
    }
    inv.process(&mut spec, &mut buf).expect("planned size");
    let r0 = buf[0].max(1e-12) / n as f32;
    // Cap the correction so a handful of overlapping frames cannot dominate.
    (0..max_lag).map(|k| buf[k] / ((n - k) as f32).max(n as f32 * 0.25) / r0).collect()
}

/// Linear interpolation into `x`, zero outside.
pub fn sample_at(x: &[f32], pos: f32) -> f32 {
    if pos < 0.0 {
        return 0.0;
    }
    let i = pos as usize;
    if i + 1 >= x.len() {
        return 0.0;
    }
    let f = pos - i as f32;
    x[i] * (1.0 - f) + x[i + 1] * f
}

pub fn mean(x: &[f32]) -> f32 {
    if x.is_empty() { 0.0 } else { x.iter().sum::<f32>() / x.len() as f32 }
}

pub fn std_dev(x: &[f32]) -> f32 {
    let m = mean(x);
    if x.is_empty() { 0.0 } else { (x.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / x.len() as f32).sqrt() }
}

pub fn median(x: &mut [f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    x.sort_by(f32::total_cmp);
    x[x.len() / 2]
}
