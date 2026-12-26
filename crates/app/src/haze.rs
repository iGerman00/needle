//! In the flat look popups come into focus instead of pouring out of their button.
//!
//! The screen is kept once without the popup and once with it, and the two are mixed,
//! the second one out of focus. It all stays on the graphics card.

use std::sync::{Arc, Mutex};

use eframe::egui::{Context, PaintCallback, Pos2, Rect, Shape, epaint::ClippedShape};
use eframe::egui_glow::CallbackFn;
use eframe::glow::{self, HasContext as _};

use crate::burn::{Copy, Drawing, make};

/// How far out of focus a popup starts, in points.
const BLUR: f32 = 60.0;
/// And how large, growing out of the spot nearest its button.
const SMALL: f32 = 0.9;

#[derive(Default, Clone)]
pub struct Haze(Arc<Mutex<Lens>>);

#[derive(Default)]
struct Lens {
    made: Option<Option<Drawing>>,
    without: Copy,
    with: Copy,
}

impl Haze {
    /// Have the shader ready before the first popup needs it.
    pub fn warm(&self, ctx: &Context) {
        if self.0.lock().unwrap().made.is_none() {
            let lens = self.0.clone();
            let callback = Arc::new(CallbackFn::new(move |_, painter| lens.lock().unwrap().heat(painter.gl())));
            ctx.debug_painter().add(PaintCallback { rect: ctx.content_rect(), callback });
        }
    }

    /// `shapes`, which fill `rect` and belong to a button at `button`, as far in focus as `clear` says, from 0 to 1.
    pub fn over(&self, ctx: &Context, rect: Rect, button: Pos2, shapes: &[ClippedShape], clear: f32) -> Vec<(Rect, Shape)> {
        let window = ctx.content_rect();
        // With room for the blur.
        let around = rect.expand(BLUR + 1.0).intersect(window);
        let popup = rect.translate(-window.min.to_vec2());
        let pivot = popup.clamp(button - window.min.to_vec2());
        let lens = self.0.clone();
        let before = CallbackFn::new(move |info, painter| lens.lock().unwrap().without.take(painter.gl(), info.screen_size_px));
        let lens = self.0.clone();
        let after = CallbackFn::new(move |info, painter| {
            let mut lens = lens.lock().unwrap();
            lens.with.take(painter.gl(), info.screen_size_px);
            lens.paint(painter.gl(), info.screen_size_px, popup, pivot, clear.clamp(0.0, 1.0), info.pixels_per_point);
        });
        let whole = |rect, callback| -> (Rect, Shape) { (window, PaintCallback { rect, callback: Arc::new(callback) }.into()) };
        let mut all = vec![whole(window, before)];
        all.extend(shapes.iter().map(|s| (s.clip_rect, s.shape.clone())));
        all.push(whole(around, after));
        all
    }
}

impl Lens {
    fn heat(&mut self, gl: &glow::Context) {
        self.made.get_or_insert_with(|| make(gl, LENS).inspect_err(|e| eprintln!("needle: popups will just appear: {e}")).ok());
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&mut self, gl: &glow::Context, size: [u32; 2], popup: Rect, pivot: Pos2, clear: f32, scale: f32) {
        self.heat(gl);
        let (Some((program, array, _)), Some(without), Some(with)) = (self.made.flatten(), self.without.texture(), self.with.texture()) else { return };
        // SAFETY: plain drawing with objects made on this same context, which egui has made
        // current. egui sets its own state again after a callback.
        unsafe {
            gl.use_program(Some(program));
            let at = |name| gl.get_uniform_location(program, name);
            for (unit, name, texture) in [(1, "with", with), (0, "without", without)] {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.uniform_1_i32(at(name).as_ref(), unit as i32);
            }
            gl.uniform_2_f32(at("size").as_ref(), size[0] as f32, size[1] as f32);
            // Counted from the bottom, as screens are.
            let (left, right) = (popup.left() * scale, popup.right() * scale);
            let (top, bottom) = (size[1] as f32 - popup.top() * scale, size[1] as f32 - popup.bottom() * scale);
            gl.uniform_4_f32(at("popup").as_ref(), left, bottom, right, top);
            gl.uniform_2_f32(at("pivot").as_ref(), pivot.x * scale, size[1] as f32 - pivot.y * scale);
            gl.uniform_1_f32(at("grown").as_ref(), SMALL + (1.0 - SMALL) * clear);
            gl.uniform_1_f32(at("shown").as_ref(), clear * clear * (3.0 - 2.0 * clear));
            gl.uniform_1_f32(at("blur").as_ref(), (1.0 - clear) * BLUR * scale);
            gl.bind_vertex_array(Some(array));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(None);
        }
    }
}

const LENS: &str = "
uniform sampler2D with;
uniform sampler2D without;
uniform vec2 size;
uniform vec4 popup;
uniform vec2 pivot;
uniform float grown;
uniform float shown;
uniform float blur;

float inside(vec2 p) {
    vec2 a = step(popup.xy, p) * step(p, popup.zw);
    return a.x * a.y;
}

void main() {
    vec3 sum = vec3(0.0);
    float covered = 0.0;
    float all = 0.0;
    vec2 from = pivot + (gl_FragCoord.xy - pivot) / grown;
    // Samples along a sunflower's spiral, fewer towards the rim.
    for (int i = 0; i < 128; i++) {
        float n = float(i) + 0.5;
        float r = sqrt(n / 128.0);
        float a = n * 2.39996;
        float weight = exp(-2.2 * r * r);
        vec2 p = from + vec2(cos(a), sin(a)) * r * blur;
        // Only the popup is out of focus, not what lies beside it.
        float on = weight * inside(p);
        sum += TEX(with, p / size).rgb * on;
        covered += on;
        all += weight;
    }
    vec2 here = gl_FragCoord.xy / size;
    vec3 c = TEX(without, here).rgb;
    OUT = vec4(mix(c, sum / max(covered, 1e-4), shown * covered / all), 1.0);
}
";
