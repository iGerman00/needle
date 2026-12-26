//! In the flat look popups come into focus instead of pouring out of their button.
//!
//! A popup is put on the screen once, copied from there on the graphics card, and taken off
//! again. After that only this picture is drawn, out of focus, until the popup itself takes
//! its place. A new picture is needed only if the popup looks different.

use std::sync::{Arc, Mutex};

use eframe::egui::{Context, Id, PaintCallback, Pos2, Rect, Shape, epaint::ClippedShape};
use eframe::egui_glow::CallbackFn;
use eframe::glow::{self, HasContext as _};

use crate::burn::{Copy, Drawing, make, pixels};

/// How far out of focus a popup starts, in points.
const BLUR: f32 = 60.0;
/// The variance of the blur, as part of its reach squared.
const SPREAD: f32 = 0.165;
/// Room around the smaller versions, in their own pixels, for what spreads over the edge.
const MARGIN: i32 = 4;
/// And how large, growing out of the spot nearest its button.
const SMALL: f32 = 0.9;
/// Pictures kept, as one popup may go while another comes.
const KEPT: usize = 3;

#[derive(Default)]
pub struct Haze {
    lens: Arc<Mutex<Lens>>,
    asked: Vec<Asked>,
    count: u64,
}

/// The picture last asked for, newest at the end.
struct Asked {
    of: Id,
    number: u64,
    place: usize,
    rect: Rect,
    scale: f32,
    shapes: Vec<ClippedShape>,
}

#[derive(Default)]
struct Lens {
    /// For shrinking, and for showing.
    made: Option<Option<(Drawing, Drawing)>>,
    without: Copy,
    pictures: [Picture; KEPT],
    frame: Option<glow::Framebuffer>,
}

#[derive(Default)]
struct Picture {
    number: u64,
    whole: Copy,
    /// Each half the size of the one before.
    soft: Vec<(glow::Texture, [i32; 2])>,
}

/// Where things are on the screen, in pixels from the bottom left.
#[derive(Clone, Copy)]
struct Place {
    part: [i32; 4],
    pivot: [f32; 2],
    grown: f32,
    shown: f32,
    /// The variance of the blur in pixels.
    spread: f32,
}

impl Haze {
    /// Have the shader ready before the first popup needs it.
    pub fn warm(&self, ctx: &Context) {
        if self.lens.lock().unwrap().made.is_none() {
            let lens = self.lens.clone();
            let callback = Arc::new(CallbackFn::new(move |_, painter| lens.lock().unwrap().heat(painter.gl())));
            ctx.debug_painter().add(PaintCallback { rect: ctx.content_rect(), callback });
        }
    }

    /// `shapes`, which fill `rect` and belong to a button at `button`, as far in focus as `clear` says, from 0 to 1.
    pub fn over(&mut self, ctx: &Context, of: Id, rect: Rect, button: Pos2, shapes: &[ClippedShape], clear: f32) -> Vec<(Rect, Shape)> {
        if matches!(self.lens.lock().unwrap().made, Some(None)) {
            return shapes.iter().map(|s| (s.clip_rect, s.shape.clone())).collect();
        }
        let window = ctx.content_rect();
        let scale = ctx.pixels_per_point();
        let clear = clear.clamp(0.0, 1.0);
        let popup = rect.translate(-window.min.to_vec2());
        let pivot = popup.clamp(button - window.min.to_vec2());

        let i = self.asked.iter().position(|a| a.of == of);
        let last = i.map(|i| self.asked.remove(i));
        // A frame may be laid out and never shown, so what counts is what was taken.
        let good = last.as_ref().is_some_and(|a| a.rect == rect && a.scale == scale && self.lens.lock().unwrap().pictures[a.place].number == a.number && a.shapes == shapes);
        let asked = match last {
            Some(a) if good => a,
            last => {
                self.count += 1;
                let place = last.map(|a| a.place).unwrap_or_else(|| {
                    let free = (0..KEPT).find(|p| self.asked.iter().all(|a| a.place != *p));
                    free.unwrap_or_else(|| self.asked.remove(0).place)
                });
                Asked { of, number: self.count, place, rect, scale, shapes: shapes.to_vec() }
            }
        };
        let (place, number) = (asked.place, asked.number);
        self.asked.push(asked);

        let mut all = Vec::new();
        let whole = |callback| -> (Rect, Shape) { (window, PaintCallback { rect: window, callback: Arc::new(callback) }.into()) };
        if !good {
            let lens = self.lens.clone();
            all.push(whole(CallbackFn::new(move |info, painter| {
                let part = pixels(popup, info.pixels_per_point, info.screen_size_px);
                lens.lock().unwrap().without.take(painter.gl(), [part[2] as u32, part[3] as u32], part, [0, 0]);
            })));
            all.extend(shapes.iter().map(|s| (s.clip_rect, s.shape.clone())));
        }
        let lens = self.lens.clone();
        // With room for the blur, which gets less.
        let around = rect.expand(BLUR * 1.25 * (1.0 - clear) + 2.0).intersect(window);
        let mut draw = whole(CallbackFn::new(move |info, painter| {
            let mut lens = lens.lock().unwrap();
            let (gl, scale, size) = (painter.gl(), info.pixels_per_point, info.screen_size_px);
            let part = pixels(popup, scale, size);
            if !good {
                lens.pictures[place].whole.take(gl, [part[2] as u32, part[3] as u32], part, [0, 0]);
                lens.pictures[place].number = number;
                let view = info.viewport_in_pixels();
                let most = SPREAD * (BLUR * scale) * (BLUR * scale);
                lens.shrink(gl, place, [part[2], part[3]], most, [view.left_px, view.from_bottom_px, view.width_px, view.height_px]);
            }
            let at = Place {
                part,
                pivot: [pivot.x * scale, size[1] as f32 - pivot.y * scale],
                grown: SMALL + (1.0 - SMALL) * clear,
                shown: clear * clear * (3.0 - 2.0 * clear),
                spread: SPREAD * ((1.0 - clear) * BLUR * scale) * ((1.0 - clear) * BLUR * scale),
            };
            lens.paint(gl, place, at, !good);
        }));
        draw.0 = around;
        all.push(draw);
        all
    }
}

impl Lens {
    fn heat(&mut self, gl: &glow::Context) {
        self.made.get_or_insert_with(|| {
            let both = make(gl, &(AT.to_owned() + SHRINK)).and_then(|shrink| Ok((shrink, make(gl, &(AT.to_owned() + LENS))?)));
            both.inspect_err(|e| eprintln!("needle: popups will just appear: {e}")).ok()
        });
    }

    /// Make the smaller and softer versions of a new picture, each from the one before.
    fn shrink(&mut self, gl: &glow::Context, place: usize, size: [i32; 2], most: f32, screen: [i32; 4]) {
        self.heat(gl);
        let picture = &mut self.pictures[place];
        let (Some(((program, array, _), _)), Some(whole)) = (self.made.flatten(), picture.whole.texture()) else { return };
        let wanted = version(most) + 1;
        // SAFETY: plain drawing with objects made on this same context, which egui has made
        // current. What egui does not set again after a callback is put back here.
        unsafe {
            let before = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            if self.frame.is_none() {
                self.frame = gl.create_framebuffer().ok();
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.frame);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.use_program(Some(program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(Some(array));
            let name = |name| gl.get_uniform_location(program, name);
            gl.uniform_1_i32(name("picture").as_ref(), 0);
            let (mut from, mut from_size, mut margin) = (whole, size, 0);
            for k in 0..wanted {
                let smaller = size.map(|s| (s + (2 << k) - 1) / (2 << k) + 2 * MARGIN);
                if picture.soft.get(k).is_none_or(|s| s.1 != smaller) {
                    for (old, _) in picture.soft.drain(k..) {
                        gl.delete_texture(old);
                    }
                    let Ok(texture) = gl.create_texture() else { break };
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    for (what, how) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, what, how as i32);
                    }
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA as i32, smaller[0], smaller[1], 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                    picture.soft.push((texture, smaller));
                }
                let (to, _) = picture.soft[k];
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(to), 0);
                if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                    // Then it only fades.
                    for (texture, _) in picture.soft.drain(..) {
                        gl.delete_texture(texture);
                    }
                    break;
                }
                gl.viewport(0, 0, smaller[0], smaller[1]);
                gl.bind_texture(glow::TEXTURE_2D, Some(from));
                gl.uniform_2_f32(name("size").as_ref(), from_size[0] as f32, from_size[1] as f32);
                gl.uniform_1_f32(name("margin").as_ref(), margin as f32);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
                (from, from_size, margin) = (to, smaller, MARGIN);
            }
            gl.bind_vertex_array(None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, before);
            gl.enable(glow::BLEND);
            gl.enable(glow::SCISSOR_TEST);
            gl.viewport(screen[0], screen[1], screen[2], screen[3]);
        }
    }

    /// `undo` first puts back what was there before the popup.
    fn paint(&mut self, gl: &glow::Context, place: usize, at: Place, undo: bool) {
        self.heat(gl);
        let picture = &self.pictures[place];
        let (Some((_, (program, array, _))), Some(without), Some(with)) = (self.made.flatten(), self.without.texture(), picture.whole.texture()) else { return };
        let whole = [at.part[2], at.part[3]];
        let last = picture.soft.len();
        let get = |k: usize| if k == 0 { (with, whole) } else { picture.soft[k - 1] };
        let k = version(at.spread).min(last);
        let next = (k + 1).min(last);
        // Shortly before the next version takes over it fades in.
        let near = ((at.spread * 0.25f32.powi(k as i32) - 1.5) / (WIDEST - 1.5)).clamp(0.0, 1.0);
        let fade = if next == k { 0.0 } else { near * near * (3.0 - 2.0 * near) };
        // SAFETY: as above.
        unsafe {
            gl.use_program(Some(program));
            let name = |name| gl.get_uniform_location(program, name);
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_i32(name("picture").as_ref(), 0);
            gl.uniform_1_i32(name("other").as_ref(), 1);
            let [x, y, w, h] = at.part.map(|v| v as f32);
            gl.uniform_4_f32(name("popup").as_ref(), x, y, w, h);
            gl.uniform_2_f32(name("pivot").as_ref(), at.pivot[0], at.pivot[1]);
            gl.bind_vertex_array(Some(array));
            let back = (without, whole);
            for (one, k, other, next, fade, spread, grown, shown) in [(back, 0, back, 0, 0.0, 0.0, 1.0, 1.0), (get(k), k, get(next), next, fade, at.spread, at.grown, at.shown)].into_iter().skip(!undo as usize) {
                for (unit, (texture, _)) in [(glow::TEXTURE1, other), (glow::TEXTURE0, one)] {
                    gl.active_texture(unit);
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                }
                for (names, size, k) in [(["size", "how"], one.1, k), (["other_size", "other_how"], other.1, next)] {
                    gl.uniform_2_f32(name(names[0]).as_ref(), size[0] as f32, size[1] as f32);
                    gl.uniform_3_f32(name(names[1]).as_ref(), if k == 0 { 0.0 } else { MARGIN as f32 }, (1 << k) as f32, rest(spread, k));
                }
                gl.uniform_1_f32(name("fade").as_ref(), fade);
                gl.uniform_1_f32(name("grown").as_ref(), grown);
                gl.uniform_1_f32(name("shown").as_ref(), shown);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            gl.bind_vertex_array(None);
        }
    }
}

/// The most variance to add to a version, in its own pixels, as only so many are looked at.
const WIDEST: f32 = 2.25;

/// How many times shrunk a version to start from for a blur of this variance in pixels.
fn version(spread: f32) -> usize {
    (0..12).find(|k| spread <= WIDEST * 4f32.powi(*k)).unwrap_or(12) as usize
}

/// The variance still to add to that version, in its own pixels. Each halving has added 0.75
/// of those. The blur comes out the same whichever version it starts from.
fn rest(spread: f32, k: usize) -> f32 {
    let own = 0.25f32.powi(k as i32);
    (spread * own - 0.25 * (1.0 - own)).max(0.0)
}

/// Beyond the popup's edges there is nothing, and the smaller versions have some of that
/// around them.
const AT: &str = "
vec4 at(sampler2D picture, vec2 p, vec2 size, float margin) {
    vec4 c = TEX(picture, p / size);
    if (margin > 0.0) {
        return c;
    }
    vec2 on = clamp(p + 0.5, 0.0, 1.0) * clamp(size - p + 0.5, 0.0, 1.0);
    return vec4(c.rgb, 1.0) * on.x * on.y;
}
";

/// Half the size, softened by just enough that no pixels show later.
const SHRINK: &str = "
uniform sampler2D picture;
uniform vec2 size;
uniform float margin;

void main() {
    vec2 p = (gl_FragCoord.xy - 4.0) * 2.0 + margin;
    OUT = 0.25 * (at(picture, p + vec2(-0.75, -0.75), size, margin) + at(picture, p + vec2(0.75, -0.75), size, margin)
        + at(picture, p + vec2(-0.75, 0.75), size, margin) + at(picture, p + vec2(0.75, 0.75), size, margin));
}
";

/// A bell curve over the nearest eight by eight pixels, two by two at a time.
const LENS: &str = "
uniform sampler2D picture;
uniform vec2 size;
// The margin, how much smaller it is, and the variance to add.
uniform vec3 how;
uniform sampler2D other;
uniform vec2 other_size;
uniform vec3 other_how;
uniform float fade;
uniform vec4 popup;
uniform vec2 pivot;
uniform float grown;
uniform float shown;

vec4 bell(vec4 d, float rest) {
    // Any narrower and the curve would fall between the pixels. From there it turns into
    // plain filtering, which is sharp.
    const float least = 0.3125;
    if (rest >= least) {
        // A little wider, to make up for the ends that are cut off.
        return exp(-d * d / (2.0 * (rest + 0.0015 * pow(rest, 6.0))));
    }
    return mix(max(1.0 - abs(d), 0.0), exp(-d * d / (2.0 * least)) / 1.4013, rest / least);
}

// Where to look along one axis, and how much each counts.
void along(float p, float rest, out vec4 place, out vec4 weight) {
    vec4 first = floor(p - 0.5) + 0.5 + vec4(-3.0, -1.0, 1.0, 3.0);
    vec4 a = bell(first - p, rest);
    vec4 b = bell(first + 1.0 - p, rest);
    weight = a + b;
    place = first + b / max(weight, 1e-6);
    weight /= dot(weight, vec4(1.0));
}

vec4 soft(sampler2D from, vec2 p, vec2 size, vec3 how) {
    p = p / how.y + how.x;
    vec4 x, y, across, down;
    along(p.x, how.z, x, across);
    along(p.y, how.z, y, down);
    vec4 sum = vec4(0.0);
    for (int i = 0; i < 4; i++) {
        vec4 row = vec4(0.0);
        for (int j = 0; j < 4; j++) {
            row += at(from, vec2(x[j], y[i]), size, how.x) * across[j];
        }
        sum += row * down[i];
    }
    return sum;
}

void main() {
    vec2 p = pivot + (gl_FragCoord.xy - pivot) / grown - popup.xy;
    vec4 c = soft(picture, p, size, how);
    if (fade > 0.0) {
        c = mix(c, soft(other, p, other_size, other_how), fade);
    }
    OUT = c * shown;
}
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_version_adds_up_to_the_same_blur() {
        for spread in [0.0, 0.2, 1.0, 2.3, 9.0, 40.0, 700.0, 5000.0] {
            let k = version(spread);
            let rest = rest(spread, k);
            let already: f32 = (0..k).map(|j| 0.75 * 4f32.powi(j as i32)).sum();
            assert!((already + rest * 4f32.powi(k as i32) - spread).abs() < 0.001 * spread.max(1.0));
            // Wide enough to hide the pixels of a small version, and narrow enough to fit.
            assert!(rest <= WIDEST && (k == 0 || rest >= 0.3));
        }
    }
}
