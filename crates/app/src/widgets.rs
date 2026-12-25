//! Hand-drawn controls: lamp buttons, knob caps, faders and the meter.

use std::f32::consts::PI;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, Role, pos2, vec2,
};

use crate::motion::{FLYING, Motion, NEEDLE, QUICK};
use crate::theme::*;

/// Hover text that gives way to a smaller control on top. Left alone, the hover text
/// of the larger one stays for as long as the pointer is anywhere inside it, and
/// nothing else in the window may show its own meanwhile.
pub trait Tip {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self;
}

impl Tip for Response {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self {
        if self.hovered() || !self.enabled() {
            return self.on_hover_text(text);
        }
        if self.is_tooltip_open() {
            // The control on top gets its turn in the next frame, even if the pointer rests.
            self.ctx.request_repaint();
        }
        self
    }
}

fn ring(p: &Painter, r: &Response, rect: Rect, radius: u8) {
    if r.has_focus() {
        p.rect_stroke(rect.expand(2.0), CornerRadius::same(radius + 2), Stroke::new(1.5, LAMP), StrokeKind::Outside);
    }
}

/// Push button with a backlit cap. The cap sinks when pressed and glows when on.
pub fn lamp_button(ui: &mut Ui, m: &mut Motion, size: Vec2, text: &str, on: bool, color: Color32) -> Response {
    let enabled = ui.is_enabled();
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, text));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let lit = m.to((r.id, "lit"), on as u8 as f32, QUICK).clamp(0.0, 1.0);
    let hover = m.to((r.id, "hover"), (r.hovered() && enabled) as u8 as f32, QUICK).clamp(0.0, 1.0);
    let down = m.to((r.id, "down"), r.is_pointer_button_down_on() as u8 as f32, QUICK).clamp(0.0, 1.0);
    let p = ui.painter();
    if lit > 0.01 && !flat() {
        p.add(egui::Shadow { offset: [0, 0], blur: 11, spread: 0, color: color.gamma_multiply(0.30 * lit) }.as_shape(rect, CornerRadius::same(4)));
    }
    cap(p, rect, down, mix(shade(cap_face(), 0.07 * hover), color, lit * 0.93));
    ring(p, &r, rect, 4);
    let ink = if enabled { mix(LEGEND, INK, lit) } else { FAINT };
    p.text(rect.center() + vec2(0.0, down * 1.2), Align2::CENTER_CENTER, text, legend(13.0), ink);
    r
}

fn cap(p: &Painter, rect: Rect, down: f32, face: Color32) {
    let r = CornerRadius::same(4);
    if flat() {
        p.rect_filled(rect, r, shade(face, -0.25 * down));
        return;
    }
    p.rect_filled(rect.expand(1.0), CornerRadius::same(5), dark(95));
    p.rect_filled(rect.translate(vec2(0.0, 1.0 - down)), r, shade(face, -0.45));
    let top = rect.translate(vec2(0.0, down * 1.2 - 0.6));
    p.rect_filled(top, r, face);
    let half = Rect::from_min_max(top.min + vec2(2.0, 1.0), pos2(top.max.x - 2.0, top.center().y));
    // Moulded plastic: the shine ends in a crisp line across the middle.
    gradient(p, half, light((44.0 * (1.0 - down * 0.7)) as u8), light((15.0 * (1.0 - down * 0.7)) as u8));
    let below = Rect::from_min_max(pos2(half.left(), half.bottom()), top.max - vec2(2.0, 1.0));
    gradient(p, below, light(0), light(12));
    p.hline(top.x_range().shrink(3.0), top.top() + 0.8, Stroke::new(1.0, light((46.0 * (1.0 - down)) as u8)));
}

/// Same cap, drawn icon instead of text.
pub fn icon_button(ui: &mut Ui, m: &mut Motion, size: Vec2, name: &str, on: bool, color: Color32, draw: impl Fn(&Painter, Pos2, Color32)) -> Response {
    let r = lamp_button(ui, m, size, "", on, color);
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, name));
    let down = if r.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    draw(ui.painter(), r.rect.center() + vec2(0.0, down), if on { INK } else { LEGEND });
    r.tip(name)
}

pub mod icons {
    use super::*;

    pub fn play(p: &Painter, c: Pos2, ink: Color32) {
        p.add(Shape::convex_polygon(vec![c + vec2(-4.0, -6.0), c + vec2(6.5, 0.0), c + vec2(-4.0, 6.0)], ink, Stroke::NONE));
    }

    /// A block of whole pixels, so that equal ones come out equal wherever they are.
    fn block(c: Pos2, size: Vec2, scale: f32) -> Rect {
        let pixels = (size * scale).round().max(Vec2::splat(1.0));
        let corner = (c.to_vec2() * scale - pixels / 2.0).round();
        Rect::from_min_size((corner / scale).to_pos2(), pixels / scale)
    }

    pub(super) fn pause_bars(c: Pos2, scale: f32) -> [Rect; 2] {
        let left = block(c - vec2(3.2, 0.0), vec2(3.4, 11.0), scale);
        let step = (6.4 * scale).round() / scale;
        [left, left.translate(vec2(step, 0.0))]
    }

    pub fn pause(p: &Painter, c: Pos2, ink: Color32) {
        for bar in pause_bars(c, p.pixels_per_point()) {
            p.rect_filled(bar, 1, ink);
        }
    }

    /// Two arrows chasing each other round a loop, one the other turned half round.
    pub fn repeat(p: &Painter, c: Pos2, ink: Color32) {
        for way in [1.0, -1.0] {
            let at = |x: f32, y: f32| c + way * vec2(x, y);
            let mut line = vec![at(-6.5, 1.2)];
            line.extend((0..=8).map(|i| {
                let a = PI + i as f32 / 8.0 * PI / 2.0;
                at(-3.3 + 3.2 * a.cos(), -0.6 + 3.2 * a.sin())
            }));
            line.push(at(2.6, -3.8));
            p.line(line, Stroke::new(1.7, ink));
            p.add(Shape::convex_polygon(vec![at(2.2, -7.0), at(6.6, -3.8), at(2.2, -0.6)], ink, Stroke::NONE));
        }
    }

    pub fn sliders(p: &Painter, c: Pos2, ink: Color32) {
        for (x, y) in [(-5.0, 2.0), (0.0, -2.5), (5.0, 1.0)] {
            p.vline(c.x + x, c.y - 6.0..=c.y + 6.0, Stroke::new(1.3, ink));
            p.rect_filled(block(c + vec2(x, y), vec2(4.6, 3.2), p.pixels_per_point()), 1, ink);
        }
    }

    /// A screen with a window in it, small or nearly filling it.
    fn screen(p: &Painter, c: Pos2, ink: Color32, window: Rect) {
        p.rect_stroke(Rect::from_center_size(c, vec2(15.0, 12.0)), 2, Stroke::new(1.5, ink), StrokeKind::Inside);
        p.rect_filled(window, 1, ink);
    }

    pub fn grow(p: &Painter, c: Pos2, ink: Color32) {
        screen(p, c, ink, Rect::from_center_size(c, vec2(9.0, 6.0)));
    }

    pub fn shrink(p: &Painter, c: Pos2, ink: Color32) {
        screen(p, c, ink, Rect::from_center_size(c + vec2(2.8, 1.8), vec2(5.0, 4.0)));
    }

    pub fn cross(p: &Painter, c: Pos2, ink: Color32) {
        for d in [vec2(3.5, 3.5), vec2(3.5, -3.5)] {
            p.line_segment([c - d, c + d], Stroke::new(1.4, ink));
        }
    }

    pub fn search(p: &Painter, c: Pos2, ink: Color32) {
        p.circle_stroke(c + vec2(-1.2, -1.2), 4.6, Stroke::new(1.5, ink));
        p.line_segment([c + vec2(2.2, 2.2), c + vec2(6.0, 6.0)], Stroke::new(1.8, ink));
    }
}

/// Angle of an hour on the key wheel, twelve at the top.
pub fn hour_angle(hour: f32) -> f32 {
    hour / 12.0 * 2.0 * PI - PI / 2.0
}

/// Small knob seen from above. `hour` turns the pointer, colour comes from the key.
pub fn knob(p: &Painter, c: Pos2, r: f32, hour: f32, color: Color32) {
    if flat() {
        p.circle_filled(c, r * 0.7, color);
    } else {
        p.circle_filled(c + vec2(0.0, r * 0.14), r * 1.06, dark(110));
        p.circle_filled(c, r, shade(color, -0.42));
        p.circle_filled(c - vec2(0.0, r * 0.05), r * 0.86, color);
    }
    let a = hour_angle(hour);
    let d = vec2(a.cos(), a.sin());
    if !flat() {
        p.line_segment([c + d * r * 0.18, c + d * r * 0.92], Stroke::new((r * 0.2).max(1.6), Color32::WHITE));
    }
}

/// The big knob: skirt, knurling, lit cap.
pub fn big_knob(p: &Painter, c: Pos2, r: f32, hour: f32, color: Color32) {
    if flat() {
        p.circle_filled(c, r * 0.7, color);
        return;
    }
    p.add(egui::Shadow { offset: [0, 6], blur: 16, spread: 0, color: dark(140) }.as_shape(Rect::from_center_size(c, Vec2::splat(r * 1.7)), CornerRadius::same(r as u8)));
    p.circle_filled(c, r, Color32::from_rgb(0x1B, 0x1D, 0x1E));
    let turn = hour_angle(hour);
    for i in 0..36 {
        let a = turn + i as f32 / 36.0 * 2.0 * PI;
        let d = vec2(a.cos(), a.sin());
        // Light falls from above, so ridges facing up are brighter.
        let glow = (0.5 - 0.5 * d.y) * 46.0 + 8.0;
        p.line_segment([c + d * r * 0.86, c + d * r * 0.985], Stroke::new(1.5, light(glow as u8)));
    }
    let cap = r * 0.76;
    p.circle_filled(c + vec2(0.0, 1.5), cap, shade(color, -0.5));
    p.circle_filled(c, cap, color);
    // Shallow dish: darker towards the top, lighter lip at the bottom.
    let mut dish = egui::Mesh::default();
    dish.colored_vertex(c, light(0));
    for i in 0..=40 {
        let a = i as f32 / 40.0 * 2.0 * PI;
        let up = -a.sin();
        dish.colored_vertex(c + cap * 0.98 * vec2(a.cos(), a.sin()), if up > 0.0 { dark((52.0 * up) as u8) } else { light((44.0 * -up) as u8) });
        if i > 0 {
            dish.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(dish));
    let d = vec2(turn.cos(), turn.sin());
    p.line_segment([c + d * r * 0.30, c + d * r * 0.94], Stroke::new(3.6, dark(80)));
    p.line_segment([c + d * r * 0.30, c + d * r * 0.94], Stroke::new(2.6, Color32::WHITE));
}

/// Read-only fader that flies to its value, as console automation does.
#[allow(clippy::too_many_arguments)]
pub fn fader(ui: &mut Ui, m: &mut Motion, id: &str, size: Vec2, value: Option<f32>, name: &str, color: Color32, help: &str) {
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    let v = value.unwrap_or(0.0).clamp(0.0, 1.0);
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name} {:.0}", v * 100.0)));
    let x = m.to(("fader", id), v, FLYING).clamp(-0.02, 1.02);
    let p = ui.painter();
    let track = Rect::from_min_max(pos2(rect.center().x - 2.0, rect.top() + 9.0), pos2(rect.center().x + 2.0, rect.bottom() - 27.0));
    for i in 0..=10 {
        let y = egui::lerp(track.bottom()..=track.top(), i as f32 / 10.0);
        let w = if i % 5 == 0 { 9.0 } else { 6.0 };
        p.hline(track.center().x - w - 3.0..=track.center().x - 5.0, y, Stroke::new(1.0, light(if i % 5 == 0 { 70 } else { 34 })));
        p.hline(track.center().x + 5.0..=track.center().x + w + 3.0, y, Stroke::new(1.0, light(if i % 5 == 0 { 70 } else { 34 })));
    }
    p.rect_filled(track.translate(vec2(1.0, 0.0)), 2, light(18));
    p.rect_filled(track, 2, Color32::from_rgb(0x12, 0x13, 0x14));
    let y = egui::lerp(track.bottom()..=track.top(), x);
    let face = if value.is_some() { color } else { cap_face() };
    let handle = Rect::from_center_size(pos2(track.center().x, y), vec2(19.0, 25.0));
    p.add(egui::Shadow { offset: [0, 4], blur: 7, spread: 0, color: dark(130) }.as_shape(handle, CornerRadius::same(3)));
    p.rect_filled(handle, 3, shade(face, -0.42));
    let (a, b) = (handle.shrink2(vec2(1.0, 0.0)), 8.5);
    gradient(p, Rect::from_min_size(a.min + vec2(0.0, 1.0), vec2(a.width(), b)), shade(face, 0.22), shade(face, -0.08));
    gradient(p, Rect::from_min_max(pos2(a.left(), a.bottom() - b - 1.0), a.max - vec2(0.0, 1.0)), shade(face, 0.05), shade(face, -0.25));
    p.rect_filled(Rect::from_center_size(handle.center(), vec2(17.0, 6.0)), 0, shade(face, -0.12));
    p.hline(handle.x_range().shrink(1.0), y, Stroke::new(1.6, Color32::WHITE));
    p.text(pos2(rect.center().x, rect.bottom() - 9.0), Align2::CENTER_CENTER, name, legend(12.0), if r.hovered() { LEGEND } else { QUIET });
    if value.is_some() {
        r.tip(format!("{name} {:.0}. {help}", v * 100.0));
    }
}

/// A reading as a plain bar, in place of the fader.
pub fn bar(ui: &mut Ui, m: &mut Motion, id: &str, size: Vec2, value: Option<f32>, name: &str, help: &str) {
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    let v = value.unwrap_or(0.0).clamp(0.0, 1.0);
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name} {:.0}", v * 100.0)));
    let x = m.to(("fader", id), v, crate::motion::SMOOTH).clamp(0.0, 1.0);
    let p = ui.painter();
    p.text(rect.left_center(), Align2::LEFT_CENTER, name, legend(13.0), if r.hovered() { LEGEND } else { QUIET });
    let track = Rect::from_min_max(pos2(rect.left() + 56.0, rect.center().y - 2.0), pos2(rect.right() - 32.0, rect.center().y + 2.0));
    p.rect_filled(track, 2, cap_face());
    p.rect_filled(track.with_max_x(egui::lerp(track.x_range(), x)), 2, LEGEND);
    if value.is_some() {
        p.text(rect.right_center(), Align2::RIGHT_CENTER, format!("{:.0}", v * 100.0), legend(13.0), LEGEND);
        r.tip(format!("{name} {:.0}. {help}", v * 100.0));
    }
}

/// VU meter. 0 VU is -14 dBFS RMS, so finished masters sit near the top.
pub fn vu_meter(ui: &mut Ui, m: &mut Motion, surface: &Surface, size: Vec2, level_db: f32, awake: bool) {
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Level meter"));
    let bulb = m.to("bulb", awake as u8 as f32, crate::motion::Feel(9.0, 1.0)).clamp(0.0, 1.0);
    let vu = level_db + 14.0;
    let deflection = |vu: f32| {
        // Needle travel follows voltage, as the real movement does.
        let v = 10f32.powf(vu / 20.0) / 10f32.powf(3.0 / 20.0);
        v.clamp(0.0, 1.0)
    };
    let x = m.to("needle", if awake { deflection(vu.min(4.5)) + if vu > 3.0 { 0.03 } else { 0.0 } } else { -0.045 }, NEEDLE).clamp(-0.06, 1.06);

    let p = ui.painter();
    if flat() {
        let track = Rect::from_min_max(pos2(rect.left(), rect.top() + 4.0), pos2(rect.right(), rect.top() + 12.0));
        let zero = egui::lerp(track.x_range(), deflection(0.0));
        let end = egui::lerp(track.x_range(), x.clamp(0.0, 1.0));
        p.rect_filled(track, 2, cap_face());
        p.rect_filled(track.with_max_x(end.min(zero)), 2, LEGEND);
        if end > zero {
            p.rect_filled(Rect::from_x_y_ranges(zero..=end, track.y_range()), 2, RED);
        }
        for (vu, name) in [(-20.0, "−20"), (-10.0, "−10"), (-5.0, "−5"), (-3.0, "−3"), (0.0, "0"), (3.0, "+3")] {
            let align = if vu == 3.0 { Align2::RIGHT_CENTER } else { Align2::CENTER_CENTER };
            p.text(pos2(egui::lerp(track.x_range(), deflection(vu)), track.bottom() + 12.0), align, name, legend(11.5), if vu > 0.0 { RED } else { QUIET });
        }
        r.tip("Average level of the preview. 0 VU is −14 dBFS.");
        return;
    }
    let bezel = CornerRadius::same(7);
    p.rect_filled(rect.translate(vec2(0.0, 1.0)), bezel, light(30));
    p.rect_filled(rect, bezel, Color32::from_rgb(0x16, 0x17, 0x18));
    let card = rect.shrink(6.0);
    let paper = mix(shade(paper(), -0.50), paper(), 0.25 + 0.75 * bulb);
    p.rect_filled(card, 3, paper);
    let p = &p.with_clip_rect(card.intersect(ui.clip_rect()));
    // Bulb behind the lower edge.
    let glow_at = pos2(card.center().x, card.bottom() + 8.0);
    let mut glow = egui::Mesh::default();
    glow.colored_vertex(glow_at, Color32::from_rgb(0xFF, 0xF4, 0xD2).gamma_multiply(0.75 * bulb));
    let reach = card.width() * 0.62;
    for i in 0..=32 {
        let a = PI + i as f32 / 32.0 * PI;
        glow.colored_vertex(glow_at + reach * vec2(a.cos(), a.sin() * 0.95), Color32::TRANSPARENT);
        if i > 0 {
            glow.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(glow));
    surface.grain(p, card, 0.45);

    let pivot = pos2(card.center().x, card.bottom() + card.height() * 0.42);
    let radius = card.height() * 1.14;
    let angle = |t: f32| -PI / 2.0 + (t - 0.5) * 1.56;
    let at = |t: f32, r: f32| pivot + r * vec2(angle(t).cos(), angle(t).sin());
    let ink = INK.gamma_multiply(0.9);
    let arc = |from: f32, to: f32, r: f32| (0..=40).map(|i| at(from + (to - from) * i as f32 / 40.0, r)).collect::<Vec<_>>();
    let zero = deflection(0.0);
    p.line(arc(0.0, zero, radius), Stroke::new(1.3, ink));
    p.line(arc(zero, 1.0, radius + 1.5), Stroke::new(4.2, RED));
    for (vu, name) in [(-20.0, "20"), (-10.0, "10"), (-7.0, "7"), (-5.0, "5"), (-3.0, "3"), (-1.0, "1"), (0.0, "0"), (1.0, ""), (2.0, ""), (3.0, "3")] {
        let t = deflection(vu);
        let c = if vu > 0.0 { RED } else { ink };
        p.line_segment([at(t, radius), at(t, radius + 7.0)], Stroke::new(1.3, c));
        if !name.is_empty() {
            p.text(at(t, radius + 14.5), Align2::CENTER_CENTER, name, legend(11.5), c);
        }
    }
    p.text(pos2(card.center().x, card.bottom() - card.height() * 0.24), Align2::CENTER_CENTER, "VU", legend(17.0), ink);

    let tip = at(x, radius + 5.0);
    let shadow = vec2(3.0, 3.5);
    p.line_segment([pivot + shadow, tip + shadow], Stroke::new(1.8, dark((38.0 + 22.0 * bulb) as u8)));
    p.line_segment([pivot, tip], Stroke::new(1.7, INK));
    // Pivot cover and glass.
    p.circle_filled(pivot, card.height() * 0.53, Color32::from_rgb(0x1E, 0x1F, 0x20));
    gradient(p, Rect::from_min_size(card.min, vec2(card.width(), card.height() * 0.42)), light(30), light(4));
    p.rect_stroke(card, 3, Stroke::new(1.0, dark(120)), StrokeKind::Inside);
    r.tip("Average level of the preview. 0 VU is −14 dBFS.");
}

/// Waveform bars. `played` 0..=1 is drawn lit. `grown` 0..=1 raises them from the
/// middle line, left to right.
pub fn wave(p: &Painter, rect: Rect, thumb: &[u8], base: Color32, lit: Color32, played: f32, grown: f32) {
    if thumb.is_empty() {
        return;
    }
    let step = rect.width() / thumb.len() as f32;
    let mid = rect.center().y;
    let mut mesh = egui::Mesh::default();
    for (i, v) in thumb.iter().enumerate() {
        let t = i as f32 / thumb.len() as f32;
        // Square-root scaling keeps tails visible.
        let up = (grown * 1.7 - t * 0.7).clamp(0.0, 1.08);
        let h = (*v as f32 / 255.0).sqrt().max(0.03) * rect.height() * 0.5 * up;
        let x = rect.left() + i as f32 * step;
        mesh.add_colored_rect(Rect::from_min_max(pos2(x, mid - h), pos2(x + (step * 0.72).max(1.0), mid + h)), if t < played { lit } else { base });
    }
    p.add(Shape::mesh(mesh));
}

/// The key wheel: twelve hours, minor inside, major outside. Returns a clicked key.
/// With `dim`, keys outside the choice fade back.
#[allow(clippy::too_many_arguments)]
pub fn key_wheel(ui: &mut Ui, m: &mut Motion, size: f32, chosen: Option<needle_core::Key>, neighbours: bool, dim: bool, notation: needle_core::Notation) -> Option<needle_core::Key> {
    use needle_core::{Key, Mode};
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let c = rect.center();
    let outer = size / 2.0 - 2.0;
    let rings = [(Mode::Major, outer * 0.68, outer), (Mode::Minor, outer * 0.36, outer * 0.66)];
    let hit = |pos: Pos2| {
        let d = pos - c;
        let ring = rings.iter().find(|(_, a, b)| (*a..=*b).contains(&d.length()))?;
        let hour = ((d.angle() + PI / 2.0) / (2.0 * PI) * 12.0).round().rem_euclid(12.0) as u8;
        Some(Key::from_camelot(if hour == 0 { 12 } else { hour }, ring.0))
    };
    let hover = r.hover_pos().and_then(hit);
    let p = ui.painter();
    p.circle_filled(c, outer + 2.0, dark(90));
    for (mode, a, b) in rings {
        for hour in 1..=12u8 {
            let key = Key::from_camelot(hour, mode);
            let on = !dim || chosen.is_none_or(|k| k == key || (neighbours && k.mixes_with(key)));
            let t = m.to(("wheel", dim, key.index()), if on { 1.0 } else { 0.22 } + if hover == Some(key) { 0.25 } else { 0.0 }, QUICK);
            let color = mix(well(), hour_color(hour, mode == Mode::Minor), t.min(1.0));
            let color = if t > 1.0 { shade(color, (t - 1.0) * 0.9) } else { color };
            let (from, to) = (hour_angle(hour as f32 - 0.5) + 0.018, hour_angle(hour as f32 + 0.5) - 0.018);
            let mut mesh = egui::Mesh::default();
            for i in 0..=8u32 {
                let g = from + (to - from) * i as f32 / 8.0;
                let d = vec2(g.cos(), g.sin());
                mesh.colored_vertex(c + d * a, shade(color, -0.12));
                mesh.colored_vertex(c + d * b, color);
                if i > 0 {
                    let k = i * 2;
                    mesh.add_triangle(k - 2, k - 1, k);
                    mesh.add_triangle(k - 1, k, k + 1);
                }
            }
            p.add(Shape::mesh(mesh));
            let g = hour_angle(hour as f32);
            let ink = if t > 0.6 { INK } else { QUIET };
            p.text(c + (a + b) / 2.0 * vec2(g.cos(), g.sin()), Align2::CENTER_CENTER, key.show(notation), legend(if mode == Mode::Major { 15.0 } else { 13.0 }), ink);
            if chosen == Some(key) {
                let line: Vec<Pos2> = (0..=8).map(|i| from + (to - from) * i as f32 / 8.0).map(|g| c + (b - 1.0) * vec2(g.cos(), g.sin()))
                    .chain((0..=8).rev().map(|i| from + (to - from) * i as f32 / 8.0).map(|g| c + (a + 1.0) * vec2(g.cos(), g.sin()))).collect();
                p.add(Shape::closed_line(line, Stroke::new(2.0, Color32::WHITE)));
            }
        }
    }
    if let Some(k) = chosen {
        p.text(c, Align2::CENTER_CENTER, k.show(notation), legend(20.0), LEGEND);
    }
    if hover.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if r.clicked() { r.interact_pointer_pos().and_then(hit) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_bars_match_at_every_scale() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0] {
            for i in 0..200 {
                let c = pos2(300.0 + i as f32 * 0.037, 40.0 + i as f32 * 0.053);
                let edges = icons::pause_bars(c, scale).map(|b| [b.left(), b.right(), b.top(), b.bottom()].map(|v| v * scale));
                for v in edges.as_flattened() {
                    assert!((v - v.round()).abs() < 0.01, "{v} is between pixels at {scale}");
                }
                let [a, b] = edges.map(|e| (e[1] - e[0]).round());
                assert_eq!(a, b, "at {scale}");
            }
        }
    }
}
