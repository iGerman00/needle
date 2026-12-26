//! The index card with what is written inside the file, and its cover picture.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Align2, Color32, ColorImage, CornerRadius, Rect, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2};
use needle_core::Tags;

use crate::app::App;
use crate::motion::SMOOTH;
use crate::theme::*;
use crate::widgets::Tip as _;

/// The cover of the selected sound. Fetched beside the window, one at a time.
#[derive(Default)]
pub struct Cover {
    path: Option<PathBuf>,
    coming: Option<Receiver<Option<ColorImage>>>,
    texture: Option<TextureHandle>,
}

/// Longest side of a cover on screen, in pixels.
const SIDE: u32 = 256;

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8000);
    limits.max_image_height = Some(8000);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    // Cut square, as sleeves are.
    let side = picture.width().min(picture.height());
    let square = picture.crop_imm((picture.width() - side) / 2, (picture.height() - side) / 2, side, side);
    let small = square.thumbnail_exact(SIDE, SIDE).to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([SIDE as usize; 2], small.as_raw()))
}

impl Cover {
    pub fn want(&mut self, ctx: &egui::Context, path: Option<&Path>) {
        if let Some(rx) = &self.coming {
            // Skipping through a list waits for the current one rather than piling up.
            let Ok(got) = rx.try_recv() else { return };
            self.coming = None;
            self.texture = got.map(|i| ctx.load_texture("cover", i, TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))));
        }
        if self.path.as_deref() == path {
            return;
        }
        self.path = path.map(Path::to_path_buf);
        self.texture = None;
        let Some(path) = self.path.clone() else { return };
        let (tx, rx) = channel();
        self.coming = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let picture = std::panic::catch_unwind(|| decode(&needle_core::tags::cover(&path)?)).ok().flatten();
            let _ = tx.send(picture);
            ctx.request_repaint();
        });
    }

    pub fn of(&self, path: &Path) -> Option<&TextureHandle> {
        self.texture.as_ref().filter(|_| self.coming.is_none() && self.path.as_deref() == Some(path))
    }
}

impl App {
    /// Slides out of a slot when a sound with something to say is selected.
    pub fn tag_card(&mut self, ui: &mut Ui, width: f32, path: &Path, tags: &Tags) {
        [&tags.title, &tags.artist, &tags.album, &tags.genre, &tags.label, &tags.composer, &tags.comment].into_iter().flatten().for_each(|t| self.glyphs.look(t));
        let mut lines: Vec<(&str, &String, bool)> = Vec::new();
        for (name, value, finds) in [
            ("Artist", &tags.artist, true),
            ("Album", &tags.album, true),
            ("Genre", &tags.genre, true),
            ("Year", &tags.year, false),
            ("Label", &tags.label, true),
            ("Composer", &tags.composer, true),
            ("Note", &tags.comment, false),
        ] {
            // Packs like to repeat themselves.
            if let Some(v) = value
                && Some(v) != tags.title.as_ref()
                && !lines.iter().any(|l| l.1 == v)
            {
                lines.push((name, v, finds));
            }
        }
        let cover = self.cover.of(path).map(|t| t.id());
        if tags.title.is_none() && lines.is_empty() {
            return;
        }
        const LINE: f32 = 21.0;
        const TOP: f32 = 31.0;
        let art = if tags.cover { 74.0 } else { 0.0 };
        let height = (TOP + lines.len() as f32 * LINE + 10.0).max(if tags.cover { art + 20.0 } else { 0.0 });
        let out = self.motion.from(("card", path), 0.0, 1.0, SMOOTH);
        let (area, _) = ui.allocate_exact_size(vec2(width, 8.0 + height + 6.0), Sense::hover());
        let slot = Rect::from_min_size(area.min, vec2(width, 5.0));
        if !flat() {
            self.surface.well(ui.painter(), slot, 2);
        }
        let mouth = Rect::from_min_max(pos2(area.left() - 4.0, slot.center().y), area.max + vec2(4.0, 6.0));
        let p = &ui.painter().with_clip_rect(mouth.intersect(ui.clip_rect()));
        let card = Rect::from_min_size(pos2(area.left() + 6.0, slot.center().y - (1.0 - out) * (height + 4.0)), vec2(width - 12.0, height + 4.0));
        let drawn = p.add(Shape::Noop);
        if !flat() {
            p.add(egui::Shadow { offset: [0, 3], blur: 8, spread: 0, color: dark(120) }.as_shape(card, CornerRadius::same(2)));
        }
        let paper = sheet();
        p.rect_filled(card, 2, paper);
        self.surface.grain(p, card, 0.5);
        gradient(p, Rect::from_min_size(card.min, vec2(card.width(), 9.0)), dark(70), dark(0));

        let left = card.left() + 11.0;
        let right = card.right() - 11.0 - if art > 0.0 { art + 9.0 } else { 0.0 };
        let write = |text: &str, x: f32, y: f32, size: f32, ink: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.into(), body(size), ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(right - x);
            let g = p.layout_job(job);
            let cut = g.elided;
            p.galley(pos2(x, y - g.size().y / 2.0), g, ink);
            cut
        };
        let rule = card.top() + TOP;
        p.hline(card.left()..=right, rule, Stroke::new(1.0, RED.gamma_multiply(0.7)));
        let title = tags.title.as_deref().unwrap_or("Written in the file");
        if write(title, left, rule - 11.5, 14.5, print()) {
            ui.interact(Rect::from_min_max(card.min, pos2(right, rule)), egui::Id::unique("card title"), Sense::hover()).tip(title);
        }
        let mut find = None;
        for (i, (name, value, finds)) in lines.iter().enumerate() {
            let y = rule + (i as f32 + 0.5) * LINE;
            p.hline(card.left()..=right, y + LINE / 2.0, Stroke::new(1.0, BLUE.gamma_multiply(0.28)));
            p.text(pos2(left, y + 1.0), Align2::LEFT_CENTER, *name, legend(11.5), print().gamma_multiply(0.62));
            let row = Rect::from_min_max(pos2(left, y - LINE / 2.0), pos2(right, y + LINE / 2.0));
            let r = ui.interact(row.intersect(mouth), egui::Id::unique(("card", i)), if *finds { Sense::click() } else { Sense::hover() });
            let ink = if *finds && r.hovered() { shade(RED, -0.2) } else { print() };
            let cut = write(value, left + 52.0, y + 1.0, 13.0, ink);
            if *finds {
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Find {value}")));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).tip(format!("Find “{value}”")).clicked() {
                    find = Some((*value).clone());
                }
            } else if cut {
                r.tip(*value);
            }
        }
        if art > 0.0 {
            let spot = Rect::from_min_size(pos2(card.right() - 9.0 - art, card.top() + 13.0), vec2(art, art));
            p.rect_filled(spot.expand(2.0), 1, Color32::from_rgb(0xFB, 0xF8, 0xF0));
            p.rect_filled(spot, 0, shade(crate::theme::paper(), -0.25));
            let shown = self.motion.to(("art", path), cover.is_some() as u8 as f32, SMOOTH).clamp(0.0, 1.0);
            if let Some(id) = cover {
                p.image(id, spot, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(shown));
            }
            // Glossy print.
            p.add(Shape::convex_polygon(vec![spot.left_top(), spot.right_top(), pos2(spot.right(), spot.top() + art * 0.3), pos2(spot.left(), spot.top() + art * 0.62)], light(30), Stroke::NONE));
            p.rect_stroke(spot.expand(2.0), 1, Stroke::new(0.8, dark(70)), egui::StrokeKind::Outside);
        }
        // A flat card has no paper to crumple.
        if !flat() {
            self.litter.keep(p, drawn, path, card, ui.clip_rect(), self.cover.of(path).cloned(), out);
        }
        if let Some(text) = find {
            self.filter.text = text;
            self.refilter();
        }
    }
}
