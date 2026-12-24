//! Tiny feed-forward networks, trained offline (see `training/`) and embedded.

use std::sync::LazyLock;

pub struct Mlp {
    mean: Vec<f32>,
    scale: Vec<f32>,
    /// (weights row-major by output, bias)
    layers: Vec<(Vec<f32>, Vec<f32>)>,
}

impl Mlp {
    /// Layout, little endian: `u32` layer count, `u32` sizes (count + 1), then
    /// f32 mean, scale, and per layer weights and bias.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut at = 0;
        let mut word = || {
            let w = bytes.get(at..at + 4)?;
            at += 4;
            Some([w[0], w[1], w[2], w[3]])
        };
        let count = u32::from_le_bytes(word()?) as usize;
        if count == 0 || count > 8 {
            return None;
        }
        let sizes: Vec<usize> = (0..=count).map(|_| word().map(|w| u32::from_le_bytes(w) as usize)).collect::<Option<_>>()?;
        if sizes.iter().any(|s| *s == 0 || *s > 4096) {
            return None;
        }
        let mut floats = |n: usize| (0..n).map(|_| word().map(f32::from_le_bytes)).collect::<Option<Vec<f32>>>();
        let mean = floats(sizes[0])?;
        let scale = floats(sizes[0])?;
        let layers = sizes.windows(2).map(|w| Some((floats(w[0] * w[1])?, floats(w[1])?))).collect::<Option<_>>()?;
        Some(Self { mean, scale, layers })
    }

    pub fn inputs(&self) -> usize {
        self.mean.len()
    }

    pub fn outputs(&self) -> usize {
        self.layers.last().map_or(0, |l| l.1.len())
    }

    /// Returns (last hidden activations, outputs).
    pub fn run(&self, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        debug_assert_eq!(x.len(), self.inputs());
        let mut v: Vec<f32> = x.iter().zip(&self.mean).zip(&self.scale).map(|((x, m), s)| ((x - m) * s).clamp(-6.0, 6.0)).collect();
        let mut hidden = v.clone();
        for (i, (w, b)) in self.layers.iter().enumerate() {
            let mut y: Vec<f32> = w.chunks_exact(v.len()).zip(b).map(|(row, b)| crate::dsp::dot(row, &v) + b).collect();
            if i + 1 < self.layers.len() {
                y.iter_mut().for_each(|v| *v = v.max(0.0));
                hidden.clone_from(&y);
            }
            v = y;
        }
        (hidden, v)
    }
}

pub fn softmax(x: &mut [f32]) {
    let top = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for v in x.iter_mut() {
        *v = (*v - top).exp();
        sum += *v;
    }
    x.iter_mut().for_each(|v| *v /= sum);
}

macro_rules! model {
    ($name:ident, $file:literal) => {
        pub static $name: LazyLock<Mlp> = LazyLock::new(|| {
            Mlp::parse(include_bytes!(concat!("../models/", $file))).expect(concat!("embedded model ", $file))
        });
    };
}

model!(KEY, "key.bin");
model!(ROOT, "root.bin");
model!(TEMPO, "tempo.bin");
model!(TYPE, "type.bin");
model!(FORM, "form.bin");
