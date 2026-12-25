//! Putting right what was detected wrong. Every reading is its own button: click
//! the key, tempo or type to change it.

use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, Ui, vec2};
use needle_core::{Analysis, Fix, Form, Key, Kind, key::note_name};

use crate::app::{App, show_bpm};
use crate::settings::WIDE;
use crate::theme::*;
use crate::widgets;
use crate::widgets::Tip as _;

/// Tempo from tapping along.
#[derive(Default)]
pub struct Taps(Vec<Instant>);

impl Taps {
    /// The tempo so far, once there are enough taps to mean something.
    fn tap(&mut self, now: Instant) -> Option<f32> {
        if self.0.last().is_some_and(|t| now - *t > Duration::from_secs(2)) {
            self.0.clear();
        }
        self.0.push(now);
        let beats = self.0.len() - 1;
        (beats >= 3).then(|| ((now - self.0[0]).as_secs_f32() / beats as f32).recip() * 60.0)
    }
}

/// A popup whose contents are `width` wide. In the small window it moves sideways off
/// its button's middle to fit, as it would otherwise end up on top of the button.
pub fn popup(r: &egui::Response, width: f32) -> egui::Popup<'_> {
    let popup = egui::Popup::menu(r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).gap(6.0);
    let window = r.ctx.content_rect();
    if window.width() >= WIDE {
        return popup;
    }
    let half = (width + r.ctx.global_style().spacing.menu_margin.sum().x) / 2.0 + 3.0;
    let x = r.rect.center().x.min(window.right() - half).max(window.left() + half);
    let above = r.rect.top() - window.top() > window.bottom() - r.rect.bottom();
    let align = if above { egui::RectAlign::TOP } else { egui::RectAlign::BOTTOM };
    popup.anchor(egui::Rect::from_x_y_ranges(x..=x, r.rect.y_range())).align(align).align_alternatives(&[])
}

fn menu(r: &egui::Response, width: f32, body: impl FnOnce(&mut Ui)) -> Option<egui::InnerResponse<()>> {
    popup(r, width).show(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        body(ui);
    })
}

/// Height left for a popup: beside its button in the full window, above or below it in
/// the small one, which has nothing to the side.
pub fn room(r: &egui::Response) -> f32 {
    let window = r.ctx.content_rect();
    if window.width() >= WIDE { window.height() - 24.0 } else { (r.rect.top() - window.top()).max(window.bottom() - r.rect.bottom()) - 24.0 }
}

impl App {
    /// Correct one sound, or all picked ones when it is among them.
    pub fn correct(&mut self, id: u32, change: impl Fn(&Analysis) -> Fix) {
        let ids: Vec<usize> = self.targets(id).into_iter().map(|i| i as usize).collect();
        if let Err(e) = self.lib.fix(&ids, change) {
            self.say(format!("Could not save the correction: {e}"));
        } else if ids.len() > 1 {
            self.say(format!("Corrected {} sounds", ids.len()));
        }
        self.redraw_list();
    }

    fn heading(&self, ui: &mut Ui, id: u32, what: &str) {
        let n = self.targets(id).len();
        ui.label(RichText::new(if n > 1 { format!("Set the {what} of {n} sounds") } else { format!("Set the {what}") }).color(QUIET));
    }

    /// Always there, so the panel keeps its size; lit only when there is something to undo.
    fn undo(&mut self, ui: &mut Ui, id: u32, width: f32, fixed: bool, clear: impl Fn(&mut Fix)) {
        let hit = ui.add_enabled_ui(fixed, |ui| widgets::lamp_button(ui, &mut self.motion, vec2(width, 28.0), "Undo correction", false, LAMP).clicked()).inner;
        if hit {
            self.correct(id, |a| {
                let mut f = a.fix;
                clear(&mut f);
                f
            });
        }
    }

    pub fn key_menu(&mut self, r: &egui::Response, id: u32, a: &Analysis) {
        let (trust, notation) = (self.settings.trust_labels, self.settings.notation);
        let one_shot = a.form() == Form::OneShot && a.key(trust).is_none();
        // Where it would not fit below the wheel, the rest goes beside it.
        let room = room(r);
        let short = !one_shot && room < 470.0;
        let width = if short { 128.0 } else { 268.0 };
        let size = if short { (room - 34.0).clamp(170.0, 230.0) } else { 268.0 };
        let shown = menu(r, if short { size + 8.0 + width } else { width }, |ui| {
            if one_shot {
                ui.set_width(width);
                self.heading(ui, id, "root note");
                let now = a.note(trust).map(|n| n.0);
                egui::Grid::new("notes").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
                    for n in 0..12u8 {
                        if widgets::lamp_button(ui, &mut self.motion, vec2(40.0, 30.0), note_name(n, notation), now == Some(n), LAMP).clicked() {
                            self.correct(id, |a| Fix { note: Some(n), ..a.fix });
                        }
                        if n % 6 == 5 {
                            ui.end_row();
                        }
                    }
                });
                self.key_offers(ui, id, a, width);
                return;
            }
            let now = a.key(trust).map(|k| k.0);
            if short {
                ui.set_width(size + 8.0 + width);
                self.heading(ui, id, "key");
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    self.set_by_wheel(ui, id, now, size);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        self.key_offers(ui, id, a, width);
                    });
                });
            } else {
                ui.set_width(width);
                self.heading(ui, id, "key");
                self.set_by_wheel(ui, id, now, size);
                self.key_offers(ui, id, a, width);
            }
        });
        self.genie.pop(&mut self.motion, r, shown);
    }

    fn set_by_wheel(&mut self, ui: &mut Ui, id: u32, now: Option<Key>, size: f32) {
        if let Some(k) = widgets::key_wheel(ui, &mut self.motion, size, now, false, false, self.settings.notation) {
            self.correct(id, |a| Fix { key: Some(k), note: None, ..a.fix });
        }
    }

    /// Likely answers, no answer, and the way back.
    fn key_offers(&mut self, ui: &mut Ui, id: u32, a: &Analysis, width: f32) {
        let (trust, notation) = (self.settings.trust_labels, self.settings.notation);
        let now = a.key(trust).map(|k| k.0);
        let offers: Vec<(String, Fix)> = if a.form() == Form::OneShot && now.is_none() {
            a.note_guess.iter().filter(|_| a.note(trust).is_none()).map(|g| (note_name(g.value, notation).to_string(), Fix { note: Some(g.value), ..Fix::default() })).collect()
        } else {
            a.key_ranks.iter().map(|g| (g.value.show(notation), Fix { key: Some(g.value), ..Fix::default() })).collect()
        };
        if !offers.is_empty() {
            ui.label(RichText::new("Sounds closest to").color(QUIET));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let width = (width - 6.0 * (offers.len() - 1) as f32) / offers.len() as f32;
                for (text, fix) in offers {
                    if widgets::lamp_button(ui, &mut self.motion, vec2(width, 28.0), &text, false, LAMP).clicked() {
                        self.correct(id, |a| Fix { key: fix.key, note: fix.note, ..a.fix });
                    }
                }
            });
        }
        // The two mistakes a listener makes too, one click away.
        if let Some(k) = now {
            let relative = Key::from_camelot(k.camelot_hour(), if k.mode == needle_core::Mode::Major { needle_core::Mode::Minor } else { needle_core::Mode::Major });
            let parallel = Key::new(k.tonic, relative.mode);
            let across = width > 200.0;
            let size = vec2(if across { (width - 6.0) / 2.0 } else { width }, 28.0);
            let mut both = |ui: &mut Ui| {
                for (what, k) in [("Relative", relative), ("Same root", parallel)] {
                    if widgets::lamp_button(ui, &mut self.motion, size, &format!("{what} {}", k.show(notation)), false, LAMP).clicked() {
                        self.correct(id, |a| Fix { key: Some(k), note: None, ..a.fix });
                    }
                }
            };
            if across { ui.horizontal(both).inner } else { both(ui) }
        }
        let keyless = a.fix.keyless && a.fix.key.is_none() && a.fix.note.is_none();
        if widgets::lamp_button(ui, &mut self.motion, vec2(width, 28.0), "No key", keyless, LAMP).tip("Leave it without a key, and do not guess one").clicked() {
            self.correct(id, |a| Fix { key: None, note: None, keyless: !keyless, ..a.fix });
        }
        self.undo(ui, id, width, a.fix.key.is_some() || a.fix.note.is_some() || a.fix.keyless, |f| (f.key, f.note, f.keyless) = (None, None, false));
    }

    pub fn tempo_fix_menu(&mut self, r: &egui::Response, id: u32, a: &Analysis) {
        let now = a.bpm(self.settings.trust_labels).map(|b| b.0);
        let shown = menu(r, 222.0, |ui| {
            ui.set_width(222.0);
            self.heading(ui, id, "tempo");
            ui.horizontal(|ui| {
                let mut bpm = now.unwrap_or(120.0);
                let edit = ui.add_sized(vec2(108.0, 30.0), egui::DragValue::new(&mut bpm).range(30.0..=300.0).speed(0.1).max_decimals(2).suffix(" BPM").update_while_editing(false));
                if edit.changed() {
                    self.correct(id, |a| Fix { bpm: Some(bpm), ..a.fix });
                }
                let tap = widgets::lamp_button(ui, &mut self.motion, vec2(108.0, 30.0), "Tap along", false, LAMP);
                // On the press: that is when the finger lands on the beat.
                if tap.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed())
                    && let Some(b) = self.taps.tap(Instant::now())
                    && (30.0..=300.0).contains(&b)
                {
                    self.correct(id, |a| Fix { bpm: Some(b.round()), ..a.fix });
                }
            });
            if let Some(b) = now {
                let mut offers = vec![b / 2.0, b * 2.0];
                offers.extend(a.heard_bpm.map(|h| h.value).into_iter().chain(a.other_bpm));
                let mut seen = vec![b];
                offers.retain(|o| {
                    let new = (30.0..=300.0).contains(o) && seen.iter().all(|s: &f32| (s - o).abs() > 0.05);
                    seen.push(*o);
                    new
                });
                ui.horizontal(|ui| {
                    for o in offers {
                        if widgets::lamp_button(ui, &mut self.motion, vec2(50.0, 28.0), &show_bpm(o), false, LAMP).clicked() {
                            self.correct(id, |a| Fix { bpm: Some(o), ..a.fix });
                        }
                    }
                });
            }
            self.undo(ui, id, 222.0, a.fix.bpm.is_some(), |f| f.bpm = None);
        });
        self.genie.pop(&mut self.motion, r, shown);
    }

    pub fn type_menu(&mut self, r: &egui::Response, id: u32, a: &Analysis) {
        // Short windows get more columns and no captions.
        let short = room(r) < 370.0;
        let (width, columns) = if short { (366.0, 5) } else { (270.0, 3) };
        let cell = (width - 6.0 * (columns - 1) as f32) / columns as f32;
        let shown = menu(r, width, |ui| {
            ui.set_width(width);
            self.heading(ui, id, "type");
            if !short {
                ui.label(RichText::new("Used as").color(QUIET));
            }
            ui.horizontal(|ui| {
                for f in Form::ALL {
                    if widgets::lamp_button(ui, &mut self.motion, vec2((width - 12.0) / 3.0, 28.0), f.label(), a.form() == f, LAMP).clicked() {
                        self.correct(id, |a| Fix { form: Some(f), ..a.fix });
                    }
                }
            });
            if !short {
                ui.add_space(4.0);
            }
            ui.separator();
            if !short {
                ui.label(RichText::new("Sounds like").color(QUIET));
            }
            let now = a.kind(self.settings.trust_labels).0;
            egui::Grid::new("kinds").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
                for (i, k) in Kind::ALL.into_iter().enumerate() {
                    if widgets::lamp_button(ui, &mut self.motion, vec2(cell, 26.0), k.label(), k == now, LAMP).clicked() {
                        self.correct(id, |a| Fix { kind: Some(k), ..a.fix });
                    }
                    if i % columns == columns - 1 {
                        ui.end_row();
                    }
                }
            });
            self.undo(ui, id, width, a.fix.kind.is_some() || a.fix.form.is_some(), |f| (f.kind, f.form) = (None, None));
        });
        self.genie.pop(&mut self.motion, r, shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tapping_finds_the_tempo() {
        let (mut taps, start) = (Taps::default(), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert_eq!(taps.tap(at(0)), None);
        assert_eq!(taps.tap(at(500)), None);
        assert_eq!(taps.tap(at(1000)), None);
        assert!((taps.tap(at(1500)).unwrap() - 120.0).abs() < 0.01);
        // A long pause starts over.
        assert_eq!(taps.tap(at(9000)), None);
    }
}
