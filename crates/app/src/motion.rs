//! Springs. Everything that moves in the interface goes through here, so nothing
//! repaints once it has settled.

use std::collections::HashMap;
use std::hash::Hash;

use eframe::egui::Id;

#[derive(Clone, Copy, Default)]
struct Spring {
    x: f32,
    v: f32,
    seen: u64,
}

#[derive(Default)]
pub struct Motion {
    springs: HashMap<Id, Spring>,
    frame: u64,
    dt: f32,
    moving: bool,
    pub reduced: bool,
}

/// How a spring feels: angular frequency and damping ratio.
#[derive(Clone, Copy)]
pub struct Feel(pub f32, pub f32);

/// Buttons and lamps.
pub const QUICK: Feel = Feel(38.0, 1.0);
/// Selection, panels.
pub const SMOOTH: Feel = Feel(22.0, 0.95);
/// Motorised faders and the key knob: quick, with a trace of overshoot.
pub const FLYING: Feel = Feel(15.0, 0.78);
/// Meter needle: about 300 ms to settle, as on a real VU.
pub const NEEDLE: Feel = Feel(15.5, 0.82);

impl Motion {
    pub fn new(reduced: bool) -> Self {
        Self { reduced, ..Default::default() }
    }

    pub fn begin(&mut self, dt: f32) {
        self.frame += 1;
        self.dt = dt.clamp(0.0, 0.05);
        self.moving = false;
        if self.frame.is_multiple_of(600) {
            let old = self.frame - 600;
            self.springs.retain(|_, s| s.seen > old);
        }
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Seconds since the last frame.
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// Let [`Self::from`] play again from its start.
    pub fn forget(&mut self, key: impl Hash + std::fmt::Debug) {
        self.springs.remove(&Id::unique(key));
    }

    /// Ease the value called `key` towards `target`, starting at the target.
    pub fn to(&mut self, key: impl Hash + std::fmt::Debug, target: f32, feel: Feel) -> f32 {
        self.from(key, target, target, feel)
    }

    /// Same, but a value seen for the first time starts at `start`.
    pub fn from(&mut self, key: impl Hash + std::fmt::Debug, start: f32, target: f32, Feel(w, z): Feel) -> f32 {
        let s = self.springs.entry(Id::unique(key)).or_insert(Spring { x: start, v: 0.0, seen: 0 });
        // Off screen for a while: do not replay a stale movement.
        if s.seen != 0 && self.frame - s.seen > 30 {
            s.x = start;
            s.v = 0.0;
        }
        s.seen = self.frame;
        if self.reduced || !target.is_finite() {
            (s.x, s.v) = (target, 0.0);
            return target;
        }
        // Small fixed steps stay stable at any frame rate.
        let steps = (self.dt / 0.004).ceil().max(1.0) as usize;
        let h = self.dt / steps as f32;
        for _ in 0..steps {
            s.v += (w * w * (target - s.x) - 2.0 * z * w * s.v) * h;
            s.x += s.v * h;
        }
        let scale = target.abs().max(1.0);
        if (s.x - target).abs() < 0.0008 * scale && s.v.abs() < 0.01 * scale {
            (s.x, s.v) = (target, 0.0);
        } else {
            self.moving = true;
        }
        s.x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_and_go_quiet() {
        for feel in [QUICK, SMOOTH, FLYING, NEEDLE] {
            let mut m = Motion::default();
            m.begin(0.016);
            m.from("x", 0.0, 1.0, feel);
            assert!(m.moving());
            for _ in 0..120 {
                m.begin(0.016);
                m.to("x", 1.0, feel);
            }
            assert!(!m.moving());
            assert_eq!(m.to("x", 1.0, feel), 1.0);
        }
    }
}
