//! Popups pour out of the button that opened them, and are sucked back in.
//!
//! The finished popup is turned into triangles and bent through a funnel whose
//! narrow end is the button, so text and controls flow along with it.

use eframe::egui::{
    self, Id, InnerResponse, LayerId, Mesh, Order, Pos2, Rect, Response, Shape,
    epaint::{ClippedShape, Primitive, Vertex},
    lerp, pos2,
};

use crate::motion::{Feel, Motion};

const POUR: Feel = Feel(11.5, 1.0);
/// Pieces no longer than this along the funnel bend smoothly.
const PIECE: f32 = 9.0;

/// The popup on show, or on its way back.
#[derive(Default)]
pub struct Genie {
    owner: Option<Id>,
    shapes: Vec<ClippedShape>,
    funnel: Option<Funnel>,
}

impl Genie {
    /// Call for every popup in every frame, open or not, right after showing it.
    pub fn pop<R>(&mut self, m: &mut Motion, button: &Response, shown: Option<InnerResponse<R>>) {
        let ctx = &button.ctx;
        let key = ("genie", button.id);
        if let Some(shown) = shown {
            let layer = shown.response.layer_id;
            self.owner = Some(button.id);
            self.funnel = Some(Funnel::new(shown.response.rect, button.rect));
            // Kept as it is now, since closing leaves nothing to draw from.
            self.shapes = ctx.graphics(|g| g.get(layer).map(|l| l.all_entries().cloned().collect())).unwrap_or_default();
            let out = m.from(key, 0.0, 1.0, POUR);
            if out < 1.0 {
                let bent = self.bend(ctx, 1.0 - out);
                ctx.graphics_mut(|g| {
                    let list = g.entry(layer);
                    for i in 0..list.next_idx().0 {
                        list.reset_shape(egui::layers::ShapeIdx(i));
                    }
                    list.extend(Rect::EVERYTHING, bent);
                });
            }
        } else if self.owner == Some(button.id) {
            let out = m.to(key, 0.0, POUR);
            if out < 0.015 {
                *self = Self::default();
                ctx.request_repaint();
                return;
            }
            let layer = LayerId::new(Order::Foreground, Id::unique("genie"));
            ctx.layer_painter(layer).extend(self.bend(ctx, 1.0 - out));
        }
    }

    fn bend(&self, ctx: &egui::Context, gone: f32) -> Vec<Shape> {
        let Some(funnel) = &self.funnel else { return Vec::new() };
        let mut out = Vec::new();
        for part in ctx.tessellate(self.shapes.clone(), ctx.pixels_per_point()) {
            let Primitive::Mesh(mesh) = part.primitive else { continue };
            let mut bent = Mesh::with_texture(mesh.texture_id);
            for t in mesh.indices.as_chunks::<3>().0 {
                let corners = t.map(|i| mesh.vertices[i as usize]);
                if corners.iter().all(|v| part.clip_rect.contains(v.pos)) {
                    funnel.add(&mut bent, corners, gone);
                } else {
                    let cut = clip(&corners, part.clip_rect);
                    for i in 2..cut.len() {
                        funnel.add(&mut bent, [cut[0], cut[i - 1], cut[i]], gone);
                    }
                }
            }
            if !bent.is_empty() {
                out.push(Shape::mesh(bent));
            }
        }
        out
    }
}

fn between(a: Vertex, b: Vertex, t: f32) -> Vertex {
    Vertex { pos: a.pos.lerp(b.pos, t), uv: a.uv.lerp(b.uv, t), color: a.color.lerp_to_gamma(b.color, t) }
}

/// The part of a triangle inside `rect`. Clip rectangles cannot bend, so what they
/// hide has to be cut away first.
fn clip(corners: &[Vertex; 3], rect: Rect) -> Vec<Vertex> {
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
    length: f32,
    wide: (f32, f32),
    mouth: (f32, f32),
}

impl Funnel {
    fn new(popup: Rect, button: Rect) -> Self {
        let sideways = popup.right() <= button.left() + 1.0 || popup.left() >= button.right() - 1.0;
        let after = if sideways { popup.center().x > button.center().x } else { popup.center().y > button.center().y };
        let (edge, far, wide, middle, room) = match (sideways, after) {
            (true, true) => (button.right(), popup.right(), popup.y_range(), button.center().y, button.height()),
            (true, false) => (button.left(), popup.left(), popup.y_range(), button.center().y, button.height()),
            (false, true) => (button.bottom(), popup.bottom(), popup.x_range(), button.center().x, button.width()),
            (false, false) => (button.top(), popup.top(), popup.x_range(), button.center().x, button.width()),
        };
        let half = (room * 0.32).min(16.0);
        Self { sideways, sign: if after { 1.0 } else { -1.0 }, edge, length: (far - edge).abs().max(1.0), wide: (wide.min, wide.max), mouth: (middle - half, middle + half) }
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
        let pulled = ease((gone - 0.22) / 0.78) * self.length * 1.04;
        let along = self.along(p);
        // Nothing passes the button; what gets there is inside it.
        let along = if gone > 0.0 { (along - pulled).max(along.min(0.0)) } else { along };
        let narrow = pinch * (1.0 - ease(along / self.length));
        let (from, to) = (lerp(self.wide.0..=self.mouth.0, narrow), lerp(self.wide.1..=self.mouth.1, narrow));
        let across = if self.sideways { p.y } else { p.x };
        let across = from + (across - self.wide.0) / (self.wide.1 - self.wide.0).max(1.0) * (to - from);
        let along = self.edge + along * self.sign;
        if self.sideways { pos2(along, across) } else { pos2(across, along) }
    }

    /// Split into pieces short enough to bend. Every edge is halved by the same rule,
    /// so neighbouring triangles still meet.
    fn add(&self, mesh: &mut Mesh, corners: [Vertex; 3], gone: f32) {
        let mut todo = vec![corners];
        while let Some([a, b, c]) = todo.pop() {
            let span = |p: Vertex, q: Vertex| (self.along(p.pos) - self.along(q.pos)).abs();
            let (ab, bc, ca) = (span(a, b), span(b, c), span(c, a));
            let most = ab.max(bc).max(ca);
            if most <= PIECE || !most.is_finite() {
                let first = mesh.vertices.len() as u32;
                mesh.vertices.extend([a, b, c].map(|v| Vertex { pos: self.place(v.pos, gone), ..v }));
                mesh.indices.extend([first, first + 1, first + 2]);
            } else if most == ab {
                let m = between(a, b, 0.5);
                todo.extend([[a, m, c], [m, b, c]]);
            } else if most == bc {
                let m = between(b, c, 0.5);
                todo.extend([[a, b, m], [a, m, c]]);
            } else {
                let m = between(c, a, 0.5);
                todo.extend([[a, b, m], [m, b, c]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_start_at_the_button_and_end_in_place() {
        let button = Rect::from_min_max(pos2(200.0, 100.0), pos2(240.0, 130.0));
        for popup in [[(100.0, 136.0), (300.0, 500.0)], [(100.0, 0.0), (300.0, 94.0)], [(0.0, 20.0), (194.0, 220.0)], [(246.0, 20.0), (400.0, 220.0)]] {
            let popup = Rect::from_min_max(popup[0].into(), popup[1].into());
            let f = Funnel::new(popup, button);
            for p in [popup.min, popup.max, popup.center(), popup.right_top()] {
                assert!(f.place(p, 0.0).distance(p) < 0.01, "{popup:?}");
                assert!(button.expand(0.5).contains(f.place(p, 1.0)), "{popup:?}");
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
