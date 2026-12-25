//! Letters the built-in fonts lack. Names and tags come in every script, so when an
//! unknown character is about to be shown, a system font that has it is looked up
//! beside the window. Most people never need one, and they can be large.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, FontData};
use fontdb::{Database, FaceInfo, Style};

use crate::theme::{BUNDLED, install_fonts};

pub type Extra = (String, Arc<FontData>);

#[derive(Default)]
pub struct Glyphs {
    seen: HashSet<char>,
    fresh: BTreeSet<char>,
    coming: Option<Receiver<Vec<Extra>>>,
    extras: Vec<Extra>,
}

/// Tried first, in this order. A search by coverage alone ends in odd places.
const GOOD: &[&str] = &[
    "Noto Sans CJK JP", "Hiragino Sans", "Hiragino Kaku Gothic ProN", "Yu Gothic UI", "Yu Gothic", "Meiryo", "Source Han Sans", "Noto Sans JP", "IPAGothic",
    "Microsoft YaHei", "PingFang SC", "Hiragino Sans GB", "WenQuanYi Micro Hei", "Droid Sans Fallback",
    "Malgun Gothic", "Apple SD Gothic Neo", "Nanum Gothic",
    "Segoe UI", "Segoe UI Symbol", "Leelawadee UI", "Nirmala UI", "Arial Unicode MS", "Apple Symbols", "Helvetica Neue", "Noto Sans", "Noto Sans Symbols", "Noto Sans Symbols 2", "DejaVu Sans",
];
/// Enough for a library in many scripts, without loading every font there is.
const MOST: usize = 8;

impl Glyphs {
    /// Call with any text that did not come from Needle itself.
    pub fn look(&mut self, text: &str) {
        if text.is_ascii() {
            return;
        }
        for c in text.chars().filter(|c| *c > '\u{24F}' && !c.is_control() && !c.is_whitespace()) {
            if self.seen.insert(c) {
                self.fresh.insert(c);
            }
        }
    }

    /// Once a frame: start a search for what is new, and take in what was found.
    pub fn tend(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.coming {
            let Ok(found) = rx.try_recv() else { return };
            self.coming = None;
            if !found.is_empty() {
                self.extras.extend(found);
                install_fonts(ctx, &self.extras);
                ctx.request_repaint();
            }
        }
        if self.fresh.is_empty() {
            return;
        }
        let mut wanted = std::mem::take(&mut self.fresh);
        let have = self.extras.clone();
        let (tx, rx) = channel();
        self.coming = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                BUNDLED.iter().for_each(|data| strike(&mut wanted, data, 0));
                have.iter().for_each(|(_, f)| strike(&mut wanted, (*f.font).as_ref(), f.index));
                if wanted.is_empty() || have.len() >= MOST { Vec::new() } else { search(wanted, MOST - have.len()) }
            }));
            let _ = tx.send(found.unwrap_or_default());
            ctx.request_repaint();
        });
    }
}

struct Ink;

impl ttf_parser::OutlineBuilder for Ink {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}

/// Whether the font can draw `c`. Colour emoji fonts hold pictures, which do not count.
fn draws(face: &ttf_parser::Face, c: char) -> bool {
    face.glyph_index(c).is_some_and(|g| face.outline_glyph(g, &mut Ink).is_some())
}

fn strike(wanted: &mut BTreeSet<char>, data: &[u8], index: u32) {
    if let Ok(face) = ttf_parser::Face::parse(data, index) {
        wanted.retain(|c| !draws(&face, *c));
    }
}

/// Lower is better; none for fonts that would look out of place.
fn rank(f: &FaceInfo) -> Option<usize> {
    if f.style != Style::Normal || !(300..=500).contains(&f.weight.0) {
        return None;
    }
    let names = || f.families.iter().map(|n| n.0.as_str());
    if let Some(i) = GOOD.iter().position(|g| names().any(|n| n == *g)) {
        return Some(i);
    }
    let odd = ["Unifont", "LastResort", "Last Resort", "Emoji", "Icons", "Nerd Font"];
    if names().any(|n| odd.iter().any(|o| n.contains(o))) {
        return None;
    }
    let plain = names().any(|n| n.starts_with("Noto Sans")) as usize;
    Some(GOOD.len() + 2 - 2 * plain + f.monospaced as usize)
}

fn search(mut wanted: BTreeSet<char>, most: usize) -> Vec<Extra> {
    let mut db = Database::new();
    db.load_system_fonts();
    let mut faces: Vec<_> = db.faces().filter_map(|f| Some((rank(f)?, f.weight.0.abs_diff(400), f.id))).collect();
    faces.sort_by_key(|f| (f.0, f.1));
    let mut out: Vec<Extra> = Vec::new();
    for (_, _, id) in faces {
        if wanted.is_empty() || out.len() == most {
            break;
        }
        let before = wanted.len();
        db.with_face_data(id, |data, index| {
            strike(&mut wanted, data, index);
            if wanted.len() < before {
                let mut font = FontData::from_owned(data.to_vec());
                font.index = index;
                out.push((format!("system {id}"), Arc::new(font)));
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_fonts_cover_cyrillic_but_not_kana() {
        let mut wanted: BTreeSet<char> = "Яв東・♡".chars().collect();
        BUNDLED.iter().for_each(|d| strike(&mut wanted, d, 0));
        assert!(!wanted.contains(&'Я') && wanted.contains(&'東') && wanted.contains(&'・'));
    }

    #[test]
    fn only_strange_text_starts_a_search() {
        let mut g = Glyphs::default();
        g.look("Café Loop 128 BPM");
        assert!(g.fresh.is_empty());
        g.look("東方");
        g.look("東");
        assert_eq!(g.fresh.len(), 2);
    }
}
