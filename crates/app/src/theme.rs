//! Colours, type and the painted-metal surface.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter, Rect, Shape,
    Stroke, StrokeKind, TextureHandle, TextureOptions, TextureWrapMode, epaint::Vertex, pos2, vec2,
};

/// Powder-coated faceplate.
pub const PLATE: Color32 = Color32::from_rgb(0x48, 0x4C, 0x4D);
/// Recessed areas: the list, fields, tracks.
pub const WELL: Color32 = Color32::from_rgb(0x23, 0x26, 0x28);
/// Printed legends.
pub const LEGEND: Color32 = Color32::from_rgb(0xEC, 0xE9, 0xDF);
pub const QUIET: Color32 = Color32::from_rgb(0xAE, 0xB1, 0xAB);
pub const FAINT: Color32 = Color32::from_rgb(0x7C, 0x81, 0x7E);
/// Button caps.
pub const CAP: Color32 = Color32::from_rgb(0x62, 0x66, 0x66);
/// Lit lamp.
pub const LAMP: Color32 = Color32::from_rgb(0xF3, 0xBE, 0x57);
/// The play button, lit.
pub const PLAY: Color32 = Color32::from_rgb(0x9A, 0xD0, 0x7E);
/// Meter card under its bulb.
pub const PAPER: Color32 = Color32::from_rgb(0xF2, 0xDF, 0xAE);
pub const INK: Color32 = Color32::from_rgb(0x27, 0x23, 0x1D);
pub const RED: Color32 = Color32::from_rgb(0xC4, 0x43, 0x33);
pub const BLUE: Color32 = Color32::from_rgb(0x4C, 0x84, 0xB8);
pub const GREEN: Color32 = Color32::from_rgb(0x5B, 0x9A, 0x62);

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

pub fn shade(c: Color32, amount: f32) -> Color32 {
    if amount >= 0.0 { mix(c, Color32::WHITE, amount) } else { mix(c, Color32::BLACK, -amount) }
}

pub fn dark(alpha: u8) -> Color32 {
    Color32::from_black_alpha(alpha)
}

pub fn light(alpha: u8) -> Color32 {
    Color32::from_white_alpha(alpha)
}

/// Knob-cap colour for an hour on the key wheel. Neighbouring hours mix, so they
/// sit next to each other in hue.
pub fn hour_color(hour: u8, minor: bool) -> Color32 {
    let h = (hour as f32 - 1.0) / 12.0 * std::f32::consts::TAU + 2.6;
    // A circle in OKLab keeps every hour equally bright.
    let (l, c) = if minor { (0.60, 0.105) } else { (0.71, 0.10) };
    let (a, b) = (c * h.cos(), c * h.sin());
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let enc = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        ((if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    };
    Color32::from_rgb(
        enc(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        enc(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_),
        enc(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
    )
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Condensed face for legends, values and anything in columns.
pub fn legend(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("legend".into()))
}

pub struct Surface {
    grain: TextureHandle,
}

impl Surface {
    pub fn install(ctx: &egui::Context) -> Self {
        install_fonts(ctx, false);
        let mut style = egui::Style { visuals: egui::Visuals::dark(), ..Default::default() };
        let v = &mut style.visuals;
        v.panel_fill = PLATE;
        v.window_fill = shade(PLATE, -0.12);
        v.window_stroke = Stroke::new(1.0, dark(120));
        v.window_corner_radius = CornerRadius::same(7);
        v.menu_corner_radius = CornerRadius::same(6);
        v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: dark(110) };
        v.extreme_bg_color = WELL;
        v.override_text_color = Some(LEGEND);
        v.selection.bg_fill = LAMP.gamma_multiply(0.38);
        v.selection.stroke = Stroke::new(1.0, LEGEND);
        v.hyperlink_color = LAMP;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
            w.corner_radius = CornerRadius::same(4);
            w.expansion = 0.0;
        }
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        v.widgets.inactive.bg_fill = WELL;
        v.widgets.hovered.weak_bg_fill = light(22);
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.active.weak_bg_fill = light(34);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, light(20));
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(9.0, 5.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.35;
        for (name, size) in [(egui::TextStyle::Body, 13.5), (egui::TextStyle::Button, 13.5), (egui::TextStyle::Small, 11.5), (egui::TextStyle::Heading, 20.0)] {
            style.text_styles.insert(name, body(size));
        }
        ctx.set_theme(egui::Theme::Dark);
        ctx.set_style_of(egui::Theme::Dark, style);
        Self { grain: ctx.load_texture("grain", grain(), TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::LINEAR }) }
    }

    /// Speckle of powder coat over whatever is already painted in `rect`.
    pub fn grain(&self, p: &Painter, rect: Rect, strength: f32) {
        let mut m = Mesh::with_texture(self.grain.id());
        // One texel per physical pixel keeps it crisp at any scale factor.
        let k = p.pixels_per_point() / GRAIN as f32;
        let c = Color32::WHITE.gamma_multiply(strength);
        for pos in [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()] {
            m.vertices.push(Vertex { pos, uv: pos2(pos.x * k, pos.y * k), color: c });
        }
        m.indices = vec![0, 1, 2, 0, 2, 3];
        p.add(Shape::mesh(m));
    }

    pub fn plate(&self, p: &Painter, rect: Rect) {
        gradient(p, rect, shade(PLATE, 0.045), shade(PLATE, -0.05));
        self.grain(p, rect, 1.0);
    }

    /// A panel milled into the plate, with its lower lip catching the light.
    pub fn well(&self, p: &Painter, rect: Rect, radius: u8) {
        let r = CornerRadius::same(radius);
        p.rect_filled(rect.translate(vec2(0.0, 1.0)), r, light(26));
        p.rect_filled(rect, r, WELL);
        p.rect_stroke(rect, r, Stroke::new(1.0, dark(110)), StrokeKind::Inside);
        let top = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(rect.width() - 2.0, 7.0));
        gradient(p, top.shrink2(vec2(radius as f32 * 0.5, 0.0)), dark(70), dark(0));
    }
}

pub fn gradient(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(rect.left_top(), top);
    m.colored_vertex(rect.right_top(), top);
    m.colored_vertex(rect.right_bottom(), bottom);
    m.colored_vertex(rect.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

const GRAIN: usize = 192;

fn grain() -> ColorImage {
    let mut seed = 0x9E37_79B9u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 - 0.5
    };
    let fine: Vec<f32> = (0..GRAIN * GRAIN).map(|_| next()).collect();
    let at = |x: usize, y: usize| fine[(y % GRAIN) * GRAIN + x % GRAIN];
    let pixels = (0..GRAIN * GRAIN)
        .map(|i| {
            let (x, y) = (i % GRAIN, i / GRAIN);
            // Fine speckle plus a slightly larger orange-peel texture.
            let mut peel = 0.0;
            for dy in 0..3 {
                for dx in 0..3 {
                    peel += at(x + dx + 7, y + dy + 7);
                }
            }
            let v = at(x, y) * 0.62 + peel / 9.0 * 1.5;
            let a = (v.abs() * 34.0).min(30.0) as u8;
            if v > 0.0 { Color32::from_white_alpha(a / 2) } else { Color32::from_black_alpha(a) }
        })
        .collect();
    ColorImage::new([GRAIN, GRAIN], pixels)
}

/// `wide` also loads a system font for Chinese, Japanese and Korean names. They
/// are tens of megabytes, so only when such a name turns up.
pub fn install_fonts(ctx: &egui::Context, wide: bool) {
    let mut f = FontDefinitions::empty();
    let mut add = |name: &str, data: FontData| {
        f.font_data.insert(name.into(), Arc::new(data));
    };
    add("body", FontData::from_static(include_bytes!("../assets/FiraSans-Regular.otf")));
    add("legend", FontData::from_static(include_bytes!("../assets/RobotoCondensed-Medium.ttf")));
    let mut tail = Vec::new();
    if wide {
        const PLACES: &[&str] = &[
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/PingFang.ttc",
            "C:\\Windows\\Fonts\\msyh.ttc",
            "C:\\Windows\\Fonts\\YuGothR.ttc",
            "C:\\Windows\\Fonts\\malgun.ttf",
        ];
        for (i, bytes) in PLACES.iter().filter_map(|p| std::fs::read(p).ok()).take(2).enumerate() {
            let name = format!("wide{i}");
            add(&name, FontData::from_owned(bytes));
            tail.push(name);
        }
    }
    let family = |first: &str, second: &str| [first.to_string(), second.to_string()].into_iter().chain(tail.clone()).collect::<Vec<_>>();
    f.families.insert(FontFamily::Proportional, family("body", "legend"));
    f.families.insert(FontFamily::Monospace, family("legend", "body"));
    f.families.insert(FontFamily::Name("legend".into()), family("legend", "body"));
    ctx.set_fonts(f);
}
