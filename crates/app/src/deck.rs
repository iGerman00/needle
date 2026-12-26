//! The moving parts: a turntable, a tape counter and slide switches.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, TextureId, Ui,
    WidgetInfo, epaint::Vertex, pos2, vec2,
};

use crate::motion::{FLYING, Feel, Motion, QUICK};
use crate::theme::*;

/// Turns a second at 33⅓ rpm, in radians.
const SPEED: f32 = 100.0 / 3.0 / 60.0 * TAU;

/// What is on the turntable.
pub struct Record {
    /// 0..=1 through the side, or none with the arm on its rest.
    pub part: Option<f32>,
    pub spinning: bool,
    pub label: Color32,
    /// A picture pressed into the disc, and how far it has faded in.
    pub picture: Option<(TextureId, f32)>,
}

/// Keeps its angle between frames, so a stopped record stays where it stopped.
#[derive(Default)]
pub struct Turntable {
    angle: f32,
}

impl Turntable {
    /// The arm reaches about a third of `r` beyond the disc on the right.
    pub fn draw(&mut self, p: &Painter, m: &mut Motion, id: &str, c: Pos2, r: f32, record: &Record) {
        // The platter is heavy: it takes a moment to get going and to stop.
        let speed = m.to((id, "platter"), if record.spinning && !m.reduced { SPEED } else { 0.0 }, Feel(7.0, 1.0));
        self.angle = (self.angle + speed * m.dt()).rem_euclid(TAU);
        if flat() {
            // No record: the cover if there is one, or a dot in the key's colour.
            let square = Rect::from_center_size(c, egui::Vec2::splat(r * 1.9));
            match record.picture {
                Some((texture, shown)) => {
                    p.image(texture, square, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(shown));
                }
                None => {
                    p.rect_filled(square, 4, cap_face());
                    p.circle_filled(c, r * 0.16, if record.part.is_some() { record.label } else { FAINT });
                }
            }
            return;
        }
        let label = m.to((id, "label"), record.part.is_some() as u8 as f32, QUICK).clamp(0.0, 1.0);

        p.add(egui::Shadow { offset: [0, 3], blur: 9, spread: 0, color: dark(130) }.as_shape(Rect::from_center_size(c, egui::Vec2::splat(r * 1.9)), CornerRadius::same(r.min(250.0) as u8)));
        p.circle_filled(c, r + 2.0, Color32::from_rgb(0x83, 0x87, 0x86));
        p.circle_stroke(c, r + 1.5, Stroke::new(1.0, light(70)));
        p.circle_filled(c, r, Color32::from_rgb(0x12, 0x13, 0x14));
        if let Some((texture, shown)) = record.picture {
            disc(p, texture, c, r * 0.97, self.angle, Color32::WHITE.gamma_multiply(shown));
        }
        let rings = (r / 4.0) as i32;
        for i in 0..rings {
            let at = r * (0.42 + 0.54 * i as f32 / rings as f32);
            p.circle_stroke(c, at, Stroke::new(0.6, if record.picture.is_some() { dark(60) } else { light(if i % 3 == 0 { 30 } else { 15 }) }));
        }
        // Light glances off the grooves in two wedges that stay put while it turns.
        for (turn, strength) in [(-0.9, 80.0), (-0.9 + PI, 46.0)] {
            wedge(p, c, r * 0.97, turn, 0.42, strength);
        }
        // A scuff and the label's print show that it moves.
        let d = |a: f32| vec2((self.angle + a).cos(), (self.angle + a).sin());
        p.line_segment([c + d(0.0) * r * 0.62, c + d(0.05) * r * 0.86], Stroke::new(1.0, light(52)));
        if record.picture.is_none() {
            let face = mix(shade(record.label, -0.28), record.label, label);
            p.circle_filled(c, r * 0.37, face);
            p.circle_stroke(c, r * 0.36, Stroke::new(0.8, shade(face, -0.3)));
            p.line_segment([c + d(2.2) * r * 0.27, c + d(2.2 + 1.2) * r * 0.27], Stroke::new((r * 0.05).max(1.2), INK.gamma_multiply(0.75)));
            p.circle_filled(c + d(-0.6) * r * 0.22, (r * 0.05).max(1.2), INK.gamma_multiply(0.75));
        }
        p.circle_filled(c, (r * 0.055).max(1.6), Color32::from_rgb(0xD9, 0xDA, 0xD6));

        // The arm: resting beside the disc, or in the groove that is playing.
        let groove = m.to((id, "arm"), record.part.map_or(1.24, |x| 0.93 - 0.47 * x.clamp(0.0, 1.0)), Feel(13.0, 0.9)) * r;
        let pivot = c + vec2(1.05, -0.85) * r;
        let (far, reach) = ((c - pivot).length(), 1.25 * r);
        let bend = ((far * far + reach * reach - groove * groove) / (2.0 * far * reach)).clamp(-1.0, 1.0).acos();
        let along = egui::Vec2::angled((c - pivot).angle() - bend);
        let tip = pivot + along * reach;
        let side = along.rot90();
        let head = tip - along * r * 0.2;
        let width = (r * 0.055).max(1.6);
        let fall = vec2(1.0, 2.5);
        p.line_segment([pivot + fall, tip + fall], Stroke::new(width * 1.3, dark(90)));
        p.line_segment([pivot - along * r * 0.2, head], Stroke::new(width, Color32::from_rgb(0xC9, 0xCB, 0xC7)));
        p.line_segment([pivot, head], Stroke::new(width * 0.35, light(150)));
        p.add(Shape::convex_polygon([(head, 1.3), (tip, 1.0), (tip, -1.0), (head, -1.3)].map(|(at, w)| at + side * w * width).to_vec(), INK, Stroke::new(0.8, light(60))));
        p.circle_filled(pivot + vec2(0.0, 1.0), r * 0.15, dark(120));
        p.circle_filled(pivot, r * 0.14, Color32::from_rgb(0x9A, 0x9D, 0x9B));
        p.circle_filled(pivot, r * 0.07, Color32::from_rgb(0x3A, 0x3D, 0x3E));
    }
}

/// The middle of a square picture, turned and cut round.
fn disc(p: &Painter, texture: TextureId, c: Pos2, r: f32, angle: f32, color: Color32) {
    // Only the picture turns. Were the outline to turn with it, its corners would
    // shimmer against the pixels.
    const SIDES: u32 = 96;
    let mut m = Mesh::with_texture(texture);
    m.vertices.push(Vertex { pos: c, uv: pos2(0.5, 0.5), color });
    for i in 0..=SIDES {
        let a = i as f32 / SIDES as f32 * TAU;
        let uv = pos2(0.5 + 0.5 * (a - angle).cos(), 0.5 + 0.5 * (a - angle).sin());
        let out = vec2(a.cos(), a.sin());
        m.vertices.push(Vertex { pos: c + (r - 0.5) * out, uv, color });
        m.vertices.push(Vertex { pos: c + (r + 0.5) * out, uv, color: Color32::TRANSPARENT });
        if i > 0 {
            let n = 2 * i + 1;
            m.add_triangle(0, n - 2, n);
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(Shape::mesh(m));
}

fn wedge(p: &Painter, c: Pos2, r: f32, middle: f32, half: f32, strength: f32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, light(0));
    for i in 0..=12u32 {
        let t = i as f32 / 6.0 - 1.0;
        let a = middle + t * half;
        m.colored_vertex(c + r * vec2(a.cos(), a.sin()), light((strength * (1.0 - t * t)) as u8));
        if i > 0 {
            m.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(m));
}

/// A tape counter: number wheels behind a window, each rolling to its digit. The
/// last wheel, in red, is the tenths. Blank without a value. `right` is the
/// middle of the right edge.
pub fn counter(p: &Painter, m: &mut Motion, surface: &Surface, right: Pos2, value: Option<f32>) -> Rect {
    let wheel = vec2(21.0, 34.0);
    let window = Rect::from_min_size(right - vec2(wheel.x * 4.0 + 13.0, wheel.y / 2.0 + 3.0), vec2(wheel.x * 4.0 + 13.0, wheel.y + 6.0));
    if flat() {
        let text = value.map_or("–".into(), |v| format!("{v:.1}"));
        p.text(pos2(window.right(), window.center().y), Align2::RIGHT_CENTER, text, legend(34.0), LEGEND);
        return window;
    }
    surface.well(p, window, 4);
    let tenths = value.map(|v| (v * 10.0).round() as u32);
    for i in 0..4u32 {
        let digit = tenths.map(|t| t / 10u32.pow(3 - i) % 10).filter(|d| i > 0 || *d > 0);
        // A blank sits before the nought, so digits roll in from nothing.
        let at = m.to(("counter", i), digit.map_or(-1.0, |d| d as f32), Feel(FLYING.0 - i as f32, 0.74));
        let r = Rect::from_min_size(window.min + vec2(3.0 + i as f32 * (wheel.x + 0.7) + if i == 3 { 5.0 } else { 0.0 }, 3.0), wheel);
        let red = i == 3;
        let face = if red { shade(RED, -0.12) } else { Color32::from_rgb(0x1A, 0x1B, 0x1C) };
        p.rect_filled(r, 2, face);
        let clip = p.with_clip_rect(r.intersect(p.clip_rect()));
        for d in at.floor() as i32..=at.ceil() as i32 {
            if (0..=9).contains(&d) {
                let y = r.center().y + (d as f32 - at) * wheel.y * 0.86;
                clip.text(pos2(r.center().x, y), Align2::CENTER_CENTER, d.to_string(), legend(27.0), LEGEND);
            }
        }
        // Round, and lit from above.
        let half = r.height() / 2.0;
        gradient(&clip, Rect::from_min_size(r.min, vec2(r.width(), half)), dark(170), light(20));
        gradient(&clip, Rect::from_min_size(r.min + vec2(0.0, half), vec2(r.width(), half)), light(8), dark(190));
        if red && value.is_some() {
            p.circle_filled(pos2(r.left() - 3.2, r.bottom() - 7.0), 1.6, LEGEND);
        }
    }
    window
}

/// A slide switch with its state printed underneath, for settings.
pub fn switch(ui: &mut Ui, m: &mut Motion, width: f32, on: &mut bool, text: impl AsRef<str>) -> Response {
    let text = text.as_ref();
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, 27.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, text));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let x = m.to((r.id, "switch"), *on as u8 as f32, Feel(24.0, 0.82)).clamp(0.0, 1.0);
    let down = m.to((r.id, "down"), r.is_pointer_button_down_on() as u8 as f32, QUICK).clamp(0.0, 1.0);
    // Its parts lie on top of each other and would show through if each were faded, so a
    // greyed out one is drawn whole and then covered with some of the popup's own color.
    let mut whole = ui.painter().clone();
    let faded = if ui.is_enabled() { 1.0 } else { ui.visuals().disabled_alpha() };
    whole.set_opacity(whole.opacity() / faded);
    let p = &whole;
    let cover = |track: Rect| {
        if faded < 1.0 {
            p.rect_filled(track.expand(3.0), 0, ui.visuals().window_fill.gamma_multiply(1.0 - faded));
        }
    };
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, body(13.5), LEGEND);
    if flat() {
        let track = Rect::from_center_size(pos2(rect.right() - 21.0, rect.center().y), vec2(40.0, 22.0));
        let hover = m.to((r.id, "hover"), r.hovered() as u8 as f32, QUICK).clamp(0.0, 1.0);
        let off = mix(Color32::from_rgb(0x2C, 0x2C, 0x2C), Color32::from_rgb(0x3A, 0x3A, 0x3A), hover);
        p.rect_filled(track, CornerRadius::same(11), mix(off, LAMP, x));
        // The grip gives a little under the finger, towards where it is going.
        let long = 16.0 + 4.0 * down;
        let left = egui::lerp(track.left() + 3.0..=track.right() - 3.0 - long, x);
        let grip = Rect::from_min_size(pos2(left, track.top() + 3.0), vec2(long, 16.0));
        p.rect_filled(grip, CornerRadius::same(8), mix(Color32::from_rgb(0xB4, 0xB4, 0xB4), Color32::WHITE, x));
        if r.has_focus() {
            p.rect_stroke(track.expand(2.5), CornerRadius::same(13), Stroke::new(1.5, LAMP), StrokeKind::Outside);
        }
        cover(track);
        return r.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let track = Rect::from_center_size(pos2(rect.right() - 27.0, rect.center().y), vec2(52.0, 21.0));
    let round = CornerRadius::same(10);
    p.rect_filled(track.translate(vec2(0.0, 1.0)), round, light(34));
    p.rect_filled(track, round, well());
    let grip = egui::lerp(track.left() + 10.5..=track.right() - 10.5, x);
    // The lit half is drawn whole and uncovered by the grip as it slides.
    let lit = p.with_clip_rect(Rect::from_min_max(track.min, pos2(grip, track.max.y)).intersect(p.clip_rect()));
    lit.rect_filled(track, round, LAMP);
    lit.rect_filled(Rect::from_min_max(track.min, pos2(track.max.x, track.center().y)), round, dark(26));
    lit.text(pos2(grip - 23.0, track.center().y), Align2::CENTER_CENTER, "On", legend(12.5), INK);
    let off = p.with_clip_rect(Rect::from_min_max(pos2(grip, track.min.y), track.max).intersect(p.clip_rect()));
    off.text(pos2(grip + 23.0, track.center().y), Align2::CENTER_CENTER, "Off", legend(12.5), FAINT);
    p.rect_stroke(track, round, Stroke::new(1.0, dark(120)), StrokeKind::Inside);
    let c = pos2(grip, track.center().y);
    p.circle_filled(c + vec2(0.0, 1.6), 10.8, dark(120));
    p.circle_filled(c, 10.5, shade(cap_face(), 0.1));
    dome(p, c, 9.6, shade(LEGEND, -0.08 - 0.16 * down), shade(LEGEND, -0.36 - 0.1 * down));
    if r.has_focus() {
        p.rect_stroke(track.expand(2.5), CornerRadius::same(12), Stroke::new(1.5, LAMP), StrokeKind::Outside);
    }
    cover(track);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A turned metal cap, lighter at the top.
fn dome(p: &Painter, c: Pos2, r: f32, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, mix(top, bottom, 0.5));
    for i in 0..=32u32 {
        let a = i as f32 / 32.0 * TAU;
        m.colored_vertex(c + r * vec2(a.cos(), a.sin()), mix(top, bottom, 0.5 + 0.5 * a.sin()));
        if i > 0 {
            m.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(m));
}
