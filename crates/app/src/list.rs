//! The sound list. Only visible rows are laid out, so its cost does not grow
//! with the size of the library.

use eframe::egui::{self, Align2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use needle_core::{Form, Kind, Mode};
use needle_library::Status;

use crate::app::{App, clock, show_bpm};
use crate::stage::{Change, shift};
use crate::motion::{FLYING, QUICK, SMOOTH};
use crate::theme::*;
use crate::view::Column;
use crate::widgets::{self, icons};
use crate::widgets::Tip as _;

const ROW: f32 = 34.0;
const HEAD: f32 = 28.0;

struct Columns {
    wave: Rect,
    name: Rect,
    kind: Option<Rect>,
    key: Rect,
    tempo: Rect,
    /// Semitones to the target key.
    shift: Option<Rect>,
    length: Option<Rect>,
    loudness: Option<Rect>,
    /// The key written the other way: 4A beside Fm.
    other_key: Option<Rect>,
    /// Energy, dance and mood.
    traits: Option<[Rect; 3]>,
}

const TRAITS: [(&str, Column); 3] = [("Energy", Column::Energy), ("Dance", Column::Dance), ("Mood", Column::Mood)];

impl Columns {
    fn new(row: Rect, checking: bool, target: bool) -> Self {
        let mut right = row.right() - 14.0;
        let mut take = |w: f32| {
            let r = Rect::from_min_max(pos2(right - w, row.top()), pos2(right, row.bottom()));
            right -= w;
            r
        };
        let w = row.width();
        let loudness = (w > if target { 752.0 } else { 690.0 } && !checking).then(|| take(62.0));
        let length = (w > 560.0 && !checking).then(|| take(62.0));
        let traits = (w > 560.0 && checking).then(|| {
            let [c, b, a] = [58.0; 3].map(&mut take);
            [a, b, c]
        });
        let tempo = take(58.0);
        let other_key = (w > 460.0 && checking).then(|| take(52.0));
        let shift = target.then(|| take(if w > 460.0 { 62.0 } else { 52.0 }));
        let key = take(78.0);
        let kind = (w > if checking { 760.0 } else { 460.0 }).then(|| take(92.0));
        let wave = Rect::from_min_size(pos2(row.left() + 34.0, row.top()), vec2(if w > 620.0 { 84.0 } else { 0.0 }, row.height()));
        let name = Rect::from_min_max(pos2(wave.right() + if w > 620.0 { 12.0 } else { 0.0 }, row.top()), pos2(right - 10.0, row.bottom()));
        Self { wave, name, kind, key, tempo, shift, length, loudness, other_key, traits }
    }
}

impl App {
    pub fn list(&mut self, ui: &mut Ui, rect: Rect, frame: &eframe::Frame) {
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD));
        self.list_head(ui, head);
        let body_rect = Rect::from_min_max(pos2(rect.left(), head.bottom()), rect.max);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(body_rect));
        ui.set_clip_rect(body_rect.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let total = self.rows.len();
        let place = self.selected.and_then(|s| self.rows.iter().position(|r| *r == s));

        let painted = ui.painter().add(egui::Shape::Noop);
        egui::ScrollArea::vertical().id_salt("list").auto_shrink(false).show_viewport(&mut ui, |ui, view| {
            ui.set_height(total as f32 * ROW + 6.0);
            let origin = ui.min_rect().min;
            let width = ui.available_width();
            let at = |i: usize| Rect::from_min_size(pos2(origin.x, origin.y + i as f32 * ROW), vec2(width, ROW));

            // The highlight is one object that slides between rows.
            if let Some(i) = place {
                let target = i as f32;
                let y = self.motion.to("selection", target, SMOOTH);
                // Long jumps snap; sliding past hundreds of rows is noise.
                let y = if (y - target).abs() > 12.0 { target } else { y };
                let r = Rect::from_min_size(pos2(origin.x, origin.y + y * ROW), vec2(ui.available_width(), ROW)).shrink2(vec2(4.0, 1.0));
                self.row_at = r.intersect(body_rect);
                let p = ui.painter();
                p.rect_filled(r, 4, mix(well(), LAMP, 0.17));
                gradient(p, Rect::from_min_max(r.min + vec2(3.0, 1.0), pos2(r.right() - 3.0, r.center().y)), light(20), light(5));
                p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 5.0), vec2(3.0, r.height() - 10.0)), 2, LAMP);
                if std::mem::take(&mut self.scroll_to_selected) {
                    ui.scroll_to_rect(at(i).expand2(vec2(0.0, ROW * 1.5)), None);
                }
            } else {
                self.scroll_to_selected = false;
            }

            let first = (view.top() / ROW).floor().max(0.0) as usize;
            let last = ((view.bottom() / ROW).ceil() as usize).min(total);
            for i in first..last {
                self.row(ui, at(i), i, frame);
            }
        });
        // Scrolling past the end stretches the list a little, and it springs back.
        let past = if ui.rect_contains_pointer(body_rect) { ui.input(|i| i.smooth_scroll_delta().y) } else { 0.0 };
        self.pull = if self.motion.reduced { 0.0 } else { (self.pull * (-9.0 * self.motion.dt()).exp() + past * 0.4).clamp(-54.0, 54.0) };
        if self.pull.abs() < 0.5 {
            self.pull = 0.0;
        }
        let stretch = self.motion.to("stretch", self.pull, SMOOTH);
        if stretch != 0.0 {
            shift(ui.painter(), painted, vec2(0.0, stretch), body_rect);
        }
        gradient(ui.painter(), Rect::from_min_size(body_rect.min, vec2(body_rect.width(), 6.0)), dark(60), dark(0));
    }

    fn list_head(&mut self, ui: &mut Ui, rect: Rect) {
        let c = Columns::new(rect, self.settings.checking, self.settings.target.is_some());
        let head = |app: &mut App, r: Rect, name: &str, column: Column, right: bool| {
            let hit = ui.interact(r, egui::Id::unique(("head", name)), Sense::click());
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Sort by {name}")));
            let on = app.sort.0 == column;
            let ink = if on { LAMP } else if hit.hovered() { LEGEND } else { QUIET };
            let p = ui.painter();
            let t = if right {
                p.text(pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, name, legend(12.5), ink)
            } else {
                p.text(pos2(r.left(), r.center().y), Align2::LEFT_CENTER, name, legend(12.5), ink)
            };
            if on {
                let turn = app.motion.to("sort arrow", if app.sort.1 { 1.0 } else { -1.0 }, QUICK);
                let c = if right { pos2(t.left() - 8.0, t.center().y) } else { pos2(t.right() + 8.0, t.center().y) };
                p.add(egui::Shape::convex_polygon(vec![c + vec2(-3.5, -1.8 * turn), c + vec2(3.5, -1.8 * turn), c + vec2(0.0, 2.6 * turn)], ink, Stroke::NONE));
            }
            if hit.clicked() {
                app.sort = (column, on && !app.sort.1);
                app.like = None;
                app.refilter();
            }
        };
        if self.sort.0 == Column::Likeness {
            let name = self.like.and_then(|i| self.entry(i)).map(|e| e.name.clone()).unwrap_or_default();
            let clip = ui.painter().with_clip_rect(c.name);
            clip.text(pos2(c.name.left(), c.name.center().y), Align2::LEFT_CENTER, format!("Most like {name}"), legend(12.5), LAMP);
        } else {
            head(self, c.name, "Name", Column::Name, false);
        }
        if let Some(r) = c.kind {
            head(self, r, "Type", Column::Kind, false);
        }
        head(self, c.key, "Key", Column::Key, false);
        head(self, c.tempo, "BPM", Column::Tempo, true);
        if let (Some(r), Some(k)) = (c.shift, self.settings.target) {
            let name = format!("to {}", self.reading().shown(k).show(self.settings.notation));
            head(self, r, &name, Column::Shift, true);
        }
        if let Some(r) = c.length {
            head(self, r, "Length", Column::Length, true);
        }
        if let Some(r) = c.loudness {
            head(self, r, "LUFS", Column::Loudness, true);
        }
        if let Some(r) = c.other_key {
            head(self, r, "Alt key", Column::Key, false);
        }
        for (r, (name, column)) in c.traits.into_iter().flatten().zip(TRAITS) {
            head(self, r, name, column, true);
        }
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, dark(110)));
    }

    fn row(&mut self, ui: &mut Ui, rect: Rect, i: usize, frame: &eframe::Frame) {
        let id = self.rows[i];
        let Some(e) = self.entry(id) else { return };
        let (path, name, status) = (e.path.clone(), e.name.clone(), e.status.clone());
        self.glyphs.look(&name);
        let r = ui.interact(rect, egui::Id::unique(("row", id)), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, self.selected == Some(id), &name));
        let hover = self.motion.to(("row hover", id), r.hovered() as u8 as f32, QUICK).clamp(0.0, 1.0);
        let c = Columns::new(rect, self.settings.checking, self.settings.target.is_some());
        let is_playing = self.player.playing() && self.player.path.as_ref() == Some(&path);
        let is_loaded = self.player.path.as_ref() == Some(&path);
        let p = ui.painter();
        if hover > 0.01 && self.selected != Some(id) {
            p.rect_filled(rect.shrink2(vec2(4.0, 1.0)), 4, light((hover * 13.0) as u8));
        }
        if self.picked.contains(&id) && self.selected != Some(id) {
            p.rect_filled(rect.shrink2(vec2(4.0, 1.0)), 4, mix(well(), LAMP, 0.11));
        }
        let mid = rect.center().y;
        let play_at = pos2(rect.left() + 20.0, mid);
        if is_playing {
            icons::pause(p, play_at, LAMP);
        } else if hover > 0.05 {
            icons::play(p, play_at, LEGEND.gamma_multiply(hover));
        }
        let stem = name.rsplit_once('.').map_or(name.as_str(), |s| s.0);
        let failed = matches!(status, Status::Failed(_));
        // Fade a long name out at the column edge.
        let galley = p.layout_no_wrap(stem.to_string(), body(13.5), if failed { FAINT } else { LEGEND });
        let clip = p.with_clip_rect(c.name.intersect(ui.clip_rect()));
        let over = galley.size().x > c.name.width();
        clip.galley(pos2(c.name.left(), mid - galley.size().y / 2.0), galley, LEGEND);
        if over {
            let base = if self.selected == Some(id) { mix(well(), LAMP, 0.17) } else if self.picked.contains(&id) { mix(well(), LAMP, 0.11) } else { mix(well(), egui::Color32::WHITE, hover * 0.05) };
            let edge = Rect::from_min_max(pos2(c.name.right() - 26.0, rect.top() + 2.0), pos2(c.name.right(), rect.bottom() - 2.0));
            p.add(egui::Shape::gradient_rect(edge, egui::Direction::LeftToRight, [egui::Color32::TRANSPARENT, base]));
        }

        match &status {
            Status::Waiting => {
                // What is on screen is analysed first.
                if self.asked.insert(id) {
                    self.lib.prioritise(id as usize);
                }
                for r in [Some(c.key), Some(c.tempo), c.kind].into_iter().flatten() {
                    let x = if r == c.tempo { r.right() - 8.0 } else { r.left() + 4.0 };
                    p.circle_filled(pos2(x, mid), 1.6, FAINT.gamma_multiply(0.7));
                }
            }
            Status::Failed(why) => {
                let at = c.kind.unwrap_or(c.key);
                p.text(pos2(at.left(), mid), Align2::LEFT_CENTER, "Can’t read this file", legend(12.5), FAINT);
                r.clone().tip(why.to_string());
            }
            Status::Ready(a) => {
                let shown = self.motion.from(("ready", id), 0.0, 1.0, SMOOTH).clamp(0.0, 1.0);
                let fade = |c: egui::Color32| c.gamma_multiply(shown);
                if c.wave.width() > 0.0 {
                    let part = if is_loaded { self.player.seconds() / a.seconds.max(0.01) } else { 0.0 };
                    let small: Vec<u8> = a.thumb.chunks(3).map(|t| t.iter().copied().max().unwrap_or(0)).collect();
                    widgets::wave(p, c.wave.shrink2(vec2(0.0, 7.0)), &small, fade(FAINT), LAMP, part, 1.0);
                }
                let turn = self.motion.from(("spin", id), 0.0, 1.0, FLYING);
                let reading = self.reading();
                if let Some(k) = c.kind {
                    let (kind, sure) = a.kind(self.settings.trust_labels);
                    let text = if matches!(kind, Kind::Drums | Kind::Mix) || a.form() != Form::Loop { kind.label().to_string() } else { format!("{} loop", kind.label()) };
                    p.with_clip_rect(k.intersect(ui.clip_rect())).text(pos2(k.left(), mid), Align2::LEFT_CENTER, text, legend(13.0), fade(if sure { QUIET } else { FAINT }));
                }
                if let Some(text) = reading.key_text(a) {
                    let (hour, color) = match reading.key(a).map(|k| reading.shown(k)) {
                        Some(k) => (k.camelot_hour() as f32, hour_color(k.camelot_hour(), k.mode == Mode::Minor)),
                        None => (12.0, cap_face()),
                    };
                    if reading.key(a).is_some() {
                        widgets::knob(p, pos2(c.key.left() + 8.0, mid), 7.5, hour - 4.0 * (1.0 - turn), fade(color));
                    } else {
                        p.circle_filled(pos2(c.key.left() + 8.0, mid), 2.4, fade(QUIET));
                    }
                    let written = p.text(pos2(c.key.left() + 23.0, mid), Align2::LEFT_CENTER, text, legend(14.5), fade(LEGEND));
                    // Named as its relative: what it really is stays beside it.
                    if let Some(k) = reading.key(a).filter(|k| reading.shown(*k) != *k) {
                        p.text(pos2(written.right() + 5.0, mid + 0.5), Align2::LEFT_CENTER, k.show(self.settings.notation), legend(11.5), fade(FAINT));
                    }
                } else if let Some(g) = a.guess(self.settings.trust_labels).filter(|_| self.settings.guess || self.guessed.contains(&path)) {
                    p.circle_stroke(pos2(c.key.left() + 8.0, mid), 5.5, Stroke::new(1.2, fade(FAINT)));
                    p.text(pos2(c.key.left() + 23.0, mid), Align2::LEFT_CENTER, reading.guess_text(g), legend(14.5), fade(FAINT));
                }
                if let Some((bpm, _)) = reading.tempo(a) {
                    p.text(pos2(c.tempo.right(), mid), Align2::RIGHT_CENTER, show_bpm(bpm), legend(14.5), fade(LEGEND));
                }
                if let (Some(r), Some(n)) = (c.shift, reading.shift(a)) {
                    let (text, ink) = if n == 0 { ("0".into(), LAMP) } else { (format!("{n:+}").replace('-', "−"), LEGEND) };
                    p.text(pos2(r.right(), mid), Align2::RIGHT_CENTER, text, legend(14.5), fade(ink));
                }
                if let (Some(r), Some(k)) = (c.other_key, reading.key(a).map(|k| reading.shown(k))) {
                    p.text(pos2(r.left(), mid), Align2::LEFT_CENTER, k.show(self.settings.notation.other()), legend(13.5), fade(QUIET));
                }
                for (r, v) in c.traits.into_iter().flatten().zip([a.character.energy, a.character.dance, a.character.mood]) {
                    p.text(pos2(r.right(), mid), Align2::RIGHT_CENTER, format!("{:.0}", v * 100.0), legend(13.5), fade(LEGEND));
                }
                if let Some(l) = c.length {
                    p.text(pos2(l.right(), mid), Align2::RIGHT_CENTER, clock(a.seconds), legend(13.0), fade(QUIET));
                }
                if let Some(l) = c.loudness {
                    p.text(pos2(l.right(), mid), Align2::RIGHT_CENTER, format!("{:.1}", a.levels.lufs).replace('-', "−"), legend(13.0), fade(QUIET));
                }
            }
        }

        if r.clicked() {
            let on_button = r.interact_pointer_pos().is_some_and(|q| q.x < rect.left() + 34.0);
            // As they were at the click, since they may be let go before we draw.
            let keys = ui.input(|i| {
                let at_click = i.events.iter().rev().find_map(|e| if let egui::Event::PointerButton { pressed: false, modifiers, .. } = e { Some(*modifiers) } else { None });
                at_click.unwrap_or(i.modifiers)
            });
            if keys.shift {
                let from = self.selected.and_then(|s| self.rows.iter().position(|r| *r == s)).unwrap_or(i);
                self.picked = self.rows[from.min(i)..=from.max(i)].iter().copied().collect();
            } else if keys.command {
                if self.picked.is_empty() {
                    self.picked.extend(self.selected);
                }
                if !self.picked.remove(&id) {
                    self.picked.insert(id);
                }
            } else if on_button {
                self.picked.clear();
                self.selected = Some(id);
                self.toggle_play();
            } else {
                self.picked.clear();
                self.select(id, self.settings.autoplay);
            }
        }
        if r.double_clicked() {
            self.play(id);
        }
        // Only once the pointer really moves, so a click never turns into a drag.
        if r.drag_started_by(egui::PointerButton::Primary) {
            self.drag_out(id, frame);
        }
        r.context_menu(|ui| {
            ui.set_min_width(190.0);
            if self.selected != Some(id) && !self.picked.contains(&id) {
                self.picked.clear();
                self.selected = Some(id);
            }
            let ready = status.ready().is_some();
            let item = |ui: &mut Ui, text: &str, on: bool| {
                let hit = ui.add_enabled(on, egui::Button::new(text).min_size(vec2(186.0, 0.0))).clicked();
                if hit {
                    ui.close();
                }
                hit
            };
            if item(ui, "Find what goes with this", ready) {
                self.goes_with(id);
            }
            if item(ui, "Find similar sounds", ready) {
                self.find_similar(id);
            }
            if let Some(k) = status.ready().and_then(|a| self.reading().key(a)) {
                let name = self.reading().shown(k).show(self.settings.notation);
                let on = self.settings.target.is_some_and(|t| t.steps_to(k) == 0);
                if item(ui, &if on { format!("Stop pitching to {name}") } else { format!("Show steps to {name}") }, true) {
                    self.aim(if on { None } else { Some(k) });
                }
            }
            ui.separator();
            if self.settings.checking && item(ui, "Add to library", true) {
                let ids = self.targets(id);
                self.keep(&ids);
            }
            if item(ui, "Copy file", true) {
                self.copy_file(id);
            }
            if item(ui, "Listen again", true) {
                let ids: Vec<usize> = self.targets(id).into_iter().map(|i| i as usize).collect();
                self.lib.redo(&ids);
                self.redraw_list();
            }
            if item(ui, "Copy path", true) {
                ui.ctx().copy_text(path.display().to_string());
            }
            if item(ui, "Rename…", true) {
                self.ask_to_rename(Some(id));
            }
            if item(ui, reveal_label(), true) {
                self.reveal(id);
            }
            if item(ui, if self.settings.checking { "Remove from Check" } else { "Remove from library…" }, true) {
                self.ask_to_remove(Some(id));
            }
            // Last, as it empties the list this menu belongs to.
            if self.settings.checking && item(ui, "Clear Check", true) {
                self.next = Some(Change::Clear);
            }
        });
    }
}

fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Show in folder"
    }
}
