//! Window layout and the state behind it.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, CornerRadius, Event, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use needle_core::{Analysis, Form, Kind, Notation};
use needle_library::{Entry, Library, export};

use crate::motion::{Motion, QUICK, SMOOTH};
use crate::player::Player;
use crate::settings::{self, Effort, Settings};
use crate::theme::{self, *};
use crate::view::{self, Column, Filter, Reading};
use crate::widgets::{self, icons};

const TOP: f32 = 58.0;
const SIDE: f32 = 184.0;
const STRIP: f32 = 304.0;
const FOOT: f32 = 30.0;
const GAP: f32 = 12.0;

pub struct App {
    pub lib: Library,
    pub settings: Settings,
    saved: Settings,
    pub motion: Motion,
    pub surface: Surface,
    pub player: Player,
    pub filter: Filter,
    pub sort: (Column, bool),
    /// Entry the list is sorted by likeness to.
    pub like: Option<u32>,
    pub rows: Vec<u32>,
    names: Vec<u32>,
    pub selected: Option<u32>,
    pub scroll_to_selected: bool,
    /// Waiting rows already moved to the front of the queue.
    pub asked: HashSet<u32>,
    pub loop_on: bool,
    pub knob_turn: f32,
    pub knob_color: egui::Color32,
    counts: [usize; Kind::ALL.len()],
    form_counts: [usize; 3],
    arranged: Instant,
    dirty: bool,
    results_changed: bool,
    paused: bool,
    wide_fonts: bool,
    checked_names: usize,
    message: Option<(String, Instant)>,
    silent_since: Option<Instant>,
    last_save: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, settings: Settings, extra: Vec<PathBuf>) -> Self {
        let surface = Surface::install(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        // Results arrive in bursts; a short delay folds them into one frame.
        let wake = Arc::new(move || ctx.request_repaint_after(Duration::from_millis(40)));
        let mut lib = Library::open(&settings::cache_file(), settings.effort.threads(), wake);
        for f in settings.folders.iter().chain(&extra) {
            lib.add(f);
        }
        let message = lib.cache_error.clone().map(|e| (format!("Results will not be remembered: {e}"), Instant::now()));
        Self {
            lib,
            player: Player::new(settings.volume),
            motion: Motion::new(settings.reduce_motion),
            saved: settings.clone(),
            settings,
            surface,
            filter: Filter::default(),
            sort: (Column::Name, false),
            like: None,
            rows: Vec::new(),
            names: Vec::new(),
            selected: None,
            scroll_to_selected: false,
            asked: HashSet::new(),
            loop_on: false,
            knob_turn: 12.0,
            knob_color: CAP,
            counts: [0; Kind::ALL.len()],
            form_counts: [0; 3],
            arranged: Instant::now(),
            dirty: true,
            results_changed: false,
            paused: false,
            wide_fonts: false,
            checked_names: 0,
            message,
            silent_since: None,
            last_save: Instant::now(),
        }
    }

    pub fn reading(&self) -> Reading<'_> {
        Reading { settings: &self.settings }
    }

    pub fn entry(&self, id: u32) -> Option<&Entry> {
        self.lib.entries.get(id as usize)
    }

    pub fn current(&self) -> Option<(&Entry, Option<&Analysis>)> {
        let e = self.entry(self.selected?)?;
        Some((e, e.status.ready()))
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }

    pub fn refilter(&mut self) {
        self.dirty = true;
        self.scroll_to_selected = true;
    }

    pub fn select(&mut self, id: u32, play: bool) {
        let changed = self.selected != Some(id);
        self.selected = Some(id);
        if play && (changed || !self.player.playing()) {
            self.play(id);
        }
    }

    pub fn play(&mut self, id: u32) {
        let Some(e) = self.entry(id) else { return };
        let looped = e.status.ready().is_some_and(|a| a.form == Form::Loop);
        let path = e.path.clone();
        self.loop_on = looped;
        self.player.play(&path, looped);
        self.silent_since = None;
        self.apply_volume();
        if let Some(e) = self.player.error.clone() {
            self.say(e);
        }
    }

    pub fn apply_volume(&self) {
        let mut v = self.settings.volume;
        if self.settings.level_previews
            && let Some(a) = self.current().and_then(|c| c.1)
        {
            // Turn loud files down to -16 LUFS; never boost quiet ones into clipping.
            // The player squares the control, so halve the exponent here.
            v *= 10f32.powf((-16.0 - a.levels.lufs).clamp(-24.0, 0.0) / 40.0);
        }
        self.player.set_volume(v);
    }

    pub fn toggle_play(&mut self) {
        let Some(id) = self.selected else { return };
        let same = self.entry(id).is_some_and(|e| Some(&e.path) == self.player.path.as_ref());
        if same {
            self.player.toggle();
            self.silent_since = None;
        } else {
            self.play(id);
        }
    }

    /// Narrow the list to sounds that sit well with this one.
    pub fn goes_with(&mut self, id: u32) {
        let Some(e) = self.entry(id) else { return };
        let Some(a) = e.status.ready() else { return };
        let r = self.reading();
        let key = r.key(a);
        let tempo = r.tempo(e, a).map(|t| ((t.0 * 0.94).round(), (t.0 * 1.06).round()));
        if key.is_none() && tempo.is_none() {
            self.say("This sound has no key or tempo to match against");
            return;
        }
        let root = self.filter.root;
        self.filter = Filter { key, tempo, root, ..Default::default() };
        self.sort = (Column::Name, false);
        self.like = None;
        self.refilter();
    }

    pub fn find_similar(&mut self, id: u32) {
        let root = self.filter.root;
        self.filter = Filter { root, ..Default::default() };
        self.like = Some(id);
        self.sort = (Column::Likeness, false);
        self.refilter();
    }

    pub fn copy_file(&mut self, id: u32) {
        let Some(path) = self.entry(id).map(|e| e.path.clone()) else { return };
        match arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&[path])) {
            Ok(()) => self.say("File copied. Paste it into your DAW or a folder."),
            Err(e) => self.say(format!("Could not copy the file: {e}")),
        }
    }

    pub fn reveal(&mut self, id: u32) {
        let Some(path) = self.entry(id).map(|e| e.path.clone()) else { return };
        if opener::reveal(&path).is_err()
            && let Some(dir) = path.parent()
            && let Err(e) = opener::open(dir)
        {
            self.say(format!("Could not open the folder: {e}"));
        }
    }

    pub fn fix_tempo(&mut self, id: u32, bpm: Option<f32>) {
        let Some(key) = self.entry(id).map(|e| e.path.to_string_lossy().into_owned()) else { return };
        match bpm {
            Some(b) => self.settings.tempo_fixes.insert(key, b),
            None => self.settings.tempo_fixes.remove(&key),
        };
        self.dirty = true;
    }

    fn add_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for p in paths {
            let p = std::path::absolute(&p).unwrap_or(p);
            // A folder inside one that is already listed would show everything twice.
            if let Some(outer) = self.settings.folders.iter().find(|f| p != **f && p.starts_with(f)) {
                let text = format!("Already included in {}", outer.file_name().unwrap_or(outer.as_os_str()).to_string_lossy());
                self.say(text);
                continue;
            }
            self.lib.add(&p);
            if !self.settings.folders.contains(&p) {
                self.settings.folders.push(p);
            }
        }
        self.dirty = true;
    }

    fn choose_folder(&mut self) {
        if let Some(p) = rfd::FileDialog::new().set_title("Choose a folder of sounds").pick_folder() {
            self.add_paths([p]);
        }
    }

    fn remove_folder(&mut self, id: usize) {
        if let Some(Some(r)) = self.lib.roots.get(id) {
            let path = r.path.clone();
            self.settings.folders.retain(|f| *f != path);
        }
        self.player.stop();
        self.lib.remove_root(id);
        // Entry numbers shift, so anything remembered by number is dropped.
        self.selected = None;
        self.like = None;
        if self.sort.0 == Column::Likeness {
            self.sort = (Column::Name, false);
        }
        self.asked.clear();
        self.filter.root = None;
        self.rows.clear();
        self.names.clear();
        self.checked_names = 0;
        self.dirty = true;
    }

    fn export(&mut self) {
        let Some(path) = rfd::FileDialog::new().set_title("Export this list").set_file_name("needle.csv").add_filter("Spreadsheet (CSV)", &["csv"]).add_filter("JSON lines", &["json", "jsonl"]).save_file() else {
            return;
        };
        let write = || -> std::io::Result<()> {
            let mut out = std::io::BufWriter::new(std::fs::File::create(&path)?);
            let rows = self.rows.iter().filter_map(|&i| self.entry(i)).filter_map(|e| Some((e.path.as_path(), e.status.ready()?)));
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("jsonl")) {
                export::json(&mut out, rows, self.settings.trust_labels)?;
            } else {
                export::csv(&mut out, rows, self.settings.trust_labels, self.settings.notation)?;
            }
            std::io::Write::flush(&mut out)
        };
        let text = match write() {
            Ok(()) => format!("Exported {} sounds", grouped(self.rows.len())),
            Err(e) => format!("Could not export: {e}"),
        };
        self.say(text);
    }

    fn rearrange(&mut self) {
        let results_matter = self.sort.0 != Column::Name || self.filter.narrows();
        let stale = self.results_changed && self.arranged.elapsed() > Duration::from_millis(if results_matter { 500 } else { 250 });
        if !self.dirty && !stale {
            return;
        }
        if self.names.len() != self.lib.entries.len() {
            self.names = view::by_name(&self.lib.entries);
        }
        let like = self.like.and_then(|i| self.entry(i)).and_then(|e| e.status.ready()).cloned();
        self.rows = view::arrange(&self.lib.entries, &self.names, &self.filter, self.sort, like.as_ref(), &self.reading());
        self.counts = [0; Kind::ALL.len()];
        self.form_counts = [0; 3];
        for a in self.lib.entries.iter().filter(|e| self.filter.root.is_none_or(|r| r == e.root)).filter_map(|e| e.status.ready()) {
            self.form_counts[a.form as usize] += 1;
            if self.filter.form.is_none_or(|f| f == a.form) {
                self.counts[a.kind(self.settings.trust_labels).0 as usize] += 1;
            }
        }
        self.dirty = false;
        self.results_changed = false;
        self.arranged = Instant::now();
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let search = egui::Id::unique("search");
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ctx.memory_mut(|m| m.request_focus(search));
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.choose_folder();
        }
        // Arrows leave the search box for the list, so results can be auditioned while typing.
        let in_search = ctx.memory(|m| m.has_focus(search));
        if !typing || in_search {
            let page = 12;
            let mut step = 0i64;
            ctx.input_mut(|i| {
                step += i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown) as i64;
                step -= i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp) as i64;
                step += page * i.count_and_consume_key(Modifiers::NONE, Key::PageDown) as i64;
                step -= page * i.count_and_consume_key(Modifiers::NONE, Key::PageUp) as i64;
                if !in_search {
                    if i.consume_key(Modifiers::NONE, Key::Home) {
                        step = i64::MIN / 2;
                    }
                    if i.consume_key(Modifiers::NONE, Key::End) {
                        step = i64::MAX / 2;
                    }
                }
            });
            if step != 0 && !self.rows.is_empty() {
                let at = self.selected.and_then(|s| self.rows.iter().position(|r| *r == s));
                let next = at.map_or(0, |a| (a as i64).saturating_add(step).clamp(0, self.rows.len() as i64 - 1) as usize);
                self.select(self.rows[next], self.settings.autoplay);
                self.scroll_to_selected = true;
            }
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ctx) {
            if self.filter.narrows() || self.like.is_some() {
                self.clear_filters();
            }
            ctx.memory_mut(|m| m.surrender_focus(search));
        }
        if !typing {
            // Consumed so a focused button is not pressed as well.
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
                self.toggle_play();
            }
            if ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)))
                && let Some(id) = self.selected
            {
                self.copy_file(id);
            }
        }
    }

    fn clear_filters(&mut self) {
        self.filter = Filter::default();
        if self.like.take().is_some() || self.sort.0 == Column::Likeness {
            self.sort = (Column::Name, false);
        }
        self.refilter();
    }

    fn top_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 8.0;

        let width = (rect.width() * 0.36).clamp(240.0, 460.0);
        let (field, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        self.surface.well(ui.painter(), field, 5);
        icons::search(ui.painter(), pos2(field.left() + 18.0, field.center().y), QUIET);
        let inner = Rect::from_min_max(field.min + vec2(34.0, 0.0), field.max - vec2(30.0, 0.0));
        let edit = egui::TextEdit::singleline(&mut self.filter.text)
            .id(egui::Id::unique("search"))
            .frame(egui::Frame::NONE)
            .font(body(14.0))
            .align(Align2::LEFT_CENTER)
            .hint_text(RichText::new("Search names, or try “Am”, “128”, “kick”").color(FAINT));
        let typed = ui.new_child(UiBuilder::new().max_rect(inner)).put(inner, edit);
        if typed.has_focus() {
            ui.painter().rect_stroke(field, 5, Stroke::new(1.5, LAMP.gamma_multiply(0.8)), StrokeKind::Inside);
        }
        if typed.changed() {
            self.refilter();
        }
        if !self.filter.text.is_empty() {
            let x = Rect::from_center_size(pos2(field.right() - 16.0, field.center().y), vec2(24.0, 24.0));
            let r = ui.interact(x, egui::Id::unique("clear search"), Sense::click()).on_hover_text("Clear search");
            icons::cross(ui.painter(), x.center(), if r.hovered() { LEGEND } else { QUIET });
            if r.clicked() {
                self.filter.text.clear();
                self.refilter();
            }
        }

        ui.add_space(4.0);
        let notation = self.settings.notation;
        let label = match self.filter.key {
            Some(k) if self.filter.neighbours => format!("Mixes with {}", k.show(notation)),
            Some(k) => format!("Key {}", k.show(notation)),
            None => "Key".into(),
        };
        let wide = |s: &str| 28.0 + s.chars().count() as f32 * 6.7;
        let r = widgets::lamp_button(ui, &mut self.motion, vec2(wide(&label).max(64.0), 32.0), &label, self.filter.key.is_some(), LAMP);
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).gap(6.0).show(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if let Some(k) = widgets::key_wheel(ui, &mut self.motion, 268.0, self.filter.key, self.filter.neighbours, notation) {
                self.filter.key = (self.filter.key != Some(k)).then_some(k);
                self.dirty = true;
            }
            if ui.checkbox(&mut self.filter.neighbours, "Include keys that mix well").changed() {
                self.dirty = true;
            }
        });

        let label = match self.filter.tempo {
            Some((a, b)) if a == b => format!("{a} BPM"),
            Some((a, b)) => format!("{a} to {b} BPM"),
            None => "Tempo".into(),
        };
        let r = widgets::lamp_button(ui, &mut self.motion, vec2(wide(&label).max(72.0), 32.0), &label, self.filter.tempo.is_some(), LAMP);
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).gap(6.0).show(|ui| self.tempo_menu(ui));

        if self.filter.narrows() || self.like.is_some() {
            let r = widgets::lamp_button(ui, &mut self.motion, vec2(74.0, 32.0), "Show all", false, LAMP).on_hover_text("Clear every filter (Esc)");
            if r.clicked() {
                self.clear_filters();
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let r = widgets::icon_button(ui, &mut self.motion, vec2(36.0, 32.0), "Settings", false, LAMP, icons::sliders);
            egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).align(egui::RectAlign::BOTTOM_END).gap(6.0).show(|ui| self.settings_menu(ui));
            if widgets::lamp_button(ui, &mut self.motion, vec2(66.0, 32.0), "Export", false, LAMP).on_hover_text("Save the listed sounds as CSV or JSON").clicked() {
                self.export();
            }
        });
    }

    fn tempo_menu(&mut self, ui: &mut Ui) {
        ui.set_width(236.0);
        let heard = self.current().and_then(|(e, a)| self.reading().tempo(e, a?)).map(|t| t.0);
        let (mut lo, mut hi) = self.filter.tempo.unwrap_or((heard.unwrap_or(120.0).round(), heard.unwrap_or(120.0).round()));
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("From");
            changed |= ui.add(egui::DragValue::new(&mut lo).range(40.0..=240.0).speed(0.5).max_decimals(1)).changed();
            ui.label("to");
            changed |= ui.add(egui::DragValue::new(&mut hi).range(40.0..=240.0).speed(0.5).max_decimals(1)).changed();
            ui.label("BPM");
        });
        if changed {
            // Dragging one end past the other carries it along.
            let was = self.filter.tempo.unwrap_or((lo, hi));
            if lo > hi {
                if lo != was.0 { hi = lo } else { lo = hi }
            }
            self.filter.tempo = Some((lo, hi));
            self.dirty = true;
        }
        ui.horizontal(|ui| {
            for (name, a, b) in [("80–100", 80.0, 100.0), ("120–130", 120.0, 130.0), ("138–150", 138.0, 150.0), ("170–180", 170.0, 180.0)] {
                ui.spacing_mut().item_spacing.x = 6.0;
                if widgets::lamp_button(ui, &mut self.motion, vec2(54.0, 26.0), name, self.filter.tempo == Some((a, b)), LAMP).clicked() {
                    self.filter.tempo = (self.filter.tempo != Some((a, b))).then_some((a, b));
                    self.dirty = true;
                }
            }
        });
        if ui.checkbox(&mut self.filter.octaves, "Include half and double time").changed() {
            self.dirty = true;
        }
    }

    fn settings_menu(&mut self, ui: &mut Ui) {
        ui.set_width(292.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new("Show keys as").color(QUIET));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for n in Notation::ALL {
                if widgets::lamp_button(ui, &mut self.motion, vec2(68.0, 28.0), n.label(), self.settings.notation == n, LAMP).clicked() {
                    self.settings.notation = n;
                }
            }
        });
        ui.label(RichText::new("Analysis speed").color(QUIET));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for e in Effort::ALL {
                if widgets::lamp_button(ui, &mut self.motion, vec2(92.0, 28.0), e.label(), self.settings.effort == e, LAMP).clicked() {
                    self.settings.effort = e;
                    self.lib.set_threads(e.threads());
                }
            }
        });
        ui.separator();
        if ui.checkbox(&mut self.settings.trust_labels, "Use key, tempo and type from names").on_hover_text("“Lead 04 128 BPM F#m” is taken at its word. Needle still listens, and marks sounds that disagree.").changed() {
            self.dirty = true;
        }
        ui.checkbox(&mut self.settings.autoplay, "Play sounds when selected");
        if ui.checkbox(&mut self.settings.level_previews, "Turn loud previews down").on_hover_text("Plays everything at no more than −16 LUFS. Files are not changed.").changed() {
            self.apply_volume();
        }
        if ui.checkbox(&mut self.settings.reduce_motion, "Reduce motion").changed() {
            self.motion.reduced = self.settings.reduce_motion;
        }
        ui.separator();
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.label(RichText::new(format!("Needle {}. Sounds stay on this computer and are never modified.", env!("CARGO_PKG_VERSION"))).color(QUIET).size(12.0));
        });
    }

    fn side(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        let ui = &mut ui;
        egui::ScrollArea::vertical().id_salt("side").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut remove = None;
            for (id, root) in self.lib.roots.clone().into_iter().enumerate() {
                let Some(root) = root else { continue };
                let name = root.path.file_name().map_or_else(|| root.path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
                let on = self.filter.root == Some(id);
                let count = if root.missing { "offline".into() } else { grouped(root.files) };
                let (r, x) = self.side_row(ui, ("root", id), &name, &count, on, true, !root.missing);
                let r = r.on_hover_text(if root.missing { format!("{} is not connected", root.path.display()) } else { root.path.display().to_string() });
                r.context_menu(|ui| {
                    if ui.button("Scan again").clicked() {
                        self.lib.rescan(id);
                        ui.close();
                    }
                    if ui.button("Remove from Needle").on_hover_text("The files stay where they are").clicked() {
                        remove = Some(id);
                        ui.close();
                    }
                });
                if x {
                    remove = Some(id);
                } else if r.clicked() {
                    self.filter.root = (!on).then_some(id);
                    self.refilter();
                }
            }
            if let Some(id) = remove {
                self.remove_folder(id);
            }
            ui.add_space(4.0);
            if widgets::lamp_button(ui, &mut self.motion, vec2(SIDE - 12.0, 28.0), "Add folder", false, LAMP).clicked() {
                self.choose_folder();
            }
            ui.add_space(14.0);

            for f in Form::ALL {
                let on = self.filter.form == Some(f);
                let name = match f { Form::OneShot => "One-shots", Form::Loop => "Loops", Form::Song => "Songs" };
                let n = self.form_counts[f as usize];
                if self.side_row(ui, ("form", f as usize), name, &grouped(n), on, false, n > 0).0.clicked() {
                    self.filter.form = (!on).then_some(f);
                    self.refilter();
                }
            }
            ui.add_space(12.0);
            for k in Kind::ALL {
                let n = self.counts[k as usize];
                let on = self.filter.kinds.contains(&k);
                if n == 0 && !on {
                    continue;
                }
                let r = self.side_row(ui, ("kind", k as usize), k.label(), &grouped(n), on, false, true).0;
                if r.clicked() {
                    // Plain click picks one, with Ctrl or Shift it adds.
                    let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                    let alone = self.filter.kinds.len() == 1;
                    match (on, add) {
                        (true, true) => self.filter.kinds.retain(|x| *x != k),
                        (true, false) if alone => self.filter.kinds.clear(),
                        (false, true) => self.filter.kinds.push(k),
                        _ => self.filter.kinds = vec![k],
                    }
                    self.refilter();
                }
            }
        });
    }

    /// A legend with a pilot lamp and a count. Returns the row and whether its cross was clicked.
    #[allow(clippy::too_many_arguments)]
    fn side_row(&mut self, ui: &mut Ui, id: (&str, usize), name: &str, count: &str, on: bool, removable: bool, strong: bool) -> (egui::Response, bool) {
        let (rect, r) = ui.allocate_exact_size(vec2(SIDE - 12.0, 25.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, name));
        let hover = self.motion.to((id.0, id.1, "h"), r.hovered() as u8 as f32, QUICK);
        let lit = self.motion.to((id.0, id.1, "l"), on as u8 as f32, QUICK).clamp(0.0, 1.0);
        let p = ui.painter();
        p.rect_filled(rect, 4, light((hover * 16.0 + lit * 12.0) as u8));
        if r.has_focus() {
            p.rect_stroke(rect, 4, Stroke::new(1.5, LAMP), StrokeKind::Inside);
        }
        let lamp = pos2(rect.left() + 11.0, rect.center().y);
        if lit > 0.01 {
            p.add(egui::Shadow { offset: [0, 0], blur: 9, spread: 1, color: LAMP.gamma_multiply(0.55 * lit) }.as_shape(Rect::from_center_size(lamp, vec2(6.0, 6.0)), CornerRadius::same(3)));
        }
        p.circle_filled(lamp + vec2(0.0, 0.8), 3.8, light(28));
        p.circle_filled(lamp, 3.6, dark(150));
        p.circle_filled(lamp, 2.7, mix(theme::shade(LAMP, -0.68), LAMP, lit));
        let mut cross = false;
        let right = if removable && r.hovered() {
            let x = Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), vec2(20.0, 20.0));
            let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| x.contains(q));
            icons::cross(p, x.center(), if over { LEGEND } else { FAINT });
            cross = over && r.clicked();
            rect.right() - 26.0
        } else {
            p.text(pos2(rect.right() - 6.0, rect.center().y), Align2::RIGHT_CENTER, count, legend(12.5), QUIET).left() - 6.0
        };
        let ink = if strong { LEGEND } else { FAINT };
        let mut job = egui::text::LayoutJob::simple_singleline(name.into(), body(13.5), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(right - rect.left() - 23.0);
        let name = p.layout_job(job);
        p.galley(pos2(rect.left() + 23.0, rect.center().y - name.size().y / 2.0), name, ink);
        (r, cross)
    }

    fn foot(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut ui;
        let (done, total) = self.lib.progress();
        if self.message.as_ref().is_some_and(|m| m.1.elapsed() > Duration::from_secs(6)) {
            self.message = None;
        }
        let text = if let Some((m, _)) = &self.message {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
            m.clone()
        } else if total == 0 {
            String::new()
        } else if self.rows.len() == total {
            format!("{} sounds", grouped(total))
        } else {
            format!("{} of {} sounds", grouped(self.rows.len()), grouped(total))
        };
        ui.label(RichText::new(text).color(if self.message.is_some() { LAMP } else { QUIET }).size(12.5));
        let show = self.motion.to("progress", (done < total) as u8 as f32, SMOOTH).clamp(0.0, 1.0);
        if show > 0.02 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.set_opacity(show);
                let draw = if self.paused { icons::play } else { icons::pause };
                let name = if self.paused { "Resume listening" } else { "Pause listening" };
                let (hit, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                let c = if r.hovered() { LEGEND } else { QUIET };
                draw(&ui.painter().with_clip_rect(hit), hit.center(), c);
                if r.on_hover_text(name).clicked() {
                    self.paused = !self.paused;
                    self.lib.set_paused(self.paused);
                }
                let (bar, _) = ui.allocate_exact_size(vec2(180.0, 7.0), Sense::hover());
                self.surface.well(ui.painter(), bar, 3);
                let part = self.motion.to("progress bar", done as f32 / total.max(1) as f32, SMOOTH).clamp(0.0, 1.0);
                let fill = Rect::from_min_size(bar.min + vec2(1.5, 1.5), vec2((bar.width() - 3.0) * part, 4.0));
                ui.painter().rect_filled(fill, 2, if self.paused { FAINT } else { LAMP });
                let left = total - done;
                ui.label(RichText::new(if self.paused { format!("Paused, {} to go", grouped(left)) } else { format!("Listening, {} to go", grouped(left)) }).color(QUIET).size(12.5));
            });
        }
    }

    fn empty(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter();
        let c = rect.center();
        let scanning = self.lib.roots.iter().flatten().any(|r| r.scanning);
        let (title, hint) = if self.lib.roots.iter().flatten().next().is_none() {
            ("Drop your samples here", "Folders, loops, one-shots or whole songs. Needle finds key, tempo and type on its own.")
        } else if self.lib.entries.is_empty() && scanning {
            ("Looking for sounds", "")
        } else if self.lib.entries.is_empty() {
            ("No sounds in these folders", "Needle reads WAV, AIFF, FLAC, MP3, AAC, ALAC, Ogg and CAF.")
        } else if self.lib.busy() && self.filter.narrows() {
            ("Nothing matches yet", "Needle is still listening. Matches appear here as they are found.")
        } else {
            ("Nothing matches", "Try fewer words or a wider tempo range.")
        };
        p.text(c - vec2(0.0, 38.0), Align2::CENTER_CENTER, title, body(22.0), LEGEND);
        let mut job = egui::text::LayoutJob::simple(hint.into(), body(13.5), QUIET, (rect.width() - 48.0).min(400.0));
        job.halign = egui::Align::Center;
        let hint = p.layout_job(job);
        let drop = hint.size().y;
        p.galley(c - vec2(0.0, 12.0), hint, QUIET);
        let size = vec2(132.0, 34.0);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(c + vec2(0.0, 24.0 + drop), size)));
        if self.lib.entries.is_empty() && !scanning {
            if widgets::lamp_button(&mut ui, &mut self.motion, size, "Choose folder", true, LAMP).clicked() {
                self.choose_folder();
            }
        } else if self.filter.narrows() && widgets::lamp_button(&mut ui, &mut self.motion, size, "Show all", false, LAMP).clicked() {
            self.clear_filters();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        self.motion.begin(ctx.input(|i| i.stable_dt));
        if self.lib.poll() {
            self.results_changed = true;
        }
        if self.results_changed {
            ctx.request_repaint_after(Duration::from_millis(260));
        }
        // Load the large fonts only once a name needs them.
        if !self.wide_fonts {
            let fresh = &self.lib.entries[self.checked_names.min(self.lib.entries.len())..];
            if fresh.iter().any(|e| e.name.chars().any(|c| ('\u{2E80}'..'\u{FE00}').contains(&c))) {
                self.wide_fonts = true;
                install_fonts(ctx, true);
            }
            self.checked_names = self.lib.entries.len();
        }
        self.player.tick();
        if let Some(e) = self.player.error.take() {
            self.say(e);
        }
        if self.player.playing() {
            self.silent_since = None;
            ctx.request_repaint();
        } else if self.player.path.is_some() {
            let since = *self.silent_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(400) {
                self.player.sleep();
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        self.keys(ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.add_paths(dropped);
        }
        self.rearrange();

        let full = ui.max_rect();
        self.surface.plate(ui.painter(), full);
        let area = full.shrink2(vec2(GAP, 0.0));
        let top = Rect::from_min_size(area.min, vec2(area.width(), TOP));
        let foot = Rect::from_min_max(pos2(area.left(), area.bottom() - FOOT), area.max);
        let mid = Rect::from_min_max(pos2(area.left(), top.bottom()), pos2(area.right(), foot.top()));
        let side = Rect::from_min_size(mid.min, vec2(SIDE, mid.height()));
        let strip = Rect::from_min_max(pos2(mid.right() - STRIP, full.top() + GAP), mid.max);
        let list = Rect::from_min_max(pos2(side.right() + 4.0, mid.top()), pos2(strip.left() - GAP, mid.bottom()));

        self.top_bar(ui, Rect::from_min_max(top.min, pos2(list.right(), top.bottom())));
        self.side(ui, side);
        self.surface.well(ui.painter(), list, 6);
        if self.rows.is_empty() {
            self.empty(ui, list);
        } else {
            self.list(ui, list.shrink(1.0), frame);
        }
        self.strip(ui, strip);
        self.foot(ui, foot);

        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let t = self.motion.to("drop", hovering as u8 as f32, QUICK).clamp(0.0, 1.0);
        if t > 0.01 {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            p.rect_filled(list, 6, WELL.gamma_multiply(0.88 * t));
            p.rect_stroke(list, 6, Stroke::new(2.5, LAMP.gamma_multiply(t)), StrokeKind::Inside);
            p.text(list.center(), Align2::CENTER_CENTER, "Drop to add", body(22.0), LEGEND.gamma_multiply(t));
        }

        if self.motion.moving() {
            ctx.request_repaint();
        }
        if self.settings != self.saved && self.last_save.elapsed() > Duration::from_secs(1) {
            self.last_save = Instant::now();
            match self.settings.save(&settings::config_file()) {
                Ok(()) => self.saved = self.settings.clone(),
                Err(e) => self.say(format!("Could not save settings: {e}")),
            }
        } else if self.settings != self.saved {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if let Some(r) = ctx.input(|i| i.viewport().inner_rect)
            && !ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false))
        {
            self.settings.window = [r.width().round(), r.height().round()];
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        PLATE.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        let _ = self.settings.save(&settings::config_file());
    }
}

pub fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn clock(seconds: f32) -> String {
    if seconds < 10.0 {
        format!("{seconds:.2}s")
    } else if seconds < 60.0 {
        format!("{seconds:.1}s")
    } else {
        format!("{}:{:02}", seconds as u32 / 60, seconds as u32 % 60)
    }
}

pub fn show_bpm(b: f32) -> String {
    if (b - b.round()).abs() < 0.05 { format!("{b:.0}") } else { format!("{b:.1}") }
}
