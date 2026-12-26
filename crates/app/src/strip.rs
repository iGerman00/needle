//! The channel strip: everything known about the selected sound.

use std::path::Path;

use eframe::egui::{self, Align2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use needle_core::{Analysis, Fix, Form, Guess, Mode, Notation, Source, key::note_name};

use crate::app::{App, clock, show_bpm};
use crate::deck;
use crate::motion::FLYING;
use crate::theme::*;
use crate::widgets::{self, icons};
use crate::widgets::Tip as _;

impl App {
    pub fn strip(&mut self, ui: &mut Ui, rect: Rect, frame: &eframe::Frame) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        let level = self.player.level_db();
        let awake = self.player.playing();
        // Short windows get a lower meter and shorter faders, so less hides below the edge.
        let room = ((rect.height() - 640.0) / 300.0).clamp(0.0, 1.0);
        widgets::vu_meter(ui, &mut self.motion, &self.surface, vec2(rect.width(), if flat() { 32.0 } else { egui::lerp(104.0..=142.0, room) }), level, awake);
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt("strip").auto_shrink(false).show(ui, |ui| self.strip_body(ui, rect.width(), egui::lerp(104.0..=128.0, room), frame));
    }

    fn strip_body(&mut self, ui: &mut Ui, width: f32, throw: f32, frame: &eframe::Frame) {
        let current = self.current().map(|(e, a)| (e.name.clone(), e.path.clone(), a.cloned()));
        let id = self.selected;
        let analysis = current.as_ref().and_then(|c| c.2.as_ref());

        // Name.
        let tags = analysis.and_then(|a| a.tags.as_deref());
        let (head, _) = ui.allocate_exact_size(vec2(width, 62.0), Sense::hover());
        let art = current.as_ref().filter(|_| tags.is_some_and(|t| t.cover)).map(|c| c.1.as_path());
        self.cover.want(ui.ctx(), art);
        self.turntable(ui, pos2(head.right() - 42.0, head.center().y + 2.0), current.as_ref().map(|c| c.1.as_path()), analysis);
        let r = Rect::from_min_max(head.min, pos2(head.right() - 86.0, head.bottom()));
        let hit = ui.interact(r, egui::Id::unique("strip name"), Sense::drag());
        match &current {
            Some((name, path, _)) => {
                let stem = name.rsplit_once('.').map_or(name.as_str(), |s| s.0);
                let mut job = egui::text::LayoutJob::simple(stem.into(), body(14.5), LEGEND, r.width());
                job.wrap.max_rows = 2;
                job.wrap.break_anywhere = true;
                let g = ui.painter().layout_job(job);
                let artist = tags.and_then(|t| t.artist.as_ref());
                let top = r.center().y - (g.size().y + if artist.is_some() { 18.0 } else { 0.0 }) / 2.0;
                let under = top + g.size().y + 10.0;
                ui.painter().galley(pos2(r.left(), top), g, LEGEND);
                if let Some(artist) = artist {
                    let mut job = egui::text::LayoutJob::simple_singleline(artist.clone(), body(12.5), QUIET);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(r.left(), under - g.size().y / 2.0), g, QUIET);
                }
                if let Some(id) = id.filter(|_| hit.drag_started()) {
                    self.drag_out(id, frame);
                }
                hit.on_hover_cursor(egui::CursorIcon::Grab).tip(path.display().to_string());
            }
            None => {
                let g = ui.painter().layout("Select a sound to hear it".into(), body(14.5), QUIET, r.width());
                ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, QUIET);
            }
        }
        ui.add_space(6.0);

        // Waveform and transport.
        self.big_wave(ui, vec2(width, 52.0));
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            let playing = self.player.playing();
            ui.add_enabled_ui(current.is_some(), |ui| {
                let draw = if playing { icons::pause } else { icons::play };
                if widgets::icon_button(ui, &mut self.motion, vec2(52.0, 30.0), if playing { "Pause (Space)" } else { "Play (Space)" }, playing, PLAY, draw).clicked() {
                    self.toggle_play();
                }
            });
            self.repeat_button(ui, vec2(38.0, 30.0));
            ui.add_space(4.0);
            self.volume(ui, vec2(ui.available_width(), 30.0));
        });
        ui.add_space(14.0);
        self.key_and_tempo(ui, width, analysis);
        ui.add_space(12.0);

        // Character faders.
        let ch = analysis.map(|a| a.character);
        let (area, _) = ui.allocate_exact_size(vec2(width, throw), Sense::hover());
        let mut lane = ui.new_child(UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Min)));
        lane.spacing_mut().item_spacing = egui::Vec2::ZERO;
        if flat() {
            lane = ui.new_child(UiBuilder::new().max_rect(area));
            lane.spacing_mut().item_spacing = egui::Vec2::ZERO;
        }
        let w = width / 6.0;
        for (name, v, color, help) in [
            ("Energy", ch.map(|c| c.energy), RED, "How loud, busy and bright it is."),
            ("Dance", ch.map(|c| c.dance), RED, "How steady the pulse is, and how close to dance tempos."),
            ("Mood", ch.map(|c| c.mood), BLUE, "Dark at the bottom, happy at the top. A rough guide from mode, brightness and pace."),
            ("Bright", ch.map(|c| c.bright), BLUE, "Weight of the highs against the lows."),
            ("Punch", ch.map(|c| c.punch), GREEN, "How far peaks stand above the average level."),
            ("Tonal", ch.map(|c| c.tonal), GREEN, "Clear pitch at the top, noise at the bottom."),
        ] {
            if flat() {
                widgets::bar(&mut lane, &mut self.motion, name, vec2(width, throw / 6.0), v, name, help);
                continue;
            }
            widgets::fader(&mut lane, &mut self.motion, name, vec2(w, throw), v, name, color, help);
        }
        ui.add_space(8.0);

        if let Some(a) = analysis {
            self.facts(ui, width, a);
            ui.add_space(10.0);
            if let Some(id) = id {
                ui.horizontal(|ui| {
                    self.match_buttons(ui, vec2((width - 8.0) / 2.0, 30.0), Some(id));
                });
            }
            if let (Some(tags), Some((_, path, _))) = (&a.tags, &current) {
                ui.add_space(12.0);
                self.tag_card(ui, width, path, tags);
            }
            ui.add_space(6.0);
        }
    }

    /// The record on its platter. Click it to play or pause.
    fn turntable(&mut self, ui: &mut Ui, c: egui::Pos2, path: Option<&Path>, a: Option<&Analysis>) {
        const R: f32 = 28.0;
        let loaded = path.is_some() && self.player.path.as_deref() == path;
        let playing = loaded && self.player.playing();
        let at = a.map_or(0.0, |a| self.player.seconds() / a.seconds.max(0.01));
        let trust = self.settings.trust_labels;
        let key = a.and_then(|a| a.key(trust).map(|k| k.0));
        let picture = path.and_then(|path| {
            let id = self.cover.of(path)?.id();
            Some((id, self.motion.from(("picture", path), 0.0, 1.0, crate::motion::SMOOTH).clamp(0.0, 1.0)))
        });
        let record = deck::Record {
            part: (loaded && (playing || at > 0.001)).then_some(at),
            spinning: playing,
            label: key.map_or(shade(QUIET, -0.1), |k| hour_color(k.camelot_hour(), k.mode == Mode::Minor)),
            picture,
        };
        self.table.draw(ui.painter(), &mut self.motion, "table", c, R, &record);
        let r = ui.interact(Rect::from_center_size(c, egui::Vec2::splat(R * 2.0)), egui::Id::unique("turntable"), if path.is_some() { Sense::click() } else { Sense::hover() });
        if r.clicked() {
            self.toggle_play();
        }
        if path.is_some() {
            r.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }

    fn big_wave(&mut self, ui: &mut Ui, size: egui::Vec2) {
        let (r, hit) = ui.allocate_exact_size(size, Sense::click_and_drag());
        self.surface.well(ui.painter(), r, 5);
        let Some((path, seconds, thumb)) = self.current().and_then(|(e, a)| a.map(|a| (e.path.clone(), a.seconds, a.thumb.clone()))) else { return };
        let loaded = self.player.path.as_ref() == Some(&path);
        let part = if loaded { (self.player.seconds() / seconds.max(0.01)).clamp(0.0, 1.0) } else { 0.0 };
        let inner = r.shrink2(vec2(9.0, 7.0));
        let grown = self.motion.from(("wave", &path), 0.0, 1.0, crate::motion::Feel(14.0, 0.78));
        // Too narrow for a bar each, neighbours share one.
        let share = (thumb.len() as f32 * 1.7 / inner.width().max(1.0)).ceil().max(1.0) as usize;
        let thumb: Vec<u8> = thumb.chunks(share).filter_map(|t| t.iter().copied().max()).collect();
        widgets::wave(ui.painter(), inner, &thumb, FAINT, LAMP, part, grown);
        if loaded {
            let x = inner.left() + inner.width() * part;
            ui.painter().vline(x, r.y_range().shrink(4.0), Stroke::new(1.5, LEGEND));
        }
        if (hit.clicked() || hit.dragged())
            && let Some(q) = hit.interact_pointer_pos()
        {
            let t = ((q.x - inner.left()) / inner.width()).clamp(0.0, 0.999) * seconds;
            if !loaded && let Some(id) = self.selected {
                self.play(id);
            } else if !self.player.playing() && hit.clicked() {
                self.player.toggle();
            }
            self.player.seek(t);
        }
        hit.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    /// A reading that can be clicked to put it right.
    fn reading_button(&mut self, ui: &Ui, rect: Rect, name: &str, on: bool) -> egui::Response {
        let r = ui.interact(rect, egui::Id::unique(("reading", name)), if on { Sense::click() } else { Sense::hover() });
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, format!("Correct the {name}")));
        let lit = self.motion.to(("reading", name), (on && (r.hovered() || r.has_focus())) as u8 as f32, crate::motion::QUICK).clamp(0.0, 1.0);
        ui.painter().rect_filled(rect, 5, light((lit * 16.0) as u8));
        if on { r.on_hover_cursor(egui::CursorIcon::PointingHand).tip(format!("Not right? Click to set the {name}.")) } else { r }
    }

    /// The nearest key, where none is clear and a guess is wanted.
    fn guess(&self, a: &Analysis) -> Option<Guess> {
        let wanted = self.settings.guess || self.current().is_some_and(|c| self.guessed.contains(&c.0.path));
        a.guess(self.settings.trust_labels).filter(|_| wanted)
    }

    fn make_guess(&mut self) {
        if let Some(path) = self.current().map(|c| c.0.path.clone()) {
            self.guessed.insert(path);
            // Once round the dial before it settles.
            self.knob_turn += 12.0;
        }
    }

    fn repeat_button(&mut self, ui: &mut Ui, size: egui::Vec2) {
        let looped = self.loop_on;
        if widgets::icon_button(ui, &mut self.motion, size, "Repeat", looped, LAMP, icons::repeat).clicked() {
            self.loop_on = !looped;
            self.loop_open = false;
            self.player.set_looped(self.loop_on);
        }
    }

    fn volume(&mut self, ui: &mut Ui, size: egui::Vec2) {
        let (bar, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::slider(true, self.settings.volume as f64, "Volume"));
        let line = Rect::from_center_size(bar.center(), vec2(bar.width() - 18.0, 4.0));
        if let Some(q) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked()) {
            self.settings.volume = ((q.x - line.left()) / line.width()).clamp(0.0, 1.0);
            self.apply_volume();
        }
        let p = ui.painter();
        p.rect_filled(line.translate(vec2(0.0, 1.0)), 2, light(24));
        p.rect_filled(line, 2, if flat() { cap_face() } else { well() });
        let x = line.left() + line.width() * self.settings.volume;
        p.rect_filled(Rect::from_min_max(line.min, pos2(x, line.max.y)), 2, QUIET);
        let grip = Rect::from_center_size(pos2(x, line.center().y), vec2(11.0, 19.0));
        p.rect_filled(grip.translate(vec2(0.0, 1.5)), 3, dark(110));
        p.rect_filled(grip, 3, shade(cap_face(), if r.hovered() { 0.35 } else { 0.22 }));
        p.vline(x, grip.y_range().shrink(3.0), Stroke::new(1.4, LEGEND));
        r.tip(format!("Volume {:.0}%", self.settings.volume * 100.0));
    }

    /// Back to no key. Where every unclear key is guessed, the sound is marked instead.
    fn drop_guess(&mut self) {
        let Some(path) = self.current().map(|c| c.0.path.clone()) else { return };
        self.guessed.remove(&path);
        if self.settings.guess
            && let Some(id) = self.selected
        {
            self.correct(id, |a| Fix { keyless: true, ..a.fix });
        }
    }

    /// Everything that matters, in one row, for the small window.
    pub fn small_strip(&mut self, ui: &mut Ui, rect: Rect, frame: &eframe::Frame) {
        let current = self.current().map(|(e, a)| (e.name.clone(), a.cloned()));
        let a = current.as_ref().and_then(|c| c.1.as_ref());
        let (trust, notation) = (self.settings.trust_labels, self.settings.notation);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        let ui = &mut ui;

        // What it is, and a click to put that right.
        let kind = a.map_or(String::new(), |a| {
            let (kind, form) = (a.kind(trust).0, a.form());
            format!("{}{}, {}", kind.label(), if form == Form::Loop { " loop" } else { "" }, clock(a.seconds))
        });
        let kind = ui.painter().layout_no_wrap(kind, legend(12.5), QUIET);
        let what = Rect::from_min_max(pos2(rect.right() - kind.size().x - 12.0, rect.top()), pos2(rect.right(), rect.top() + 22.0));
        let r = self.reading_button(ui, what, "type", a.is_some());
        ui.painter().galley(pos2(what.left() + 6.0, what.center().y - kind.size().y / 2.0), kind, QUIET);
        if let (Some(a), Some(id)) = (a, self.selected) {
            self.type_menu(&r, id, a);
        }

        let name = Rect::from_min_max(rect.min, pos2(what.left() - 8.0, what.bottom()));
        let text = current.as_ref().map_or("Select a sound to hear it", |c| c.0.rsplit_once('.').map_or(c.0.as_str(), |s| s.0));
        let mut job = egui::text::LayoutJob::simple_singleline(text.into(), body(13.5), if current.is_some() { LEGEND } else { QUIET });
        job.wrap = egui::text::TextWrapping::truncate_at_width(name.width());
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(name.left(), name.center().y - g.size().y / 2.0), g, LEGEND);
        if let Some(id) = self.selected {
            let grip = ui.interact(name, egui::Id::unique("small name"), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
            if grip.drag_started() {
                self.drag_out(id, frame);
            }
        }

        let row = Rect::from_min_size(pos2(rect.left(), name.bottom() + 6.0), vec2(rect.width(), 46.0));
        // Short windows leave these to the right-click menu.
        let more = Rect::from_min_max(pos2(rect.left(), row.bottom() + 8.0), rect.max);
        if more.height() > 20.0 {
            let mut ui = ui.new_child(UiBuilder::new().max_rect(more).layout(egui::Layout::left_to_right(egui::Align::Center)));
            ui.spacing_mut().item_spacing.x = 8.0;
            self.match_buttons(&mut ui, vec2(((more.width() - 120.0) / 2.0).min(170.0), 28.0), self.selected.filter(|_| a.is_some()));
            let rest = vec2(ui.available_width(), 28.0);
            self.volume(&mut ui, rest);
        }
        let key = Rect::from_min_max(pos2(row.right() - 146.0, row.top()), pos2(row.right() - 78.0, row.bottom()));
        let tempo = Rect::from_min_max(pos2(row.right() - 74.0, row.top()), row.max);
        let mut left = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(row.min, pos2(key.left() - 8.0, row.bottom()))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        left.spacing_mut().item_spacing.x = 8.0;
        let playing = self.player.playing();
        left.add_enabled_ui(current.is_some(), |ui| {
            if widgets::icon_button(ui, &mut self.motion, vec2(44.0, row.height() - 4.0), if playing { "Pause" } else { "Play" }, playing, PLAY, if playing { icons::pause } else { icons::play }).clicked() {
                self.toggle_play();
            }
        });
        self.repeat_button(&mut left, vec2(32.0, row.height() - 4.0));
        let size = vec2(left.available_width(), row.height() - 2.0);
        self.big_wave(&mut left, size);

        let guess = a.and_then(|a| self.guess(a));
        let offer = guess.is_none() && a.is_some_and(|a| a.guess(trust).is_some());
        let key_text = a.and_then(|a| self.reading().key_text(a).or(guess.map(|g| self.reading().guess_text(g))));
        let bpm = a.and_then(|a| a.bpm(trust));
        // Named as its relative: say what it was heard as.
        let was = a.and_then(|a| self.reading().key(a)).filter(|k| self.reading().shown(*k) != *k).map(|k| format!("same as {}", k.show(notation)));
        let under = match a {
            _ if let Some(was) = &was => was,
            _ if guess.is_some() => "guess",
            _ if offer => "no clear key",
            Some(a) if a.fix.keyless => "no key",
            _ => "key",
        };
        for (what, spot, big, under) in [("key", key, key_text, under), ("tempo", tempo, bpm.map(|b| show_bpm(b.0)), "BPM")] {
            let r = self.reading_button(ui, spot, what, a.is_some());
            let (guessed, offered) = (what == "key" && guess.is_some(), what == "key" && offer);
            let base = pos2(spot.center().x - if guessed { 11.0 } else { 0.0 }, spot.bottom() - 9.0);
            ui.painter().text(base, Align2::CENTER_CENTER, under, legend(11.5), QUIET);
            if offered {
                let at = Rect::from_center_size(pos2(spot.center().x, spot.top() + 15.0), vec2(56.0, 23.0));
                let mut ui = ui.new_child(UiBuilder::new().max_rect(at));
                if widgets::lamp_button(&mut ui, &mut self.motion, at.size(), "Guess", false, LAMP).tip("Name the nearest key anyway. It may well be wrong.").clicked() {
                    self.make_guess();
                }
            } else {
                ui.painter().text(pos2(spot.center().x, spot.top() + 15.0), Align2::CENTER_CENTER, big.unwrap_or("–".into()), legend(22.0), if guessed { QUIET } else { LEGEND });
            }
            if guessed {
                let at = Rect::from_center_size(base + vec2(28.0, -0.5), vec2(20.0, 17.0));
                let mut ui = ui.new_child(UiBuilder::new().max_rect(at));
                if widgets::icon_button(&mut ui, &mut self.motion, at.size(), "Drop the guess and leave it without a key", false, LAMP, icons::cross).clicked() {
                    self.drop_guess();
                }
            }
            if let (Some(a), Some(id)) = (a, self.selected) {
                if what == "key" { self.key_menu(&r, id, a) } else { self.tempo_fix_menu(&r, id, a) }
            }
        }
    }

    /// The two ways to find company for a sound.
    fn match_buttons(&mut self, ui: &mut Ui, size: egui::Vec2, id: Option<u32>) {
        let mixing = id.is_some_and(|id| self.mixing(id));
        ui.add_enabled_ui(id.is_some(), |ui| {
            let mix = widgets::lamp_button(ui, &mut self.motion, size, "Goes with this", mixing, LAMP).tip("List sounds in keys that mix, within 6% of this tempo").clicked();
            let like = widgets::lamp_button(ui, &mut self.motion, size, "Similar sounds", id.is_some() && self.like == id, LAMP).tip("Sort everything by how close it sounds").clicked();
            if let Some(id) = id {
                if mix {
                    self.goes_with(id);
                }
                if like {
                    self.find_similar(id);
                }
            }
        });
    }

    fn key_and_tempo(&mut self, ui: &mut Ui, width: f32, analysis: Option<&Analysis>) {
        let (area, _) = ui.allocate_exact_size(vec2(width, 108.0), Sense::hover());
        let trust = self.settings.trust_labels;
        let notation = self.settings.notation;

        // Key: a knob whose pointer sits at the key's hour on the wheel.
        let key = analysis.and_then(|a| a.key(trust));
        let note = analysis.and_then(|a| a.note(trust));
        let split = area.left() + width * 0.655;
        let left = Rect::from_min_max(area.min, pos2(split - 6.0, area.max.y));
        let right = Rect::from_min_max(pos2(split, area.top()), pos2(area.right(), area.top() + 82.0));
        let on_key = self.reading_button(ui, left, "key", analysis.is_some());
        let on_tempo = self.reading_button(ui, right.expand2(vec2(4.0, 0.0)), "tempo", analysis.is_some());
        if let (Some(a), Some(id)) = (analysis, self.selected) {
            self.key_menu(&on_key, id, a);
            self.tempo_fix_menu(&on_tempo, id, a);
        }
        let c = pos2(area.left() + 46.0, area.top() + 50.0);
        let guess = analysis.and_then(|a| self.guess(a));
        let near = key.map(|k| k.0).or(guess.and_then(Guess::key)).map(|k| self.reading().shown(k));
        let hour = near.map_or(12.0, |k| k.camelot_hour() as f32);
        // Turn the short way round.
        let before = self.knob_turn;
        let mut target = hour;
        while target - before > 6.0 { target -= 12.0; }
        while before - target > 6.0 { target += 12.0; }
        self.knob_turn = target;
        let turn = self.motion.to("key knob", target, FLYING);
        let lit = self.motion.to("key colour", if key.is_some() { 1.0 } else if near.is_some() { 0.4 } else { 0.0 }, crate::motion::SMOOTH).clamp(0.0, 1.0);
        let color = near.map_or(self.knob_color, |k| hour_color(k.camelot_hour(), k.mode == Mode::Minor));
        self.knob_color = color;
        let p = ui.painter();
        for h in 1..=if flat() { 0 } else { 12 } {
            let a = widgets::hour_angle(h as f32);
            let d = vec2(a.cos(), a.sin());
            let near = 1.0 - ((turn - h as f32 + 6.0).rem_euclid(12.0) - 6.0).abs().min(1.0);
            p.line_segment([c + d * 38.0, c + d * 43.0], Stroke::new(1.5, mix(light(70), LAMP, near * lit)));
        }
        widgets::big_knob(p, c, 34.0, turn, mix(cap_face(), color, lit));

        let x = area.left() + 100.0;
        let clip = p.with_clip_rect(Rect::from_min_max(area.min, pos2(split - 6.0, area.max.y)).intersect(ui.clip_rect()));
        let offer = analysis.and_then(|a| a.guess(trust));
        let reading = self.reading();
        let (big, small) = match (key, note) {
            (Some((k, _)), _) if reading.shown(k) != k => (reading.shown(k).show(notation), format!("same as {}", k.show(notation))),
            (Some((k, _)), _) => (k.show(notation), if notation == Notation::Camelot || notation == Notation::OpenKey { k.long_name(notation) } else { k.show(Notation::Camelot) }),
            (None, Some((n, _))) => (note_name(n, notation).to_string(), "root note".into()),
            _ if let Some(g) = guess => (reading.guess_text(g), if g.key().is_some() { "nearest key".into() } else { "nearest note".into() }),
            _ if analysis.is_some_and(|a| a.fix.keyless) => ("–".into(), "no key".into()),
            _ => ("–".into(), if analysis.is_some() { "no clear key".into() } else { "key".into() }),
        };
        clip.text(pos2(x, area.top() + 26.0), Align2::LEFT_CENTER, big, legend(34.0), if guess.is_some() { QUIET } else { LEGEND });
        clip.text(pos2(x, area.top() + 53.0), Align2::LEFT_CENTER, small, legend(14.0), QUIET);
        if let Some(a) = analysis {
            let conflict = trust && a.key_conflict();
            let heard = a.heard_key;
            let (text, ink) = match key.map(|k| k.1).or(note.map(|n| n.1)) {
                Some(_) if conflict => (heard.map_or(String::new(), |h| format!("sounds {}", self.reading().shown(h.value).show(notation))), LAMP),
                Some(Source::Name) => ("from name".into(), QUIET),
                Some(Source::Tag) => ("from tag".into(), QUIET),
                Some(Source::You) => ("set by you".into(), QUIET),
                Some(Source::Audio) => (sureness(heard.map(|h| h.confidence).or(a.heard_note.map(|h| h.confidence))).into(), QUIET),
                None if a.fix.keyless => ("set by you".into(), QUIET),
                None => (guess.map_or(String::new(), |g| if g.confidence() >= 0.3 { "rough guess" } else { "long shot" }.into()), QUIET),
            };
            let written = clip.text(pos2(x, area.top() + 72.0), Align2::LEFT_CENTER, text, legend(12.5), ink);
            if guess.is_some() {
                let spot = Rect::from_center_size(pos2(written.right() + 18.0, area.top() + 72.0), vec2(22.0, 20.0));
                let mut ui = ui.new_child(UiBuilder::new().max_rect(spot));
                if widgets::icon_button(&mut ui, &mut self.motion, spot.size(), "Drop the guess and leave it without a key", false, LAMP, icons::cross).clicked() {
                    self.drop_guess();
                }
            }
        }

        if offer.is_some() && guess.is_none() {
            let spot = Rect::from_min_size(pos2(x, area.top() + 65.0), vec2(62.0, 22.0));
            let mut ui = ui.new_child(UiBuilder::new().max_rect(spot));
            if widgets::lamp_button(&mut ui, &mut self.motion, spot.size(), "Guess", false, LAMP).tip("Name the nearest key anyway. It may well be wrong.").clicked() {
                self.make_guess();
            }
        }

        // Tempo: digits roll to the new value.
        let tempo = analysis.and_then(|a| self.reading().tempo(a));
        let right = area.right();
        let p = ui.painter();
        deck::counter(p, &mut self.motion, &self.surface, pos2(right, area.top() + 24.0), tempo.map(|t| t.0));
        p.text(pos2(right, area.top() + 55.0), Align2::RIGHT_CENTER, match analysis {
            Some(a) if tempo.is_none() => if a.form() == Form::OneShot { "one-shot" } else { "no clear tempo" },
            _ => "BPM",
        }, legend(14.0), QUIET);
        let (Some(a), Some((bpm, source)), Some(id)) = (analysis, tempo, self.selected) else { return };
        let (text, ink) = match source {
            Source::You => ("set by you".to_string(), QUIET),
            _ if trust && a.bpm_conflict() => (a.heard_bpm.map_or(String::new(), |h| format!("sounds {}", show_bpm(h.value))), LAMP),
            Source::Name => ("from name".into(), QUIET),
            Source::Tag => ("from tag".into(), QUIET),
            Source::Audio => (sureness(a.heard_bpm.map(|h| h.confidence)).into(), QUIET),
        };
        p.text(pos2(right, area.top() + 72.0), Align2::RIGHT_CENTER, text, legend(12.5), ink);
        let spot = Rect::from_min_size(pos2(right - 78.0, area.top() + 84.0), vec2(78.0, 22.0));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(spot).layout(egui::Layout::right_to_left(egui::Align::Center)));
        ui.spacing_mut().item_spacing.x = 6.0;
        for (name, by, help) in [("×2", 2.0, "Read it as double time"), ("½", 0.5, "Read it as half time")] {
            let to = bpm * by;
            ui.add_enabled_ui((30.0..=300.0).contains(&to), |ui| {
                if widgets::lamp_button(ui, &mut self.motion, vec2(32.0, 21.0), name, false, LAMP).tip(help).clicked() {
                    self.correct(id, |a| {
                        let to = a.bpm(trust).map(|b| b.0 * by);
                        // Back at the detected value there is nothing left to correct.
                        let bare = Analysis { fix: Fix { bpm: None, ..a.fix }, ..a.clone() }.bpm(trust).map(|b| b.0);
                        Fix { bpm: to.filter(|t| bare.is_none_or(|b| (b - t).abs() > 0.01)), ..a.fix }
                    });
                }
            });
        }
    }

    fn facts(&mut self, ui: &mut Ui, width: f32, a: &Analysis) {
        let minus = |s: String| s.replace('-', "−");
        let mut facts = vec![
            ("Type", if a.form() == Form::Song { "Song".into() } else { format!("{}, {}", a.kind(self.settings.trust_labels).0.label(), a.form().label().to_lowercase()) }),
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
        for (line, pair) in facts.chunks(2).enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(width, 21.0), Sense::hover());
            if line == 0 {
                let hit = self.reading_button(ui, Rect::from_min_size(r.min, vec2(col, r.height())).expand2(vec2(4.0, 0.0)), "type", true);
                if let Some(id) = self.selected {
                    self.type_menu(&hit, id, a);
                }
            }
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
