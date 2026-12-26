//! Popups pour out of the button that opened them, and are sucked back in.
//!
//! The finished popup is turned into triangles and bent through a funnel whose
//! narrow end is the button, so text and controls flow along with it.

use eframe::egui::{
    self, Id, InnerResponse, LayerId, Mesh, Order, Pos2, Rect, Response, Shape,
    epaint::{ClippedShape, Primitive, Vertex},
    lerp, pos2,
};

use crate::haze::Haze;
use crate::motion::{Feel, Motion};
use crate::theme::flat;

const POUR: Feel = Feel(11.5, 1.0);
/// Coming into focus, in the flat look.
const FOCUS: Feel = Feel(22.5, 1.0);
/// Popups on show, and those on their way back.
#[derive(Default)]
pub struct Genie {
    out: Vec<Popup>,
    haze: Haze,
    /// One look is giving way to the other, and every frame is laid out in both.
    pub changing: bool,
}

struct Popup {
    owner: Id,
    /// In the metal look and in the flat one, as both can be on show.
    looks: [Option<Look>; 2],
    /// Goes through the funnel, and stays with that until it has arrived.
    pours: bool,
    seen: u64,
}

struct Look {
    funnel: Funnel,
    rect: Rect,
    /// Kept as last drawn, since closing leaves nothing to draw from.
    shapes: Vec<ClippedShape>,
    /// The same as triangles, made once when it starts to close.
    sheet: Option<Vec<Mesh>>,
}

impl Genie {
    /// Call for every popup in every frame, open or not, right after showing it.
    pub fn pop<R>(&mut self, m: &mut Motion, button: &Response, shown: Option<InnerResponse<R>>) {
        let ctx = &button.ctx;
        let key = ("genie", button.id);
        let now = ctx.cumulative_frame_nr();
        let look = flat() as usize;
        // Coming into focus is only for the flat look on its own. Two looks at once have to
        // move as one.
        let pours = self.changing || !flat();
        let feel = |pours| if pours { POUR } else { FOCUS };
        if flat() {
            self.haze.warm(ctx);
        }
        // A popup whose button left the window has nowhere to go back to.
        self.out.retain(|p| now - p.seen <= 2);
        let known = self.out.iter().position(|p| p.owner == button.id);
        if let Some(shown) = shown {
            let layer = shown.response.layer_id;
            let shapes: Vec<ClippedShape> = ctx.graphics(|g| g.get(layer).map(|l| l.all_entries().cloned().collect())).unwrap_or_default();
            // With its shadow, which has to go down the funnel too.
            let seen: Rect = shapes.iter().map(|s| s.shape.visual_bounding_rect().intersect(s.clip_rect)).filter(|r| r.is_positive()).fold(shown.response.rect, Rect::union);
            let drawn = Look { funnel: Funnel::new(shown.response.rect, seen, button.rect), rect: shown.response.rect, shapes, sheet: None };
            let i = known.unwrap_or_else(|| {
                m.forget(key);
                self.out.push(Popup { owner: button.id, looks: [None, None], pours, seen: now });
                self.out.len() - 1
            });
            let popup = &mut self.out[i];
            popup.seen = now;
            popup.pours |= pours;
            let out = m.from(key, 0.0, 1.0, feel(popup.pours));
            // The end of the spring is too slow to see. Text that is not quite in place is softer,
            // though, so in the flat look it has to get closer before the real popup takes over.
            if out < if popup.pours { 0.996 } else { 0.9995 } {
                let changed = if !popup.pours {
                    self.haze.over(ctx, button.id, drawn.rect, button.rect.center(), &drawn.shapes, out)
                } else {
                    let bent = drawn.funnel.bend(drawn.funnel.cut(ctx, &drawn.shapes), 1.0 - out);
                    bent.map(|shape| (Rect::EVERYTHING, shape)).collect()
                };
                ctx.graphics_mut(|g| {
                    let list = g.entry(layer);
                    for i in 0..list.next_idx().0 {
                        list.reset_shape(egui::layers::ShapeIdx(i));
                    }
                    for (clip, shape) in changed {
                        list.add(clip, shape);
                    }
                });
            } else {
                popup.pours = pours;
            }
            popup.looks[look] = Some(drawn);
        } else if let Some(i) = known {
            self.out[i].pours |= pours;
            let out = m.to(key, 0.0, feel(self.out[i].pours));
            if out < 0.015 {
                self.out.remove(i);
                ctx.request_repaint();
                return;
            }
            let popup = &mut self.out[i];
            popup.seen = now;
            let Some(drawn) = &mut popup.looks[look] else { return };
            let layer = LayerId::new(Order::Foreground, Id::unique(key));
            if !popup.pours {
                let hazy = self.haze.over(ctx, button.id, drawn.rect, button.rect.center(), &drawn.shapes, out);
                let p = ctx.layer_painter(layer);
                for (clip, shape) in hazy {
                    p.with_clip_rect(clip).add(shape);
                }
                return;
            }
            let sheet = drawn.sheet.get_or_insert_with(|| drawn.funnel.cut(ctx, &drawn.shapes)).clone();
            ctx.layer_painter(layer).extend(drawn.funnel.bend(sheet, 1.0 - out));
        }
    }
}

pub fn between(a: Vertex, b: Vertex, t: f32) -> Vertex {
    Vertex { pos: a.pos.lerp(b.pos, t), uv: a.uv.lerp(b.uv, t), color: a.color.lerp_to_gamma(b.color, t) }
}

/// The part of a triangle inside `rect`. Clip rectangles cannot bend, so what they
/// hide has to be cut away first.
pub fn clip(corners: &[Vertex; 3], rect: Rect) -> Vec<Vertex> {
    let mut shape = corners.to_vec();
    let sides: [&dyn Fn(Pos2) -> f32; 4] = [&|p| p.x - rect.left(), &|p| rect.right() - p.x, &|p| p.y - rect.top(), &|p| rect.bottom() - p.y];
    for inside in sides {
        let mut next = Vec::with_capacity(shape.len() + 1);
        for (i, &a) in shape.iter().enumerate() {
            let b = shape[(i + 1) % shape.len()];
            let (da, db) = (inside(a.pos), inside(b.pos));
            if da >= 0.0 {
                next.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                next.push(between(a, b, da / (da - db)));
            }
        }
        shape = next;
    }
    shape
}

/// Works in `along`, the distance from the button's edge, and `across`.
struct Funnel {
    sideways: bool,
    /// Which way the popup lies from the button.
    sign: f32,
    edge: f32,
    /// How far the near side lies behind the edge, where the popup covers the button.
    behind: f32,
    length: f32,
    /// How far the last of the shadow has to go.
    reach: f32,
    wide: (f32, f32),
    mouth: (f32, f32),
}

impl Funnel {
    fn new(popup: Rect, seen: Rect, button: Rect) -> Self {
        let sideways = popup.right() <= button.left() + 1.0 || popup.left() >= button.right() - 1.0;
        let after = if sideways { popup.center().x > button.center().x } else { popup.center().y > button.center().y };
        let (edge, far, near, wide, middle, room) = match (sideways, after) {
            (true, true) => (button.right(), popup.right(), popup.left(), popup.y_range(), button.center().y, button.height()),
            (true, false) => (button.left(), popup.left(), popup.right(), popup.y_range(), button.center().y, button.height()),
            (false, true) => (button.bottom(), popup.bottom(), popup.top(), popup.x_range(), button.center().x, button.width()),
            (false, false) => (button.top(), popup.top(), popup.bottom(), popup.x_range(), button.center().x, button.width()),
        };
        let half = (room * 0.32).min(16.0);
        let sign = if after { 1.0 } else { -1.0 };
        let behind = ((near - edge) * sign).min(0.0);
        let length = ((far - edge) * sign - behind).max(1.0);
        let last = match (sideways, after) {
            (true, true) => seen.right(),
            (true, false) => seen.left(),
            (false, true) => seen.bottom(),
            (false, false) => seen.top(),
        };
        Self { sideways, sign, edge, behind, length, reach: ((last - edge) * sign - behind).max(length), wide: (wide.min, wide.max), mouth: (middle - half, middle + half) }
    }

    fn along(&self, p: Pos2) -> f32 {
        (if self.sideways { p.x } else { p.y } - self.edge) * self.sign
    }

    /// `gone` runs from 0, in place, to 1, swallowed.
    fn place(&self, p: Pos2, gone: f32) -> Pos2 {
        let ease = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // The near end narrows first, then the rest is drawn down through it.
        let pinch = ease(gone / 0.5);
        let pulled = ease((gone - 0.22) / 0.78) * self.reach * 1.04;
        // Where there is no room beside the button the popup covers it. It still goes in
        // as one piece, through a mouth that moves from its near side to the button.
        let along = self.along(p) - self.behind;
        // Nothing passes the mouth; what gets there is inside it.
        let along = if along >= 0.0 { (along - pulled).max(0.0) } else { (along + pulled).min(0.0) };
        let narrow = pinch * (1.0 - ease(along.abs() / self.length));
        let (from, to) = (lerp(self.wide.0..=self.mouth.0, narrow), lerp(self.wide.1..=self.mouth.1, narrow));
        let across = if self.sideways { p.y } else { p.x };
        let across = from + (across - self.wide.0) / (self.wide.1 - self.wide.0).max(1.0) * (to - from);
        let along = self.edge + (along + self.behind * (1.0 - ease(gone))) * self.sign;
        if self.sideways { pos2(along, across) } else { pos2(across, along) }
    }

    /// Turn a popup into triangles short enough along the funnel to bend.
    fn cut(&self, ctx: &egui::Context, shapes: &[ClippedShape]) -> Vec<Mesh> {
        // Straight pieces of a curve this steep stay within a pixel of it.
        let pull = (self.wide.0 - self.mouth.0).abs().max((self.wide.1 - self.mouth.1).abs()).max(1.0);
        let piece = (self.length * (1.0 / pull).sqrt()).max(8.0);
        let mut out = Vec::new();
        for part in ctx.tessellate(shapes.to_vec(), ctx.pixels_per_point()) {
            let Primitive::Mesh(mesh) = part.primitive else { continue };
            let mut flat = Mesh { indices: Vec::with_capacity(mesh.indices.len() * 2), vertices: mesh.vertices, texture_id: mesh.texture_id };
            for &t in mesh.indices.as_chunks::<3>().0 {
                let corners = t.map(|i| flat.vertices[i as usize]);
                if corners.iter().all(|v| part.clip_rect.contains(v.pos)) {
                    self.split(&mut flat, t, piece);
                } else {
                    let kept = clip(&corners, part.clip_rect);
                    let first = flat.vertices.len() as u32;
                    flat.vertices.extend(&kept);
                    for i in 2..kept.len() as u32 {
                        self.split(&mut flat, [first, first + i - 1, first + i], piece);
                    }
                }
            }
            if !flat.indices.is_empty() {
                out.push(flat);
            }
        }
        out
    }

    /// Slice a triangle at every multiple of `piece`. Neighbours are cut at the same
    /// places, so they still meet.
    fn split(&self, mesh: &mut Mesh, mut t: [u32; 3], piece: f32) {
        let at = |mesh: &Mesh, i: u32| self.along(mesh.vertices[i as usize].pos) / piece;
        t.sort_by(|a, b| at(mesh, *a).total_cmp(&at(mesh, *b)));
        let [low, middle, high] = t.map(|i| at(mesh, i));
        if !(high - low).is_finite() || high.ceil() - low.floor() <= 1.0 {
            mesh.indices.extend(t);
            return;
        }
        // Two chains climb from the lowest corner to the highest: one past the middle
        // corner, one straight.
        let add = |mesh: &mut Mesh, a: u32, b: u32, t: f32| {
            mesh.vertices.push(between(mesh.vertices[a as usize], mesh.vertices[b as usize], t));
            mesh.vertices.len() as u32 - 1
        };
        let mut last = (t[0], t[0]);
        let mut passed = false;
        let quad = |mesh: &mut Mesh, last: &mut (u32, u32), next: (u32, u32)| {
            mesh.indices.extend([last.0, last.1, next.0, next.0, last.1, next.1]);
            *last = next;
        };
        let mut cut = low.floor() + 1.0;
        while cut < high {
            if !passed && middle <= cut {
                passed = true;
                let straight = add(mesh, t[0], t[2], (middle - low) / (high - low));
                quad(mesh, &mut last, (t[1], straight));
            }
            let bent = if passed { add(mesh, t[1], t[2], (cut - middle) / (high - middle)) } else { add(mesh, t[0], t[1], (cut - low) / (middle - low)) };
            let straight = add(mesh, t[0], t[2], (cut - low) / (high - low));
            quad(mesh, &mut last, (bent, straight));
            cut += 1.0;
        }
        if !passed {
            let straight = add(mesh, t[0], t[2], (middle - low) / (high - low));
            quad(mesh, &mut last, (t[1], straight));
        }
        mesh.indices.extend([last.0, last.1, t[2]]);
    }

    fn bend(&self, mut sheet: Vec<Mesh>, gone: f32) -> impl Iterator<Item = Shape> {
        for v in sheet.iter_mut().flat_map(|m| &mut m.vertices) {
            v.pos = self.place(v.pos, gone);
        }
        sheet.into_iter().map(Shape::mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_start_at_the_button_and_end_in_place() {
        let button = Rect::from_min_max(pos2(200.0, 100.0), pos2(240.0, 130.0));
        for popup in [[(100.0, 136.0), (300.0, 500.0)], [(100.0, 0.0), (300.0, 94.0)], [(0.0, 20.0), (194.0, 220.0)], [(246.0, 20.0), (400.0, 220.0)], [(60.0, 10.0), (330.0, 180.0)], [(150.0, 90.0), (420.0, 400.0)]] {
            let popup = Rect::from_min_max(popup[0].into(), popup[1].into());
            let shadow = popup.expand(24.0);
            let f = Funnel::new(popup, shadow, button);
            for p in [popup.min, popup.max, popup.center(), popup.right_top(), shadow.center_top(), shadow.center_bottom(), shadow.left_center(), shadow.right_center()] {
                assert!(f.place(p, 0.0).distance(p) < 0.01, "{popup:?}");
                // Shut, all of it is within the button, whichever side it came from.
                assert!(button.expand(0.5).contains(f.place(p, 1.0)), "{popup:?}");
                // And nothing is left to vanish at once when it is taken away.
                let left = f.place(p, 0.985);
                assert!((if f.sideways { left.x } else { left.y } - f.edge).abs() < 1.0, "{popup:?} {left:?}");
            }
        }
    }

    #[test]
    fn slicing_keeps_every_triangle_whole() {
        let f = Funnel::new(Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 200.0)), Rect::NOTHING, Rect::from_min_max(pos2(80.0, -30.0), pos2(120.0, -6.0)));
        let v = |x: f32, y: f32| Vertex { pos: pos2(x, y), uv: pos2(0.0, 0.0), color: egui::Color32::WHITE };
        for corners in [[v(0.0, 0.0), v(200.0, 90.0), v(20.0, 200.0)], [v(0.0, 50.0), v(100.0, 50.0), v(0.0, 180.0)], [v(0.0, 0.0), v(100.0, 60.0), v(0.0, 60.0)], [v(5.0, 7.0), v(9.0, 7.0), v(9.0, 9.0)]] {
            let mut m = Mesh { indices: Vec::new(), vertices: corners.to_vec(), texture_id: Default::default() };
            f.split(&mut m, [0, 1, 2], 14.0);
            let area = |t: &[u32]| {
                let [a, b, c] = [0, 1, 2].map(|i| m.vertices[t[i] as usize].pos);
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
            };
            let sum: f32 = m.indices.chunks(3).map(area).sum();
            assert!((sum - area(&[0, 1, 2])).abs() < 0.5, "{sum}");
            for t in m.indices.chunks(3) {
                let at = [0, 1, 2].map(|i| f.along(m.vertices[t[i] as usize].pos));
                assert!(at.iter().copied().fold(f32::MIN, f32::max) - at.iter().copied().fold(f32::MAX, f32::min) <= 14.01);
            }
        }
    }

    #[test]
    fn clipping_keeps_only_what_shows() {
        let v = |x: f32, y: f32| Vertex { pos: pos2(x, y), uv: pos2(0.0, 0.0), color: egui::Color32::WHITE };
        let rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 10.0));
        assert!(clip(&[v(20.0, 0.0), v(30.0, 0.0), v(20.0, 9.0)], rect).is_empty());
        let cut = clip(&[v(-5.0, 5.0), v(15.0, 5.0), v(5.0, 25.0)], rect);
        assert!(cut.len() > 3 && cut.iter().all(|v| rect.expand(0.01).contains(v.pos)));
    }
}
