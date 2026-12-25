//! Taking single sounds out of the library, after asking.

use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui::{self, Id, InnerResponse, Key, Modifiers, Rect, RichText, Sense, Ui, vec2};

use crate::app::{App, grouped};
use crate::motion::QUICK;
use crate::theme::{LAMP, LEGEND, QUIET, body, dark};
use crate::view::Column;
use crate::widgets;

const WIDTH: f32 = 316.0;

impl App {
    /// Remove this sound, or all picked ones when it is among them; without one, what is
    /// selected. The library asks first. Check only ever held them for a look.
    pub fn ask_to_remove(&mut self, id: Option<u32>) {
        let ids = match id {
            Some(id) => self.targets(id),
            None if self.picked.is_empty() => self.selected.into_iter().collect(),
            None => self.rows.iter().copied().filter(|r| self.picked.contains(r)).collect(),
        };
        let paths: Vec<PathBuf> = ids.into_iter().filter_map(|i| Some(self.entry(i)?.path.clone())).collect();
        if paths.is_empty() {
            return;
        }
        if self.settings.checking {
            self.remove(&paths);
        } else {
            self.leaving = Some(paths);
        }
    }

    /// While the question is up it has the keyboard to itself.
    pub fn answer_keys(&mut self, ctx: &egui::Context) {
        let (yes, no) = ctx.input_mut(|i| {
            let answer = (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape));
            i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Copy | egui::Event::Cut));
            answer
        });
        if no {
            self.leaving = None;
        } else if yes && let Some(paths) = self.leaving.take() {
            self.remove(&paths);
        }
    }

    /// Draws the question over the list. It comes out of the selected row.
    pub fn confirm_removal(&mut self, ui: &Ui, list: Rect) {
        let ctx = ui.ctx();
        let from = if self.row_at.is_positive() { self.row_at } else { Rect::from_center_size(list.center(), vec2(80.0, 20.0)) };
        let row = ui.interact(from, Id::unique("leaving from"), Sense::empty());
        let dim = self.motion.to("leaving", self.leaving.is_some() as u8 as f32, QUICK).clamp(0.0, 1.0);
        if dim > 0.01 {
            ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::unique("leaving dim"))).rect_filled(ctx.content_rect(), 0, dark((dim * 110.0) as u8));
        }
        let mut answer = None;
        let shown = self.leaving.clone().map(|paths| {
            let modal = egui::Modal::new(Id::unique("leaving question")).backdrop_color(egui::Color32::TRANSPARENT).show(ctx, |ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let what = match paths.as_slice() {
                    [one] => format!("Remove “{}” from the library?", short(&one.file_stem().unwrap_or_default().to_string_lossy())),
                    many => format!("Remove {} sounds from the library?", grouped(many.len())),
                };
                ui.label(RichText::new(what).font(body(16.0)).color(LEGEND));
                ui.label(RichText::new(if paths.len() == 1 { "The file stays on your disk. Add it again to bring it back." } else { "The files stay on your disk. Add them again to bring them back." }).color(QUIET));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let size = vec2((WIDTH - 8.0) / 2.0, 32.0);
                    if widgets::lamp_button(ui, &mut self.motion, size, "Cancel", false, LAMP).clicked() {
                        answer = Some(false);
                    }
                    if widgets::lamp_button(ui, &mut self.motion, size, "Remove", true, LAMP).clicked() {
                        answer = Some(true);
                    }
                });
            });
            if modal.backdrop_response.clicked() {
                answer = Some(false);
            }
            InnerResponse::new((), modal.response)
        });
        self.genie.pop(&mut self.motion, &row, shown);
        if let Some(yes) = answer
            && let Some(paths) = self.leaving.take()
        {
            if yes {
                self.remove(&paths);
            }
            ctx.request_repaint();
        }
    }

    fn remove(&mut self, paths: &[PathBuf]) {
        let gone: HashSet<usize> = paths.iter().filter_map(|p| self.lib.find(p)).collect();
        if gone.is_empty() {
            return;
        }
        let path_of = |id: Option<u32>| id.filter(|i| !gone.contains(&(*i as usize))).and_then(|i| Some(self.entry(i)?.path.clone()));
        // Selection moves to the next sound that stays, or the one before.
        let kept = |r: &&u32| !gone.contains(&(**r as usize));
        let next = match self.selected.and_then(|s| self.rows.iter().position(|r| *r == s)) {
            Some(at) => path_of(self.rows[at..].iter().find(kept).or_else(|| self.rows[..at].iter().rev().find(kept)).copied()),
            None => path_of(self.selected),
        };
        let like = path_of(self.like);
        let matched = path_of(self.matched.as_ref().map(|m| m.id));
        if self.player.path.as_ref().is_some_and(|p| paths.contains(p)) {
            self.player.stop();
        }
        if !self.settings.checking {
            let singles: HashSet<&PathBuf> = gone.iter().map(|&i| &self.lib.entries[i]).filter(|e| e.single).map(|e| &e.path).collect();
            self.settings.folders.retain(|f| !singles.contains(f));
        }
        let ids: Vec<usize> = gone.iter().copied().collect();
        let saved = self.lib.remove(&ids);

        // Entry numbers have shifted; paths have not.
        let now = |p: Option<PathBuf>| p.and_then(|p| self.lib.find(&p)).map(|i| i as u32);
        let (next, like, matched) = (now(next), now(like), now(matched));
        self.selected = next;
        self.like = like;
        match (matched, &mut self.matched) {
            (Some(id), Some(m)) => m.id = id,
            _ => self.matched = None,
        }
        if self.like.is_none() && self.sort.0 == Column::Likeness {
            self.sort = (Column::Name, false);
        }
        self.picked.clear();
        self.asked.clear();
        self.names.clear();
        self.scroll_to_selected = true;
        self.redraw_list();
        match saved {
            Err(e) => self.say(format!("Could not save the change, so they will be back next time: {e}")),
            Ok(()) if self.settings.checking => {}
            Ok(()) => self.say(if ids.len() == 1 { "Removed from the library".into() } else { format!("Removed {} sounds from the library", grouped(ids.len())) }),
        }
        self.rearrange();
    }
}

fn short(name: &str) -> String {
    if name.chars().count() <= 60 { name.into() } else { name.chars().take(59).chain(['…']).collect() }
}
