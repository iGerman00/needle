//! Changing the look does away with the old one. The metal burns away from the switch
//! outwards, with a charred edge and sparks. The black is only a sheet of paper, and its
//! torn edge rolls up towards the switch.
//!
//! Both looks stay alive meanwhile. egui lays every frame out twice, first in the old
//! look and then in the new one. The old one is painted first and copied on the graphics
//! card, the new one goes over it, and the shader puts back what is left of the old.

use std::sync::{Arc, Mutex};

use eframe::egui::{Color32, Context, LayerId, PaintCallback, Pos2, Rect, Stroke, Vec2, epaint::ClippedShape, vec2};
use eframe::egui_glow::{CallbackFn, ShaderVersion};
use eframe::glow::{self, HasContext as _};

/// Seconds from the first flame until the last corner is gone.
const BURNS: f32 = 1.9;
/// Seconds until all the paper is rolled up.
const ROLLS: f32 = 1.35;
/// Changing one's mind runs it backwards, this much faster.
const BACK: f32 = 1.7;
const MOST_SPARKS: usize = 170;

#[derive(Default)]
pub struct Burn {
    fire: Option<Fire>,
    sparks: Vec<Spark>,
    seed: u32,
    /// Seconds since the last frame. Its second layout is told that no time has passed.
    dt: f32,
    stove: Arc<Mutex<Stove>>,
}

struct Fire {
    /// The look that goes: paper if it is the flat one.
    paper: bool,
    origin: Pos2,
    time: f32,
    /// This frame in the old look.
    under: Vec<ClippedShape>,
}

struct Spark {
    at: Pos2,
    speed: Vec2,
    age: f32,
    life: f32,
}

impl Burn {
    /// Do away with the look `old`, from `origin` outwards. While that is going on already
    /// it turns round by itself.
    pub fn light(&mut self, old: bool, origin: Pos2) {
        self.fire.get_or_insert(Fire { paper: old, origin, time: 0.0, under: Vec::new() });
    }

    pub fn burning(&self) -> bool {
        self.fire.is_some()
    }

    /// Before anything is laid out: the look to do it in. `second` is egui's second go at
    /// the same frame.
    pub fn look(&mut self, wanted: bool, second: bool, dt: f32) -> bool {
        if !second {
            self.dt = dt;
        }
        let Some(fire) = &mut self.fire else { return wanted };
        if second {
            return !fire.paper;
        }
        let takes = if fire.paper { ROLLS } else { BURNS };
        fire.time += if wanted == fire.paper { -dt * BACK } else { dt };
        if fire.time < 0.0 || fire.time > takes {
            self.fire = None;
            return wanted;
        }
        fire.paper
    }

    /// Have the shaders ready, as making them takes a moment that would show.
    pub fn warm(&self, ctx: &Context) {
        if self.stove.lock().unwrap().warm() {
            return;
        }
        let stove = self.stove.clone();
        let callback = Arc::new(CallbackFn::new(move |_, painter| stove.lock().unwrap().heat(painter.gl())));
        ctx.debug_painter().add(PaintCallback { rect: ctx.content_rect(), callback });
    }

    /// After everything else.
    pub fn draw(&mut self, ctx: &Context, second: bool) {
        let dt = self.dt;
        let window = ctx.content_rect();
        if let Some(fire) = &mut self.fire {
            if !second {
                fire.under = take(ctx);
                ctx.request_discard("the other look");
                return;
            }
            let over = take(ctx);
            let stove = self.stove.clone();
            let copy = PaintCallback {
                rect: window,
                callback: Arc::new(CallbackFn::new(move |info, painter| stove.lock().unwrap().old.take(painter.gl(), info.screen_size_px))),
            };
            ctx.graphics_mut(|g| {
                let list = g.entry(LayerId::background());
                for s in fire.under.drain(..) {
                    list.add(s.clip_rect, s.shape);
                }
                list.add(window, copy.into());
                for s in over {
                    list.add(s.clip_rect, s.shape);
                }
            });
        }
        let p = ctx.debug_painter();
        if let Some(fire) = &self.fire {
            let (paper, origin, time, size) = (fire.paper, fire.origin - window.min, fire.time, window.size());
            let reach = reach(window, fire.origin);
            let front = if paper { left(time) } else { front(time, reach) };
            let stove = self.stove.clone();
            p.add(PaintCallback {
                rect: window,
                callback: Arc::new(CallbackFn::new(move |_, painter| stove.lock().unwrap().paint(painter.gl(), paper, size, origin, front, time))),
            });
            let origin = fire.origin;
            for _ in 0..if paper { 0 } else { 7 } {
                let toward = Vec2::angled(self.chance() * std::f32::consts::TAU);
                let out = front - 64.0 * (wobble(origin - window.min + toward * front) - wobble(origin - window.min));
                let at = origin + toward * out;
                if out > 0.0 && window.contains(at) && self.sparks.len() < MOST_SPARKS {
                    let speed = vec2((self.chance() - 0.5) * 130.0, -40.0 - 190.0 * self.chance());
                    let life = 0.35 + 0.8 * self.chance();
                    self.sparks.push(Spark { at, speed, age: 0.0, life });
                }
            }
        }
        for s in &mut self.sparks {
            s.age += dt;
            // Hot air carries them up in curls.
            s.speed += vec2((s.at.y * 0.05 + s.life * 40.0).sin() * 420.0, -90.0) * dt;
            s.at += s.speed * dt;
        }
        self.sparks.retain(|s| s.age < s.life);
        for s in &self.sparks {
            let left = 1.0 - s.age / s.life;
            // No opacity, only light.
            let glow = |r: f32, g: f32, b: f32| Color32::from_rgba_premultiplied((r * left) as u8, (g * left * left) as u8, (b * left * left * left) as u8, 0);
            p.circle_filled(s.at, 3.4, glow(70.0, 26.0, 6.0));
            p.line_segment([s.at, s.at - s.speed * 0.018], Stroke::new(1.5, glow(255.0, 200.0, 110.0)));
        }
        if self.fire.is_some() || !self.sparks.is_empty() {
            ctx.request_repaint();
        }
    }

    fn chance(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1 << 24) as f32
    }
}

/// Everything drawn so far, bottom to top.
fn take(ctx: &Context) -> Vec<ClippedShape> {
    let (order, moved) = ctx.memory(|m| (m.layer_ids().collect::<Vec<_>>(), m.to_global.clone()));
    ctx.graphics_mut(|g| g.drain(&order, &moved))
}

/// From `origin` to the farthest corner.
fn reach(window: Rect, origin: Pos2) -> f32 {
    [window.left_top(), window.right_top(), window.left_bottom(), window.right_bottom()].iter().map(|c| c.distance(origin)).fold(0.0, f32::max)
}

/// How far the fire has come. It is there at once and gathers speed.
fn front(time: f32, reach: f32) -> f32 {
    -20.0 + (reach + 250.0) * (time / BURNS).clamp(0.0, 1.0).powf(1.4)
}

/// How much of the paper still lies flat, from 1 to 0.
fn left(time: f32) -> f32 {
    let t = (time / ROLLS).clamp(0.0, 1.0);
    1.0 - (0.3 * t + 0.7 * t * t * (3.0 - 2.0 * t))
}

/// The large tongues of the burning edge, as in the shader.
fn wobble(p: Vec2) -> f32 {
    0.5 * (p.x * 0.011 + 1.7 * (p.y * 0.007 + 0.6).sin()).sin() + 0.5 * (p.y * 0.017 + 1.3 * (p.x * 0.013 + 2.1).sin()).sin()
}

pub type Drawing = (glow::Program, glow::VertexArray, glow::Buffer);

/// A copy of the screen that never leaves the graphics card.
#[derive(Default)]
pub struct Copy(Option<(glow::Texture, [u32; 2])>);

impl Copy {
    pub fn texture(&self) -> Option<glow::Texture> {
        self.0.map(|c| c.0)
    }

    pub fn take(&mut self, gl: &glow::Context, size: [u32; 2]) {
        // SAFETY: egui's context is current, and the texture was made on it.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            let (w, h) = (size[0] as i32, size[1] as i32);
            if let Some((texture, _)) = self.0.filter(|o| o.1 == size) {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, 0, 0, w, h);
                return;
            }
            if let Some((texture, _)) = self.0.take() {
                gl.delete_texture(texture);
            }
            let Ok(texture) = gl.create_texture() else { return };
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (what, how) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, what, how as i32);
            }
            gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGB, 0, 0, w, h, 0);
            self.0 = Some((texture, size));
        }
    }
}

/// The shaders and the copy of the old look. Where they cannot be made the look changes
/// at once.
#[derive(Default)]
struct Stove {
    fire: Option<Option<Drawing>>,
    paper: Option<Option<Drawing>>,
    old: Copy,
}

impl Stove {
    fn warm(&self) -> bool {
        self.fire.is_some() && self.paper.is_some()
    }

    /// One at a time, so that neither frame is long.
    fn heat(&mut self, gl: &glow::Context) {
        let (made, text) = if self.fire.is_none() { (&mut self.fire, FIRE) } else { (&mut self.paper, PAPER) };
        made.get_or_insert_with(|| make(gl, &(NOISE.to_owned() + text)).inspect_err(|e| eprintln!("needle: the look will change without a show: {e}")).ok());
    }

    fn paint(&mut self, gl: &glow::Context, paper: bool, size: Vec2, origin: Vec2, front: f32, time: f32) {
        while !self.warm() {
            self.heat(gl);
        }
        let Some((program, array, _)) = (if paper { self.paper } else { self.fire }).flatten() else { return };
        let Some(old) = self.old.texture() else { return };
        // SAFETY: plain drawing with objects made above on this same context, which egui
        // has made current. egui sets its own state again after a callback.
        unsafe {
            gl.use_program(Some(program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(old));
            let at = |name| gl.get_uniform_location(program, name);
            gl.uniform_1_i32(at("old").as_ref(), 0);
            gl.uniform_2_f32(at("size").as_ref(), size.x, size.y);
            gl.uniform_2_f32(at("origin").as_ref(), origin.x, origin.y);
            gl.uniform_1_f32(at("front").as_ref(), front);
            gl.uniform_1_f32(at("time").as_ref(), time);
            gl.bind_vertex_array(Some(array));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(None);
        }
    }
}

pub fn make(gl: &glow::Context, picture: &str) -> Result<Drawing, String> {
    let version = ShaderVersion::get(gl);
    let new = version.is_new_shader_interface();
    let head = |fragment: bool| {
        let words = match (new, fragment) {
            (true, false) => "#define ATTR in\n#define VARY out\n",
            (true, true) => "#define VARY in\n#define TEX texture\nout vec4 color;\n#define OUT color\n",
            (false, false) => "#define ATTR attribute\n#define VARY varying\n",
            (false, true) => "#define VARY varying\n#define TEX texture2D\n#define OUT gl_FragColor\n",
        };
        format!("{}#ifdef GL_ES\nprecision highp float;\n#endif\n{words}", version.version_declaration())
    };
    // SAFETY: each object is checked before use, and egui's context is current.
    unsafe {
        let program = gl.create_program()?;
        for (kind, text) in [(glow::VERTEX_SHADER, head(false) + VERTEX), (glow::FRAGMENT_SHADER, head(true) + picture)] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &text);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.bind_attrib_location(program, 0, "corner");
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        let (array, buffer) = (gl.create_vertex_array()?, gl.create_buffer()?);
        gl.bind_vertex_array(Some(array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
        let corners: Vec<u8> = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0].iter().flat_map(|v| v.to_ne_bytes()).collect();
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &corners, glow::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
        gl.bind_vertex_array(None);
        Ok((program, array, buffer))
    }
}

const VERTEX: &str = "
ATTR vec2 corner;
VARY vec2 uv;
void main() {
    uv = corner;
    gl_Position = vec4(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
}
";

/// Distances are in points, so the edge looks the same in any window.
const NOISE: &str = "
VARY vec2 uv;
uniform sampler2D old;
uniform vec2 size;
uniform vec2 origin;
uniform float time;
uniform float front;

// The old look, `p` points from the top left. Screens are kept upside down.
vec3 was(vec2 p) {
    vec2 at = clamp(p / size, 0.0, 1.0);
    return TEX(old, vec2(at.x, 1.0 - at.y)).rgb;
}

float hash(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
";

const FIRE: &str = "
float wobble(vec2 p) {
    return 0.5 * sin(p.x * 0.011 + 1.7 * sin(p.y * 0.007 + 0.6)) + 0.5 * sin(p.y * 0.017 + 1.3 * sin(p.x * 0.013 + 2.1));
}

void main() {
    vec2 p = uv * size;
    vec2 away = p - origin;
    float d = length(away) + 64.0 * (wobble(p) - wobble(origin))
        + 46.0 * (noise(p / 34.0) - 0.5) + 22.0 * (noise(p / 12.0 + 7.0) - 0.5) + 9.0 * (noise(p / 3.5) - 0.5);
    // How long ago the fire was here; negative where it is still to come.
    float burnt = front - d;
    float flicker = 0.55 + 0.75 * noise(vec2(p.x / 22.0, p.y / 30.0 + time * 7.0));
    vec3 hot = vec3(1.0, 0.36, 0.07);
    if (burnt < 0.0) {
        // Heat shrinks the sheet towards what is left of it, then browns and chars it.
        float heat = smoothstep(-75.0, 0.0, burnt);
        vec2 pull = normalize(away + 0.001) * heat * heat * 9.0;
        vec3 c = was(p - pull);
        float grey = dot(c, vec3(0.3, 0.59, 0.11));
        c = mix(c, grey * vec3(0.72, 0.42, 0.22), smoothstep(-70.0, -22.0, burnt));
        c *= 1.0 - 0.94 * smoothstep(-36.0, -7.0, burnt + 8.0 * (noise(p / 6.0) - 0.5));
        c += vec3(0.30, 0.09, 0.01) * heat * heat * flicker;
        c += hot * exp(burnt / 2.6) * (0.8 + flicker);
        c += vec3(0.5, 0.42, 0.2) * exp(burnt / 1.1);
        OUT = vec4(min(c, 1.0), 1.0);
    } else {
        // Flakes of ash hang on for a moment, and the gap is lit by the edge.
        float flake = step(0.70 + burnt / 90.0, noise(p / 4.0 + 3.0)) * step(burnt, 26.0);
        vec3 light = hot * (exp(-burnt / 4.0) * 0.95 + exp(-burnt / 34.0) * 0.26) * flicker;
        vec3 ash = vec3(0.035, 0.03, 0.028) + hot * exp(-burnt / 9.0) * noise(p / 2.0 + time * 3.0);
        OUT = mix(vec4(min(light, 1.0), 0.0), vec4(min(ash, 1.0), 1.0), flake);
    }
}
";

/// `front` is how much of the sheet still lies flat. What lies flat does not move; the
/// roll comes over it from all sides.
const PAPER: &str = "
// 0 at the switch and 1 along the window's edge. The corners get round and the sides a
// little uneven on the way, and what is left in the end is a circle.
float level(vec2 p) {
    vec2 room = max(mix(origin, size - origin, step(0.0, p)), 1.0);
    vec2 a = abs(p) / room;
    float square = max(a.x, a.y);
    a *= a; a *= a;
    float l = mix(square, sqrt(sqrt(sqrt(dot(a, a)))), smoothstep(0.0, 0.25, 1.0 - front));
    float r = length(p);
    vec2 near = min(origin, size - origin);
    float circle = max(min(near.x, near.y), 30.0) * 1.3;
    l = r / max(mix(r / max(l, 1e-5), circle, smoothstep(0.85, 0.22, front)), 1e-3);
    return l * (1.0 + 0.10 * (noise(p / 150.0 + 40.0) - 0.5) * smoothstep(0.0, 0.12, 1.0 - front));
}

void main() {
    vec2 p = uv * size - origin;
    float l = level(p);
    vec2 slope = vec2(level(p + vec2(1.5, 0.0)) - level(p - vec2(1.5, 0.0)), level(p + vec2(0.0, 1.5)) - level(p - vec2(0.0, 1.5))) / 3.0;
    float steep = max(length(slope), 1e-4);
    vec2 away = slope / steep;
    float room = 1.0 / steep;
    // How far inside the outer side of the roll.
    float s = (front - l) * room;
    float rolled = (1.0 - front) * room;
    float thick = min(min(rolled * 0.3, 4.0 + 0.62 * sqrt(rolled)), front * room * 0.5);
    float begun = smoothstep(0.0, 8.0, thick);
    if (s < 0.0) {
        OUT = vec4(0.0, 0.0, 0.0, 0.6 * exp(s / (3.0 + thick * 0.55)) * begun);
        return;
    }
    vec3 fibre = vec3(1.0, 0.985, 0.95);
    vec3 back = vec3(0.91, 0.87, 0.78);
    // The torn end keeps its shape while it comes in.
    vec2 torn = normalize(p + 0.001) * 620.0;
    float lip = begun * min(thick, 17.0) * (0.15 + 0.8 * noise(torn / 31.0) + (0.5 * noise(torn / 9.0 + 5.0) + 0.25 * noise(torn / 3.0)) * smoothstep(40.0, 320.0, length(p)));
    float over = s - 2.0 * thick;
    vec3 c;
    if (over < 0.0) {
        float x = clamp(s / max(thick, 0.01) - 1.0, -1.0, 1.0);
        // Where this bit of paper lay before it was rolled up, so that the roll turns.
        vec2 q = p - away * (thick - thick * (3.1416 + asin(x)) - s);
        // Paper bends in flats rather than smoothly.
        float facet = (floor(x * 3.0 + 0.9 * noise(torn / 47.0)) + 0.5) / 3.0;
        float bent = clamp(mix(x, facet, 0.45), -1.0, 1.0);
        float light = 0.26 + 0.62 * sqrt(1.0 - bent * bent * 0.96) + 0.46 * bent * dot(-away, vec2(-0.5, -0.85));
        // Sharp little creases, and fibres.
        light *= 1.0 - 0.17 * exp(-abs(noise(q / 27.0) - 0.5) * 34.0) + 0.10 * exp(-abs(noise(q / 27.0 + 0.045) - 0.5) * 34.0);
        light *= 0.95 + 0.09 * noise(q / 1.5);
        // The torn end of the outer turn, and its shadow on the turn below.
        float end = (x + 0.42 - 0.55 * noise(torn / 38.0) - 0.22 * noise(torn / 8.0)) * thick;
        light *= 1.0 - 0.42 * exp(-max(end, 0.0) / 2.6) * step(0.0, end);
        c = mix(back, fibre * 1.06, smoothstep(-2.6, -0.6, end) * step(end, 0.0)) * light;
    } else if (over < lip) {
        float near = lip - over;
        c = back * mix(0.62, 0.98, smoothstep(0.0, 6.0, over));
        c = mix(fibre, c, smoothstep(0.8, 3.4, near + 1.5 * (noise(p / 2.0) - 0.5)));
    } else {
        c = was(p + origin);
        c *= 1.0 - 0.65 * exp(-(over - lip) / (2.0 + thick * 0.4)) * begun;
    }
    OUT = vec4(clamp(c, 0.0, 1.0), 1.0);
}
";

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn nothing_is_left_of_the_old_look() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(3840.0, 2160.0));
        for origin in [pos2(880.0, 420.0), window.max] {
            let reach = reach(window, origin);
            // The burning edge strays by at most this much, on either side of the switch.
            let stray = 2.0 * 64.0 + 23.0 + 11.0 + 4.5;
            assert!(front(BURNS, reach) > reach + stray);
        }
        assert_eq!(left(0.0), 1.0);
        assert!(left(ROLLS).abs() < 1e-6);
    }

    #[test]
    fn a_change_of_mind_runs_backwards() {
        let mut burn = Burn::default();
        assert!(!burn.look(false, false, 0.1));
        burn.light(false, pos2(0.0, 0.0));
        // The old look first, then the new one on top.
        assert!(!burn.look(true, false, 0.5));
        assert!(burn.look(true, true, 0.0));
        // The sparks are drawn then, and have to move all the same.
        assert_eq!(burn.dt, 0.5);
        burn.light(true, pos2(9.0, 9.0));
        assert!(!burn.look(false, false, 0.1));
        assert!(burn.fire.as_ref().is_some_and(|f| f.time < 0.4 && !f.paper));
        assert!(!burn.look(false, false, 0.5));
        assert!(burn.fire.is_none());
    }
}
