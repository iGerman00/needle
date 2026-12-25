//! Scene changes in the list: pages slide past each other, and clearing Check
//! runs it through a shredder.

use std::time::Instant;

use eframe::egui::{Painter, Rect, Vec2, epaint::ClippedShape, layers::ShapeIdx, vec2};

use crate::motion::{Motion, SMOOTH};

/// A change asked for while drawing. It waits for the old list to be on screen, so
/// there is something to animate away.
#[derive(Clone, Copy, PartialEq)]
pub enum Change {
    Turn(bool),
    Clear,
}

/// The old list, drawn over the new one until it is gone.
pub struct Ghost {
    shapes: Vec<(ClippedShape, Rect)>,
    how: Change,
    since: Instant,
}

const STRIPS: usize = 22;
const SHRED_SECONDS: f32 = 0.85;

/// Move everything painted since `from`, and keep it inside `rect`.
pub fn shift(p: &Painter, from: ShapeIdx, by: Vec2, rect: Rect) {
    p.ctx().graphics_mut(|g| {
        let list = g.entry(p.layer_id());
        for i in from.0..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(i), |s| {
                s.shape.translate(by);
                s.clip_rect = s.clip_rect.translate(by).intersect(rect);
            });
        }
    });
}

impl Ghost {
    /// Everything painted since `from`.
    pub fn catch(p: &Painter, from: ShapeIdx, how: Change) -> Self {
        let shapes = p.ctx().graphics(|g| g.get(p.layer_id()).map(|l| l.all_entries().skip(from.0).cloned().collect::<Vec<_>>())).unwrap_or_default();
        let shapes = shapes.into_iter().filter_map(|s| {
            let seen = s.shape.visual_bounding_rect().intersect(s.clip_rect);
            seen.is_positive().then_some((s, seen))
        });
        Self { shapes: shapes.collect(), how, since: Instant::now() }
    }

    /// Where the new list belongs meanwhile.
    pub fn offset(&self, m: &mut Motion, rect: Rect) -> f32 {
        let Change::Turn(checking) = self.how else { return 0.0 };
        let t = m.from("page", 0.0, 1.0, SMOOTH);
        (1.0 - t) * rect.width() * if checking { 1.0 } else { -1.0 }
    }

    /// False once there is nothing left to show.
    pub fn draw(&self, p: &Painter, rect: Rect, offset: f32) -> bool {
        match self.how {
            Change::Turn(checking) => {
                let by = vec2(offset + if checking { -rect.width() } else { rect.width() }, 0.0);
                for (s, seen) in &self.shapes {
                    paint(p, s, seen.translate(by).intersect(rect), by);
                }
                offset != 0.0
            }
            Change::Clear => {
                let t = self.since.elapsed().as_secs_f32();
                let width = rect.width() / STRIPS as f32;
                for i in 0..STRIPS {
                    // Neighbours part at once, then each strip falls in its own time.
                    let odd = (i * 7 % STRIPS) as f32 / STRIPS as f32;
                    let fall = (t - 0.07 - odd * 0.16).max(0.0);
                    let by = vec2((odd - 0.5) * 26.0 * fall, (i % 2) as f32 * 9.0 * (t / 0.07).min(1.0) + 2600.0 * fall * fall);
                    let strip = Rect::from_min_size(rect.min + vec2(i as f32 * width, 0.0), vec2(width - 1.2, rect.height()));
                    for (s, seen) in &self.shapes {
                        let part = seen.intersect(strip);
                        if part.is_positive() {
                            paint(p, s, part.translate(by).intersect(rect), by);
                        }
                    }
                }
                t < SHRED_SECONDS
            }
        }
    }
}

fn paint(p: &Painter, s: &ClippedShape, clip: Rect, by: Vec2) {
    if clip.is_positive() {
        let mut shape = s.shape.clone();
        shape.translate(by);
        p.with_clip_rect(clip).add(shape);
    }
}
