//! Old cards are torn out of their slot, crumpled and thrown away.
//!
//! A card is a grid of small patches. Each corner of the grid moves from its place on
//! the flat sheet to its place in a crumpled ball, and the ball falls and bounces.

use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Color32, Id, LayerId, Mesh, Order, Painter, Pos2, Rect, Shape, TextureHandle, TextureId, Vec2,
    epaint::{ClippedShape, Primitive, Vertex, WHITE_UV},
    layers::ShapeIdx,
    pos2, vec2,
};

use crate::genie::clip;
use crate::motion::Motion;
use crate::theme::{shade, sheet};

/// Seconds until the tear has run across.
const TEAR: f32 = 0.20;
const CRUMPLE_FROM: f32 = 0.15;
const CRUMPLE_FOR: f32 = 0.30;
const THROWN_AT: f32 = 0.27;
const GRAVITY: f32 = 2500.0;
const PATCH: f32 = 20.0;
/// Skipping through a list would otherwise bury it.
const MOST: usize = 4;

#[derive(Default)]
pub struct Litter {
    last: Option<Card>,
    balls: Vec<Ball>,
    count: u32,
}

/// The card on show, as last drawn.
struct Card {
    path: PathBuf,
    shapes: Vec<ClippedShape>,
    rect: Rect,
    /// What the panel shows. Short windows cut the card off.
    view: Rect,
    /// Held on to, or the picture would be gone before the paper is.
    cover: Option<TextureHandle>,
    out: f32,
    fresh: bool,
}

type Point = [f32; 3];

struct Ball {
    size: [usize; 2],
    /// What is printed on each patch, with positions as parts of the patch.
    patches: Vec<Vec<(TextureId, Mesh)>>,
    _cover: Option<TextureHandle>,
    rect: Rect,
    /// Where it is still behind the edges of the panel, until it has come clear of them.
    behind: Option<Rect>,
    /// Corners in the crumpled ball, around its middle.
    folded: Vec<Point>,
    chance: Vec<f32>,
    radius: f32,
    time: f32,
    at: Pos2,
    speed: Vec2,
    turn: f32,
    spin: f32,
    bounces: u32,
}

impl Litter {
    /// Remember the card just drawn, throwing away the one it replaces.
    #[allow(clippy::too_many_arguments)]
    pub fn keep(&mut self, p: &Painter, from: ShapeIdx, path: &Path, rect: Rect, view: Rect, cover: Option<TextureHandle>, out: f32) {
        if self.last.as_ref().is_some_and(|c| c.path != path) {
            self.toss(p.ctx());
        }
        let shapes = p.ctx().graphics(|g| g.get(p.layer_id()).map(|l| l.all_entries().skip(from.0).cloned().collect())).unwrap_or_default();
        self.last = Some(Card { path: path.into(), shapes, rect, view, cover, out, fresh: true });
    }

    fn toss(&mut self, ctx: &egui::Context) {
        // One that had barely come out, or is scrolled away, is not worth tearing.
        if let Some(card) = self.last.take()
            && card.out > 0.6
            && card.rect.intersect(card.view).height() > 12.0
            && self.balls.len() < MOST
        {
            self.count += 1;
            self.balls.push(Ball::new(ctx, card, self.count));
        }
    }

    /// After everything else. `whole` once all of this frame is laid out: while the look
    /// changes there are two layouts, and only the one in metal has the card. `papery` if
    /// the look is, or was until now, one with cards at all.
    pub fn tend(&mut self, ctx: &egui::Context, m: &Motion, whole: bool, papery: bool) {
        if m.reduced {
            *self = Self::default();
            return;
        }
        if !papery {
            self.last = None;
        }
        if whole && self.last.as_mut().is_some_and(|c| !std::mem::take(&mut c.fresh)) {
            self.toss(ctx);
        }
        if self.balls.is_empty() {
            return;
        }
        let window = ctx.content_rect();
        let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("litter")));
        self.balls.retain_mut(|b| {
            b.fall(m.dt(), window);
            let room = b.room(window);
            b.draw(&p.with_clip_rect(room));
            b.at.y - 3.0 * b.radius < window.bottom()
        });
        ctx.request_repaint();
    }
}

/// A steady stand-in for chance, from 0 to 1.
fn chance(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) & 0xFFFF) as f32 / 65535.0
}

/// Back and forth between -1 and 1, as a folded sheet runs.
fn fold(x: f32) -> f32 {
    4.0 * (x - (x + 0.5).floor()).abs() - 1.0
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Ball {
    fn new(ctx: &egui::Context, card: Card, seed: u32) -> Self {
        let rect = card.rect;
        let size = [(rect.width() / PATCH).ceil().max(2.0) as usize, (rect.height() / PATCH).ceil().max(2.0) as usize];
        let step = vec2(rect.width() / size[0] as f32, rect.height() / size[1] as f32);
        let mut patches: Vec<Vec<(TextureId, Mesh)>> = vec![Vec::new(); size[0] * size[1]];
        // The panel may have been scrolled, but the whole card comes off.
        let shapes = card.shapes.into_iter().map(|s| ClippedShape { clip_rect: rect, ..s }).collect();
        for part in ctx.tessellate(shapes, ctx.pixels_per_point()) {
            let Primitive::Mesh(mesh) = part.primitive else { continue };
            // The paper's grain is a texture of its own, and not missed at this speed.
            if mesh.texture_id != TextureId::default() && Some(mesh.texture_id) != card.cover.as_ref().map(|t| t.id()) {
                continue;
            }
            for t in mesh.indices.as_chunks::<3>().0 {
                let corners = t.map(|i| mesh.vertices[i as usize]);
                let bounds = Rect::from_points(&corners.map(|v| v.pos)).intersect(rect);
                if !(bounds.width() >= 0.0 && bounds.height() >= 0.0) {
                    continue;
                }
                let cell = |p: Pos2| [((p.x - rect.left()) / step.x) as usize, ((p.y - rect.top()) / step.y) as usize];
                let (a, b) = (cell(bounds.min), cell(bounds.max));
                for y in a[1]..=b[1].min(size[1] - 1) {
                    for x in a[0]..=b[0].min(size[0] - 1) {
                        let patch = Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * step, step);
                        let kept = clip(&corners, patch);
                        if kept.len() < 3 {
                            continue;
                        }
                        let on = &mut patches[y * size[0] + x];
                        if on.last().is_none_or(|l| l.0 != mesh.texture_id) {
                            on.push((mesh.texture_id, Mesh::with_texture(mesh.texture_id)));
                        }
                        let Some((_, out)) = on.last_mut() else { continue };
                        let first = out.vertices.len() as u32;
                        out.vertices.extend(kept.iter().map(|v| Vertex { pos: ((v.pos - patch.min) / step).to_pos2(), ..*v }));
                        out.indices.extend((2..kept.len() as u32).flat_map(|i| [first, first + i - 1, first + i]));
                    }
                }
            }
        }
        let radius = (rect.width() * rect.height()).sqrt() * 0.14;
        let corners = (size[0] + 1) * (size[1] + 1);
        let chances: Vec<f32> = (0..corners as u32).map(|i| chance(seed, i)).collect();
        let folded = (0..corners)
            .map(|i| {
                let (u, v) = ((i % (size[0] + 1)) as f32 / size[0] as f32, (i / (size[0] + 1)) as f32 / size[1] as f32);
                let r = |k: u32| chance(seed ^ 0x5A5A, i as u32 * 3 + k) - 0.5;
                // Folded along slanted creases, with every corner knocked about.
                let d = [fold(u * 1.7 + v * 0.45) + r(0), fold(v * 1.4 - u * 0.5 + 0.2) + r(1), fold(u * 1.1 + v * 1.3 + 0.6) + r(2)];
                let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(0.05);
                let to = radius * (0.62 + 0.38 * chances[i]) * length.min(1.0).sqrt() / length;
                d.map(|x| x * to)
            })
            .collect();
        let throw = chance(seed, 9001);
        let at = rect.center() + vec2(-6.0, 26.0);
        // From below the edge it takes a harder throw to get out.
        let rise = (at.y + 2.2 * radius - card.view.bottom()).max(0.0);
        let up = (780.0 + 160.0 * (1.0 - throw)).max((2.0 * GRAVITY * rise).sqrt());
        Self {
            size,
            patches,
            _cover: card.cover,
            rect,
            behind: Some(card.view),
            folded,
            chance: chances,
            radius,
            time: 0.0,
            at,
            speed: vec2(-330.0 - 220.0 * throw, -up),
            turn: 0.0,
            spin: -7.0 - 5.0 * throw,
            bounces: 0,
        }
    }

    /// What of the window it is drawn in. The edge that cut the card off still does when
    /// it is torn, until the ball has passed it and is in front of everything.
    fn room(&mut self, window: Rect) -> Rect {
        if let Some(view) = self.behind {
            // With its shadow.
            let clear = Rect::from_min_max(pos2(self.at.x, self.at.y - self.radius), pos2(self.at.x, self.at.y + self.radius * 1.25 + 9.0));
            let all = if self.time < CRUMPLE_FROM + CRUMPLE_FOR { self.rect.union(clear) } else { clear };
            if all.top() >= view.top() && all.bottom() <= view.bottom() || self.time > 1.2 {
                self.behind = None;
            }
        }
        self.behind.map_or(window, |v| Rect::from_x_y_ranges(window.x_range(), v.y_range()))
    }

    fn fall(&mut self, dt: f32, window: Rect) {
        self.time += dt;
        if self.time < THROWN_AT {
            return;
        }
        self.speed.y += GRAVITY * dt;
        self.at += self.speed * dt;
        self.turn += self.spin * dt;
        let floor = window.bottom() - self.radius * 0.8;
        if self.at.y > floor && self.speed.y > 0.0 && self.bounces < 2 {
            self.at.y = floor;
            self.bounces += 1;
            // Paper is a poor ball: most of the speed goes into the crumple.
            self.speed = vec2(self.speed.x * 0.62, -self.speed.y * 0.40);
            self.spin *= 0.6;
        }
        if self.at.x < window.left() + self.radius && self.speed.x < 0.0 {
            self.speed.x *= -0.5;
            self.spin *= -0.6;
        }
    }

    /// Where a corner of the grid is now.
    fn corner(&self, i: usize) -> Point {
        let across = self.size[0] + 1;
        let (u, v) = ((i % across) as f32 / self.size[0] as f32, (i / across) as f32 / self.size[1] as f32);
        let mut flat = self.rect.min + vec2(u, v) * self.rect.size();
        let odd = self.chance[i];
        // The tear runs from right to left. What is loose hangs from what still holds.
        let torn = 1.0 - (self.time / TEAR).min(1.0);
        let loose = (u - torn).max(0.0);
        let tilt = loose * 0.34;
        if i < across && u > torn {
            // A ragged edge.
            flat.y += 1.0 + 6.0 * odd;
        }
        let hinge = pos2(self.rect.left() + torn * self.rect.width(), self.rect.top());
        if loose > 0.0 {
            flat = hinge + vec2(-tilt.sin(), tilt.cos()) * (flat.y - hinge.y) + Vec2::angled(tilt) * (flat.x - hinge.x);
            flat += vec2(-6.0, 26.0) * ease(self.time / THROWN_AT);
        }
        let lift = 14.0 * loose * (v * 5.0 + self.time * 22.0).sin();

        let from = CRUMPLE_FROM + 0.09 * odd;
        let into = ease((self.time - from) / (CRUMPLE_FOR - 0.09));
        if into == 0.0 {
            return [flat.x, flat.y, lift];
        }
        let [x, y, z] = self.folded[i];
        // It turns end over end while spinning, so every side comes by.
        let (s, c) = (self.turn * 0.7).sin_cos();
        let (y, z) = (y * c - z * s, y * s + z * c);
        let (s, c) = self.turn.sin_cos();
        let (x, y) = (x * c - y * s, x * s + y * c);
        let mixed = |a: f32, b: f32| a + (b - a) * into;
        [mixed(flat.x, self.at.x + x), mixed(flat.y, self.at.y + y), mixed(lift, z)]
    }

    fn draw(&self, p: &Painter) {
        let across = self.size[0] + 1;
        let corners: Vec<Point> = (0..self.folded.len()).map(|i| self.corner(i)).collect();
        let crumpled = ease((self.time - CRUMPLE_FROM) / CRUMPLE_FOR);
        let mut order: Vec<(f32, usize, [Point; 4])> = (0..self.patches.len())
            .map(|i| {
                let at = i / self.size[0] * across + i % self.size[0];
                let c = [corners[at], corners[at + 1], corners[at + across], corners[at + across + 1]];
                (c.iter().map(|c| c[2]).sum(), i, c)
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));

        let shadow = self.at + vec2(4.0, 9.0);
        if crumpled > 0.0 {
            soft_spot(p, shadow, self.radius * 1.25, crumpled);
        }
        let paper = sheet();
        let mut run = Mesh::default();
        for (_, i, c) in order {
            // Light from the upper left, by which way the patch faces.
            let (a, b) = ([0, 1, 2].map(|k| c[3][k] - c[0][k]), [0, 1, 2].map(|k| c[2][k] - c[1][k]));
            let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(0.001);
            let front = n[2] >= 0.0;
            let way = if front { 1.0 } else { -1.0 } / length;
            let lit = ((-0.42 * n[0] - 0.62 * n[1] + 0.66 * n[2]) * way).clamp(-0.3, 1.0);
            let bright = 1.0 + (0.60 + 0.42 * lit.max(0.0) + 0.1 * lit.min(0.0) - 1.0) * crumpled.max(0.25);
            let place = |t: Pos2| {
                let along = |k: usize| {
                    let top = c[0][k] + (c[1][k] - c[0][k]) * t.x;
                    top + (c[2][k] + (c[3][k] - c[2][k]) * t.x - top) * t.y
                };
                pos2(along(0), along(1))
            };
            let mut patch = |texture: TextureId, mesh: &Mesh| {
                if run.texture_id != texture {
                    let done = std::mem::replace(&mut run, Mesh::with_texture(texture));
                    if !done.is_empty() {
                        p.add(Shape::mesh(done));
                    }
                }
                let first = run.vertices.len() as u32;
                run.vertices.extend(mesh.vertices.iter().map(|v| Vertex { pos: place(v.pos), uv: v.uv, color: dim(v.color, bright) }));
                run.indices.extend(mesh.indices.iter().map(|i| i + first));
            };
            // Paper under the print, a touch larger once folded so no gaps show at the creases.
            let mut under = Mesh::default();
            let color = if front { paper } else { shade(paper, -0.07) };
            let (a, b) = (-0.02 * crumpled, 1.0 + 0.02 * crumpled);
            for (x, y) in [(a, a), (b, a), (a, b), (b, b)] {
                under.vertices.push(Vertex { pos: pos2(x, y), uv: WHITE_UV, color });
            }
            under.indices = vec![0, 1, 2, 2, 1, 3];
            patch(TextureId::default(), &under);
            if front {
                self.patches[i].iter().for_each(|(t, m)| patch(*t, m));
            }
        }
        if !run.is_empty() {
            p.add(Shape::mesh(run));
        }
    }
}

fn dim(c: Color32, by: f32) -> Color32 {
    let f = |x: u8| (x as f32 * by).min(c.a() as f32) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

fn soft_spot(p: &Painter, c: Pos2, r: f32, strength: f32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, Color32::from_black_alpha((120.0 * strength) as u8));
    for i in 0..=24u32 {
        let a = i as f32 / 24.0 * TAU;
        m.colored_vertex(c + r * vec2(a.cos(), a.sin()), Color32::TRANSPARENT);
        if i > 0 {
            m.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(m));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ball() -> Ball {
        let rect = Rect::from_min_size(pos2(900.0, 500.0), vec2(290.0, 150.0));
        let ctx = egui::Context::default();
        // Fonts load with the first frame.
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        Ball::new(&ctx, Card { path: PathBuf::new(), shapes: Vec::new(), rect, view: Rect::EVERYTHING, cover: None, out: 1.0, fresh: false }, 1)
    }

    #[test]
    fn a_torn_card_starts_in_place_and_ends_in_a_ball() {
        let mut b = ball();
        for i in 0..b.folded.len() {
            let [x, y, _] = b.corner(i);
            assert!(b.rect.expand(0.1).contains(pos2(x, y)));
        }
        b.time = 1.0;
        for i in 0..b.folded.len() {
            let [x, y, _] = b.corner(i);
            assert!(pos2(x, y).distance(b.at) <= b.radius * 1.01);
        }
    }

    #[test]
    fn a_change_of_look_leaves_the_card_alone() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let m = Motion::default();
        let mut litter = Litter::default();
        let lay = |litter: &mut Litter| {
            let rect = Rect::from_min_size(pos2(900.0, 500.0), vec2(290.0, 150.0));
            litter.last = Some(Card { path: "a".into(), shapes: Vec::new(), rect, view: Rect::EVERYTHING, cover: None, out: 1.0, fresh: true });
        };
        // Metal first, then black, as when it burns; then the other way round.
        for _ in 0..3 {
            lay(&mut litter);
            litter.tend(&ctx, &m, false, true);
            litter.tend(&ctx, &m, true, true);
        }
        for _ in 0..3 {
            litter.tend(&ctx, &m, false, true);
            lay(&mut litter);
            litter.tend(&ctx, &m, true, true);
        }
        assert!(litter.balls.is_empty() && litter.last.is_some());
        // All black: the card is gone without a fuss.
        litter.tend(&ctx, &m, true, false);
        assert!(litter.balls.is_empty() && litter.last.is_none());
        lay(&mut litter);
        litter.tend(&ctx, &m, true, true);
        litter.tend(&ctx, &m, true, true);
        assert_eq!(litter.balls.len(), 1);
    }

    #[test]
    fn a_card_cut_off_by_the_window_stays_cut_until_it_is_clear() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1240.0, 620.0));
        let view = Rect::from_min_max(pos2(900.0, 130.0), pos2(1200.0, 608.0));
        for top in [400.0, 480.0, 560.0, 590.0] {
            let rect = Rect::from_min_size(pos2(900.0, top), vec2(290.0, 190.0));
            let mut b = Ball::new(&ctx, Card { path: PathBuf::new(), shapes: Vec::new(), rect, view, cover: None, out: 1.0, fresh: false }, 1);
            let mut freed = None;
            for _ in 0..240 {
                b.fall(1.0 / 60.0, window);
                let low = (0..b.folded.len()).map(|i| b.corner(i)[1]).fold(f32::MIN, f32::max);
                if b.room(window) != window {
                    assert!(freed.is_none());
                    assert_eq!(b.room(window).bottom(), view.bottom());
                } else if freed.is_none() {
                    assert!(low <= view.bottom(), "{top}: {low} at {}", b.time);
                    freed = Some(b.time);
                }
            }
            assert!(freed.is_some_and(|t| t < 1.0), "{top}: {freed:?}");
            assert!(b.at.y - 3.0 * b.radius > window.bottom());
        }
    }

    #[test]
    fn it_always_leaves_the_window() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1240.0, 800.0));
        let mut b = ball();
        let gone = (0..300).position(|_| {
            b.fall(1.0 / 60.0, window);
            b.at.y - 3.0 * b.radius > window.bottom()
        });
        assert!(gone.is_some_and(|n| n < 240), "{gone:?}");
        assert_eq!(b.bounces, 2);
    }
}
