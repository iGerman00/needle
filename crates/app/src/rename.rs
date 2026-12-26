//! Renaming files from the list: one by hand, or many by writing their key and tempo
//! into the name.

use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui::{self, Align2, Id, InnerResponse, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use needle_core::{Mode, key::note_name, names};
use needle_library::rename;

use crate::app::{App, grouped, show_bpm};
use crate::deck;
use crate::motion::QUICK;
use crate::theme::*;
use crate::widgets::{self, Tip as _};

const LINE: f32 = 22.0;

/// A key or root note as it goes into a name.
struct Pitch {
    text: String,
    root: u8,
    mode: Option<Mode>,
}

struct Item {
    path: PathBuf,
    stem: String,
    /// With its dot.
    ext: String,
    key: Option<Pitch>,
    /// The same under the name the list shows, where that differs.
    shown: Option<Pitch>,
    bpm: Option<f32>,
}

/// What becomes of one file.
struct Step {
    to: PathBuf,
    stem: String,
    added: String,
    ext: String,
    changes: bool,
    wrong: Option<&'static str>,
}

/// The sheet on screen.
pub struct Renaming {
    items: Vec<Item>,
    /// The name being typed, for a single file.
    text: String,
    key: bool,
    bpm: bool,
    as_shown: bool,
    plan: Vec<Step>,
    /// At the last question.
    sure: bool,
    hush: bool,
    fresh: bool,
    /// Where the sheet begins, once it has a size. It stays there as its height changes.
    top: Option<f32>,
    shown: bool,
}

/// What to put after `stem`, leaving out anything it says already.
fn addition(stem: &str, key: Option<&Pitch>, bpm: Option<f32>) -> String {
    let says = names::parse(stem);
    let gap = if stem.contains('_') && !stem.contains(' ') { '_' } else { ' ' };
    let mut out = String::new();
    if let Some(k) = key
        && (says.root, says.mode) != (Some(k.root), k.mode)
        && !stem.split([' ', '_', '-', '(', ')', '[', ']']).any(|w| w == k.text)
    {
        out.push(gap);
        out += &k.text;
    }
    if let Some(b) = bpm
        && says.bpm.is_none_or(|s| (s - b).abs() >= 0.5)
    {
        out.push(gap);
        out += &show_bpm(b);
        out += "bpm";
    }
    out
}

impl Renaming {
    fn one(&self) -> bool {
        self.items.len() == 1
    }

    /// Work out every new name again. Looks at the disk, so only after a change.
    fn think(&mut self) {
        let mut seen = HashSet::new();
        self.plan = self.items.iter().map(|i| {
            let stem = if self.items.len() == 1 { self.text.trim().to_string() } else { i.stem.clone() };
            let key = if self.as_shown { i.shown.as_ref().or(i.key.as_ref()) } else { i.key.as_ref() };
            let added = addition(&stem, key.filter(|_| self.key), i.bpm.filter(|_| self.bpm));
            let full = format!("{stem}{added}");
            let to = i.path.with_file_name(format!("{full}{}", i.ext));
            let changes = full != i.stem;
            // Compared without capitals, as most disks do.
            let twice = !seen.insert(to.to_string_lossy().to_lowercase());
            let wrong = if !changes {
                None
            } else if let Some(why) = rename::unfit(&full) {
                Some(why)
            } else if twice || rename::taken(&i.path, &to) {
                Some("Another file here has this name")
            } else {
                None
            };
            Step { to, stem, added, ext: i.ext.clone(), changes, wrong }
        }).collect();
    }

    fn moves(&self) -> Vec<(PathBuf, PathBuf)> {
        self.items.iter().zip(&self.plan).filter(|(_, s)| s.changes && s.wrong.is_none()).map(|(i, s)| (i.path.clone(), s.to.clone())).collect()
    }
}

impl App {
    /// Show the key each sound would need to move to, or stop.
    pub fn aim(&mut self, target: Option<needle_core::Key>) {
        self.settings.target = target;
        if target.is_none() && self.sort.0 == crate::view::Column::Shift {
            self.sort = (crate::view::Column::Name, false);
        }
        self.redraw_list();
    }

    /// Rename this sound, or all picked ones when it is among them; without one, what is
    /// selected.
    pub fn ask_to_rename(&mut self, id: Option<u32>) {
        let ids = match id {
            Some(id) => self.targets(id),
            None if self.picked.is_empty() => self.selected.into_iter().collect(),
            None => self.rows.iter().copied().filter(|r| self.picked.contains(r)).collect(),
        };
        let (trust, notation) = (self.settings.trust_labels, self.settings.notation);
        let reading = self.reading();
        let items: Vec<Item> = ids.into_iter().filter_map(|i| self.entry(i)).filter_map(|e| {
            let a = e.status.ready();
            let pitch = |k: needle_core::Key| Pitch { text: k.show(notation), root: k.tonic, mode: Some(k.mode) };
            let real = a.and_then(|a| reading.key(a));
            let note = || a.and_then(|a| a.note(trust)).map(|n| Pitch { text: note_name(n.0, notation).into(), root: n.0, mode: None });
            Some(Item {
                // A name that is not text cannot be edited as text.
                stem: e.path.file_stem()?.to_str()?.to_string(),
                ext: e.path.extension().and_then(|x| x.to_str()).map_or(String::new(), |x| format!(".{x}")),
                path: e.path.clone(),
                key: real.map(pitch).or_else(note),
                shown: real.filter(|k| reading.shown(*k) != *k).map(|k| pitch(reading.shown(k))),
                bpm: a.and_then(|a| reading.tempo(a)).map(|t| t.0),
            })
        }).collect();
        if items.is_empty() {
            return;
        }
        let many = items.len() > 1;
        let mut r = Renaming { text: items[0].stem.clone(), items, key: many, bpm: many, as_shown: false, plan: Vec::new(), sure: false, hush: false, fresh: true, top: None, shown: false };
        r.think();
        self.renaming = Some(r);
    }

    /// While the sheet is up it has the keyboard to itself.
    pub fn rename_keys(&mut self, ctx: &egui::Context) {
        let (yes, no) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        if yes {
            self.rename_on();
        } else if no && let Some(r) = &mut self.renaming {
            if r.sure { r.sure = false } else { self.renaming = None }
        }
    }

    /// On to the warning, or past it.
    fn rename_on(&mut self) {
        let Some(r) = &mut self.renaming else { return };
        let moves = r.moves();
        if moves.is_empty() {
            return;
        }
        if self.settings.warn_renaming && !r.sure {
            r.sure = true;
            return;
        }
        if r.sure && r.hush {
            self.settings.warn_renaming = false;
        }
        self.renaming = None;
        if let Some(done) = self.rename(&moves, "Renamed") {
            self.renamed.push(done);
            self.undo_note = self.last_said();
        }
    }

    pub fn undo_rename(&mut self) {
        let Some(last) = self.renamed.pop() else { return };
        let back: Vec<(PathBuf, PathBuf)> = last.into_iter().rev().map(|(from, to)| (to, from)).collect();
        self.rename(&back, "Put back the name of");
    }

    /// Returns what was renamed, if anything.
    fn rename(&mut self, moves: &[(PathBuf, PathBuf)], did: &str) -> Option<Vec<(PathBuf, PathBuf)>> {
        let (done, failed) = rename::rename(moves);
        let kept = self.lib.follow(&done).and(self.aside.lib.follow(&done));
        for (from, to) in &done {
            if self.player.path.as_ref() == Some(from) {
                self.player.path = Some(to.clone());
            }
            if self.guessed.remove(from) {
                self.guessed.insert(to.clone());
            }
            for f in self.settings.folders.iter_mut().filter(|f| *f == from) {
                f.clone_from(to);
            }
        }
        self.names.clear();
        self.aside.names.clear();
        self.scroll_to_selected = true;
        self.redraw_list();
        let count = |n: usize| if n == 1 { "1 file".into() } else { format!("{} files", grouped(n)) };
        self.say(match (failed.first(), kept) {
            (Some((path, why)), _) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let rest = if failed.len() > 1 { format!(" and {} more", grouped(failed.len() - 1)) } else { String::new() };
                format!("{did} {}. Could not rename {name}{rest}: {why}", count(done.len()))
            }
            (None, Err(e)) => format!("{did} {}, but could not save corrections: {e}", count(done.len())),
            (None, Ok(())) => format!("{did} {}", count(done.len())),
        });
        (!done.is_empty()).then_some(done)
    }

    /// Draws the sheet over the list. It comes out of the selected row.
    pub fn rename_sheet(&mut self, ui: &Ui, list: Rect) {
        let ctx = ui.ctx();
        let from = if self.row_at.is_positive() { self.row_at } else { Rect::from_center_size(list.center(), vec2(80.0, 20.0)) };
        let row = ui.interact(from, Id::unique("renaming from"), Sense::empty());
        let dim = self.motion.to("renaming", self.renaming.is_some() as u8 as f32, QUICK).clamp(0.0, 1.0);
        if dim > 0.01 {
            ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::unique("renaming dim"))).rect_filled(ctx.content_rect(), 0, dark((dim * 110.0) as u8));
        }
        let mut answer = None;
        let shown = self.renaming.take().map(|mut r| {
            let width = (ctx.content_rect().width() - 56.0).min(420.0);
            let id = Id::unique("renaming sheet");
            let mut area = egui::Modal::default_area(id);
            if let Some(top) = r.top {
                area = area.anchor(Align2::CENTER_TOP, vec2(0.0, top));
            }
            let modal = egui::Modal::new(id).area(area).backdrop_color(egui::Color32::TRANSPARENT).show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                answer = if r.sure { self.rename_warning(ui, &mut r, width) } else { self.rename_form(ui, &mut r, width) };
            });
            // Its first frame only measures.
            if r.shown {
                r.top.get_or_insert(modal.response.rect.top() - ctx.content_rect().top());
            }
            r.shown = true;
            if modal.backdrop_response.clicked() {
                answer = Some(false);
            }
            self.renaming = Some(r);
            InnerResponse::new((), modal.response)
        });
        self.genie.pop(&mut self.motion, &row, shown);
        match answer {
            Some(true) => self.rename_on(),
            Some(false) => self.renaming = None,
            None => return,
        }
        ctx.request_repaint();
    }

    fn rename_form(&mut self, ui: &mut Ui, r: &mut Renaming, width: f32) -> Option<bool> {
        let title = if r.one() { "Rename this file".into() } else { format!("Rename {} files", grouped(r.items.len())) };
        ui.label(RichText::new(title).font(body(16.0)).color(LEGEND));
        let mut changed = false;
        if r.one() {
            let (field, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
            self.surface.well(ui.painter(), field, 5);
            let ext = ui.painter().text(pos2(field.right() - 12.0, field.center().y), Align2::RIGHT_CENTER, &r.items[0].ext, body(14.0), FAINT);
            let inner = Rect::from_min_max(field.min + vec2(12.0, 0.0), pos2(ext.left() - 6.0, field.bottom()));
            let id = Id::unique("new name");
            self.glyphs.look(&r.text);
            let edit = egui::TextEdit::singleline(&mut r.text).id(id).frame(egui::Frame::NONE).font(body(14.0)).align(Align2::LEFT_CENTER);
            let typed = ui.new_child(egui::UiBuilder::new().max_rect(inner)).put(inner, edit);
            // Asked until it is granted, which takes a frame or two for something new.
            if r.fresh {
                typed.request_focus();
                r.fresh = !typed.has_focus();
                // Selected, so typing replaces it.
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(r.text.chars().count()));
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), id);
                ui.ctx().request_repaint();
            }
            if typed.has_focus() {
                ui.painter().rect_stroke(field, 5, Stroke::new(1.5, LAMP.gamma_multiply(0.8)), StrokeKind::Inside);
            }
            changed |= typed.changed();
        }
        ui.horizontal(|ui| {
            let size = vec2((width - 8.0) / 2.0, 28.0);
            let keys = r.items.iter().any(|i| i.key.is_some());
            let tempos = r.items.iter().any(|i| i.bpm.is_some());
            for (on, any, name, tip) in [(&mut r.key, keys, "Add key", "Writes the detected key after the name"), (&mut r.bpm, tempos, "Add tempo", "Writes the detected tempo after the name")] {
                ui.add_enabled_ui(any, |ui| {
                    if widgets::lamp_button(ui, &mut self.motion, size, name, *on && any, LAMP).tip(tip).clicked() {
                        *on = !*on;
                        changed = true;
                    }
                });
            }
        });
        // Real keys go into names unless asked otherwise, as others may read them.
        // Greyed out rather than gone without a key, so the sheet keeps its size.
        if r.items.iter().any(|i| i.shown.is_some()) {
            ui.add_enabled_ui(r.key, |ui| {
                changed |= deck::switch(ui, &mut self.motion, width, &mut r.as_shown, "Use keys as the list shows them").tip("Off, a name gets the key that was detected rather than its relative.").changed();
            });
        }
        if changed {
            r.think();
        }
        let ready = r.moves().len();
        if !r.one() {
            let height = (r.plan.len() as f32 * LINE + 12.0).min((ui.ctx().content_rect().height() - 270.0).clamp(66.0, 232.0));
            let (well, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            self.surface.well(ui.painter(), well, 5);
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(well.shrink2(vec2(10.0, 6.0))));
            inside.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("new names").auto_shrink(false).show_rows(&mut inside, LINE, r.plan.len(), |ui, rows| {
                for step in &r.plan[rows] {
                    self.glyphs.look(&step.stem);
                    preview(ui, step);
                }
            });
            let same = r.plan.iter().filter(|s| !s.changes).count();
            let bad = r.plan.len() - ready - same;
            let mut notes = Vec::new();
            if same > 0 {
                notes.push(if same == 1 { "1 stays as it is".into() } else { format!("{} stay as they are", grouped(same)) });
            }
            if bad > 0 {
                notes.push(format!("{} can’t be renamed", grouped(bad)));
            }
            ui.label(RichText::new(if notes.is_empty() { "Every name above changes".into() } else { notes.join(", ") }).color(QUIET).size(12.5));
        } else if let Some(step) = r.plan.first() {
            // Always there, so the sheet keeps its size.
            if let Some(why) = step.wrong {
                let (line, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
                ui.painter().text(line.left_center(), Align2::LEFT_CENTER, why, body(12.5), LAMP);
            } else {
                let (line, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
                draw_name(ui, line, step);
            }
        }
        ui.add_space(2.0);
        let mut answer = None;
        ui.horizontal(|ui| {
            let size = vec2((width - 8.0) / 2.0, 32.0);
            if widgets::lamp_button(ui, &mut self.motion, size, "Cancel", false, LAMP).clicked() {
                answer = Some(false);
            }
            ui.add_enabled_ui(ready > 0, |ui| {
                let text = if r.one() { "Rename".into() } else { format!("Rename {}", grouped(ready)) };
                if widgets::lamp_button(ui, &mut self.motion, size, &text, ready > 0, LAMP).clicked() {
                    answer = Some(true);
                }
            });
        });
        answer
    }

    fn rename_warning(&mut self, ui: &mut Ui, r: &mut Renaming, width: f32) -> Option<bool> {
        let n = r.moves().len();
        let (title, text) = if n == 1 {
            ("Projects may lose this file".to_string(), "A project in your DAW that uses it looks for the old name, and may report it missing. You can undo this until you quit Needle.")
        } else {
            (format!("Projects may lose these {} files", grouped(n)), "Projects in your DAW that use them look for the old names, and may report them missing. You can undo this until you quit Needle.")
        };
        ui.label(RichText::new(title).font(body(16.0)).color(LEGEND));
        ui.label(RichText::new(text).color(QUIET));
        deck::switch(ui, &mut self.motion, width, &mut r.hush, "Don’t remind me again");
        ui.add_space(2.0);
        let mut answer = None;
        ui.horizontal(|ui| {
            let size = vec2((width - 8.0) / 2.0, 32.0);
            if widgets::lamp_button(ui, &mut self.motion, size, "Back", false, LAMP).clicked() {
                r.sure = false;
            }
            if widgets::lamp_button(ui, &mut self.motion, size, "Rename", true, LAMP).clicked() {
                answer = Some(true);
            }
        });
        answer
    }
}

fn preview(ui: &mut Ui, step: &Step) {
    let (line, r) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, LINE), Sense::hover());
    draw_name(ui, line, step);
    if let Some(why) = step.wrong {
        r.tip(why);
    }
}

/// The new name with what was added lit. One too long loses its beginning, as the
/// change is at the end.
fn draw_name(ui: &Ui, line: Rect, step: &Step) {
    let format = |c| egui::TextFormat::simple(body(13.0), c);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let ink = if step.changes && step.wrong.is_none() { LEGEND } else { FAINT };
    job.append(&step.stem, 0.0, format(ink));
    job.append(&step.added, 0.0, format(if step.wrong.is_some() { FAINT } else { LAMP }));
    job.append(&step.ext, 0.0, format(FAINT));
    if let Some(why) = step.wrong {
        job.append(why, 10.0, format(LAMP));
    }
    let g = ui.painter().layout_job(job);
    let x = if g.size().x > line.width() { line.right() - g.size().x } else { line.left() };
    ui.painter().with_clip_rect(line.intersect(ui.clip_rect())).galley(pos2(x, line.center().y - g.size().y / 2.0), g, LEGEND);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_each_thing_once() {
        let key = |text: &str, root, mode| Pitch { text: text.into(), root, mode };
        let gsm = key("G#m", 8, Some(Mode::Minor));
        assert_eq!(addition("pad 03", Some(&gsm), Some(120.0)), " G#m 120bpm");
        assert_eq!(addition("big_pad", Some(&gsm), Some(127.9)), "_G#m_127.9bpm");
        assert_eq!(addition("pad 128 G#min", Some(&gsm), Some(128.0)), "");
        assert_eq!(addition("pad Am", Some(&gsm), None), " G#m");
        assert_eq!(addition("pad 8A", Some(&key("8A", 9, Some(Mode::Minor))), None), "");
        assert_eq!(addition("Kick 1", Some(&key("C", 0, None)), None), " C");
        // What is written is what is read back, and writing it again adds nothing.
        for stem in ["pad 03", "big_pad", "Bass G 90", "Конец", "A Loop"] {
            let full = format!("{stem}{}", addition(stem, Some(&gsm), Some(140.0)));
            let says = names::parse(&full);
            assert_eq!((says.root, says.mode, says.bpm), (Some(8), Some(Mode::Minor), Some(140.0)), "{full}");
            assert_eq!(addition(&full, Some(&gsm), Some(140.0)), "");
        }
    }
}
