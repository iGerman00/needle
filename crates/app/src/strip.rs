//! The channel strip: everything known about the selected sound.

use eframe::egui::{self, Align2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use needle_core::{Analysis, Form, Mode, Notation, Source, key::note_name};

use crate::app::{App, clock, show_bpm};
use crate::motion::FLYING;
use crate::theme::*;
use crate::widgets::{self, icons};

impl App {
    pub fn strip(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        let level = self.player.level_db();
        let awake = self.player.playing();
        // Short windows get a lower meter and shorter faders, so less hides below the edge.
        let room = ((rect.height() - 480.0) / 180.0).clamp(0.0, 1.0);
        widgets::vu_meter(ui, &mut self.motion, &self.surface, vec2(rect.width(), egui::lerp(104.0..=142.0, room)), level, awake);
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt("strip").auto_shrink(false).show(ui, |ui| self.strip_body(ui, rect.width(), egui::lerp(96.0..=128.0, room)));
    }

    fn strip_body(&mut self, ui: &mut Ui, width: f32, throw: f32) {
        let current = self.current().map(|(e, a)| (e.name.clone(), e.path.clone(), a.cloned()));
        let id = self.selected;
        let analysis = current.as_ref().and_then(|c| c.2.as_ref());

        // Name.
        let (r, hit) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
        match &current {
            Some((name, path, _)) => {
                let stem = name.rsplit_once('.').map_or(name.as_str(), |s| s.0);
                let mut job = egui::text::LayoutJob::simple(stem.into(), body(14.5), LEGEND, width);
                job.wrap.max_rows = 2;
                job.wrap.break_anywhere = true;
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, LEGEND);
                hit.on_hover_text(path.display().to_string());
            }
            None => {
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, "Select a sound to hear it", body(14.5), QUIET);
            }
        }
        ui.add_space(6.0);

        // Waveform and transport.
        let (r, hit) = ui.allocate_exact_size(vec2(width, 52.0), Sense::click_and_drag());
        self.surface.well(ui.painter(), r, 5);
        if let (Some(a), Some((_, path, _))) = (analysis, &current) {
            let loaded = self.player.path.as_ref() == Some(path);
            let part = if loaded { (self.player.seconds() / a.seconds.max(0.01)).clamp(0.0, 1.0) } else { 0.0 };
            let inner = r.shrink2(vec2(9.0, 7.0));
            widgets::wave(ui.painter(), inner, &a.thumb, FAINT, LAMP, part);
            if loaded {
                let x = inner.left() + inner.width() * part;
                ui.painter().vline(x, r.y_range().shrink(4.0), Stroke::new(1.5, LEGEND));
            }
            if (hit.clicked() || hit.dragged())
                && let Some(q) = hit.interact_pointer_pos()
            {
                let t = ((q.x - inner.left()) / inner.width()).clamp(0.0, 0.999) * a.seconds;
                if !loaded && let Some(id) = id {
                    self.play(id);
                } else if !self.player.playing() && hit.clicked() {
                    self.player.toggle();
                }
                self.player.seek(t);
            }
            hit.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            let playing = self.player.playing();
            ui.add_enabled_ui(current.is_some(), |ui| {
                let draw = if playing { icons::pause } else { icons::play };
                if widgets::icon_button(ui, &mut self.motion, vec2(52.0, 30.0), if playing { "Pause (Space)" } else { "Play (Space)" }, playing, PLAY, draw).clicked() {
                    self.toggle_play();
                }
            });
            let looped = self.loop_on;
            if widgets::icon_button(ui, &mut self.motion, vec2(38.0, 30.0), "Repeat", looped, LAMP, icons::repeat).clicked() {
                self.loop_on = !looped;
                self.player.set_looped(self.loop_on);
            }
            ui.add_space(4.0);
            let (bar, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::slider(true, self.settings.volume as f64, "Volume"));
            let line = Rect::from_center_size(bar.center(), vec2(bar.width() - 18.0, 4.0));
            if let Some(q) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked()) {
                self.settings.volume = ((q.x - line.left()) / line.width()).clamp(0.0, 1.0);
                self.apply_volume();
            }
            let p = ui.painter();
            p.rect_filled(line.translate(vec2(0.0, 1.0)), 2, light(24));
            p.rect_filled(line, 2, WELL);
            let x = line.left() + line.width() * self.settings.volume;
            p.rect_filled(Rect::from_min_max(line.min, pos2(x, line.max.y)), 2, QUIET);
            let grip = Rect::from_center_size(pos2(x, line.center().y), vec2(11.0, 19.0));
            p.rect_filled(grip.translate(vec2(0.0, 1.5)), 3, dark(110));
            p.rect_filled(grip, 3, shade(CAP, if r.hovered() { 0.35 } else { 0.22 }));
            p.vline(x, grip.y_range().shrink(3.0), Stroke::new(1.4, LEGEND));
            r.on_hover_text(format!("Volume {:.0}%", self.settings.volume * 100.0));
        });
        ui.add_space(14.0);
        self.key_and_tempo(ui, width, analysis);
        ui.add_space(12.0);

        // Character faders.
        let ch = analysis.map(|a| a.character);
        let (area, _) = ui.allocate_exact_size(vec2(width, throw), Sense::hover());
        let mut lane = ui.new_child(UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Min)));
        lane.spacing_mut().item_spacing.x = 0.0;
        let w = width / 6.0;
        for (name, v, color, help) in [
            ("Energy", ch.map(|c| c.energy), RED, "How loud, busy and bright it is."),
            ("Dance", ch.map(|c| c.dance), RED, "How steady the pulse is, and how close to dance tempos."),
            ("Mood", ch.map(|c| c.mood), BLUE, "Dark at the bottom, happy at the top. A rough guide from mode, brightness and pace."),
            ("Bright", ch.map(|c| c.bright), BLUE, "Weight of the highs against the lows."),
            ("Punch", ch.map(|c| c.punch), GREEN, "How far peaks stand above the average level."),
            ("Tonal", ch.map(|c| c.tonal), GREEN, "Clear pitch at the top, noise at the bottom."),
        ] {
            widgets::fader(&mut lane, &mut self.motion, name, vec2(w, throw), v, name, color, help);
        }
        ui.add_space(8.0);

        if let Some(a) = analysis {
            self.facts(ui, width, a);
            ui.add_space(10.0);
            if let Some(id) = id {
                ui.horizontal(|ui| {
                    let half = vec2((width - 8.0) / 2.0, 30.0);
                    if widgets::lamp_button(ui, &mut self.motion, half, "Goes with this", false, LAMP).on_hover_text("List sounds in keys that mix, within 6% of this tempo").clicked() {
                        self.goes_with(id);
                    }
                    if widgets::lamp_button(ui, &mut self.motion, half, "Similar sounds", self.like == Some(id), LAMP).on_hover_text("Sort everything by how close it sounds").clicked() {
                        self.find_similar(id);
                    }
                });
            }
            ui.add_space(6.0);
        }
    }

    fn key_and_tempo(&mut self, ui: &mut Ui, width: f32, analysis: Option<&Analysis>) {
        let (area, _) = ui.allocate_exact_size(vec2(width, 108.0), Sense::hover());
        let trust = self.settings.trust_labels;
        let notation = self.settings.notation;

        // Key: a knob whose pointer sits at the key's hour on the wheel.
        let key = analysis.and_then(|a| a.key(trust));
        let note = analysis.and_then(|a| a.note(trust));
        let c = pos2(area.left() + 46.0, area.top() + 50.0);
        let hour = key.map_or(12.0, |k| k.0.camelot_hour() as f32);
        // Turn the short way round.
        let before = self.knob_turn;
        let mut target = hour;
        while target - before > 6.0 { target -= 12.0; }
        while before - target > 6.0 { target += 12.0; }
        self.knob_turn = target;
        let turn = self.motion.to("key knob", target, FLYING);
        let lit = self.motion.to("key colour", key.is_some() as u8 as f32, crate::motion::SMOOTH).clamp(0.0, 1.0);
        let color = key.map_or(self.knob_color, |k| hour_color(k.0.camelot_hour(), k.0.mode == Mode::Minor));
        self.knob_color = color;
        let p = ui.painter();
        for h in 1..=12 {
            let a = widgets::hour_angle(h as f32);
            let d = vec2(a.cos(), a.sin());
            let near = 1.0 - ((turn - h as f32 + 6.0).rem_euclid(12.0) - 6.0).abs().min(1.0);
            p.line_segment([c + d * 38.0, c + d * 43.0], Stroke::new(1.5, mix(light(70), LAMP, near * lit)));
        }
        widgets::big_knob(p, c, 34.0, turn, mix(CAP, color, lit));

        let x = area.left() + 100.0;
        let half = area.left() + width * 0.655;
        let clip = p.with_clip_rect(Rect::from_min_max(area.min, pos2(half - 6.0, area.max.y)).intersect(ui.clip_rect()));
        let (big, small) = match (key, note) {
            (Some((k, _)), _) => (k.show(notation), if notation == Notation::Camelot || notation == Notation::OpenKey { k.long_name(notation) } else { k.show(Notation::Camelot) }),
            (None, Some((n, _))) => (note_name(n, notation).to_string(), "root note".into()),
            _ => ("–".into(), if analysis.is_some() { "no clear key".into() } else { "key".into() }),
        };
        clip.text(pos2(x, area.top() + 26.0), Align2::LEFT_CENTER, big, legend(34.0), LEGEND);
        clip.text(pos2(x, area.top() + 53.0), Align2::LEFT_CENTER, small, legend(14.0), QUIET);
        if let Some(a) = analysis {
            let conflict = trust && a.key_conflict();
            let heard = a.heard_key;
            let (text, ink) = match key.map(|k| k.1).or(note.map(|n| n.1)) {
                Some(_) if conflict => (heard.map_or(String::new(), |h| format!("sounds {}", h.value.show(notation))), LAMP),
                Some(Source::Name) => ("from name".into(), QUIET),
                Some(Source::Tag) => ("from tag".into(), QUIET),
                Some(Source::Audio) => (sureness(heard.map(|h| h.confidence).or(a.heard_note.map(|h| h.confidence))).into(), QUIET),
                None => (String::new(), QUIET),
            };
            clip.text(pos2(x, area.top() + 72.0), Align2::LEFT_CENTER, text, legend(12.5), ink);
        }

        // Tempo: digits roll to the new value.
        let tempo = analysis.and_then(|a| {
            let (e, _) = self.current()?;
            self.reading().tempo(e, a)
        });
        let shown = tempo.map(|t| {
            let v = self.motion.to("bpm", t.0, FLYING);
            if (v - t.0).abs() < 0.4 { t.0 } else { v.round() }
        });
        let right = area.right();
        let p = ui.painter();
        p.text(pos2(right, area.top() + 26.0), Align2::RIGHT_CENTER, shown.map_or("–".into(), show_bpm), legend(34.0), LEGEND);
        p.text(pos2(right, area.top() + 53.0), Align2::RIGHT_CENTER, match analysis {
            Some(a) if tempo.is_none() => if a.form == Form::OneShot { "one-shot" } else { "no clear tempo" },
            _ => "BPM",
        }, legend(14.0), QUIET);
        let (Some(a), Some((bpm, source)), Some(id)) = (analysis, tempo, self.selected) else { return };
        let (text, ink) = match source {
            None => ("set by you".to_string(), QUIET),
            Some(_) if trust && a.bpm_conflict() => (a.heard_bpm.map_or(String::new(), |h| format!("sounds {}", show_bpm(h.value))), LAMP),
            Some(Source::Name) => ("from name".into(), QUIET),
            Some(Source::Tag) => ("from tag".into(), QUIET),
            Some(Source::Audio) => (sureness(a.heard_bpm.map(|h| h.confidence)).into(), QUIET),
        };
        p.text(pos2(right, area.top() + 72.0), Align2::RIGHT_CENTER, text, legend(12.5), ink);
        let spot = Rect::from_min_size(pos2(right - 78.0, area.top() + 84.0), vec2(78.0, 22.0));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(spot).layout(egui::Layout::right_to_left(egui::Align::Center)));
        ui.spacing_mut().item_spacing.x = 6.0;
        for (name, by, help) in [("×2", 2.0, "Read it as double time"), ("½", 0.5, "Read it as half time")] {
            let to = bpm * by;
            ui.add_enabled_ui((30.0..=300.0).contains(&to), |ui| {
                if widgets::lamp_button(ui, &mut self.motion, vec2(32.0, 21.0), name, false, LAMP).on_hover_text(help).clicked() {
                    // Back at the original value there is nothing left to correct.
                    let original = a.bpm(trust).is_some_and(|b| (b.0 - to).abs() < 0.01);
                    self.fix_tempo(id, (!original).then_some(to));
                }
            });
        }
    }

    fn facts(&self, ui: &mut Ui, width: f32, a: &Analysis) {
        let minus = |s: String| s.replace('-', "−");
        let mut facts = vec![
            ("Type", if a.form == Form::Song { "Song".into() } else { format!("{}, {}", a.kind(self.settings.trust_labels).0.label(), a.form.label().to_lowercase()) }),
            ("Length", clock(a.seconds)),
            ("Loudness", minus(format!("{:.1} LUFS", a.levels.lufs))),
            ("True peak", minus(format!("{:.1} dB", a.levels.peak_db))),
            ("Stereo", if a.channels < 2 || a.levels.width < 0.005 { "Mono".into() } else { format!("{:.0}% wide", a.levels.width * 100.0) }),
            ("Format", format!("{} kHz", (a.sample_rate as f32 / 100.0).round() / 10.0)),
        ];
        if a.character.tonal > 0.3 {
            facts.push(("Tuning", minus(format!("{:+.0} cents", a.tuning))));
        }
        if let Some(hz) = a.pitch_hz {
            let n = (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32;
            facts.push(("Pitch", format!("{}{}, {hz:.0} Hz", note_name(n.rem_euclid(12) as u8, self.settings.notation), n.div_euclid(12) - 1)));
        }
        let col = (width - 16.0) / 2.0;
        for pair in facts.chunks(2) {
            let (r, _) = ui.allocate_exact_size(vec2(width, 21.0), Sense::hover());
            for (i, (name, value)) in pair.iter().enumerate() {
                let x = r.left() + i as f32 * (col + 16.0);
                ui.painter().text(pos2(x, r.center().y), Align2::LEFT_CENTER, *name, legend(12.5), QUIET);
                ui.painter().text(pos2(x + col, r.center().y), Align2::RIGHT_CENTER, value, legend(13.0), LEGEND);
            }
            ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, dark(38)));
        }
    }
}

fn sureness(confidence: Option<f32>) -> &'static str {
    match confidence.unwrap_or(0.0) {
        c if c > 0.8 => "certain",
        c if c > 0.55 => "likely",
        _ => "best guess",
    }
}
