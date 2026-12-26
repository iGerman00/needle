//! Window layout and the state behind it.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, CornerRadius, Event, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use needle_core::{Analysis, Form, Kind, Notation, key::Naming};
use needle_library::{Entry, Library, export};

use crate::correct::Taps;
use crate::desktop::bell::{Ask, Bell, Order};
use crate::desktop::tray::{self, Tray};
use crate::desktop::{self, Desktop, News, link, quick};
use crate::motion::{Motion, QUICK, SMOOTH};
use crate::page::Page;
use crate::rename::Renaming;
use crate::player::Player;
use crate::settings::{self, Effort, Settings};
use crate::card::Cover;
use crate::genie::Genie;
use crate::glyphs::Glyphs;
use crate::litter::Litter;
use crate::deck::{self, Record, Turntable};
use crate::stage::{self, Change, Ghost};
use crate::burn::Burn;
use crate::update::{self, Updates};
use crate::theme::{self, *};
use crate::view::{self, Column, Filter, Reading};
use crate::widgets::{self, icons};
use crate::widgets::Tip as _;

const TOP: f32 = 58.0;
const SIDE: f32 = 184.0;
const STRIP: f32 = 304.0;
const FOOT: f32 = 30.0;
const GAP: f32 = 12.0;
/// Height of the strip along the bottom of the small window.
const BAR: f32 = 74.0;
/// The same with room for a second row of buttons, and the window height that takes.
const TALL_BAR: f32 = 112.0;
const TALL: f32 = 470.0;
/// Under this width the filters leave the search row for the one below.
const NARROW: f32 = 560.0;

/// A list made to match one sound.
pub struct Match {
    pub id: u32,
    /// The filter that finds sounds to mix, or none when sorted by likeness.
    to: Option<Filter>,
    was: Filter,
    sort: (Column, bool),
}

pub struct App {
    pub lib: Library,
    /// The page not on show.
    pub aside: Page,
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
    pub names: Vec<u32>,
    pub selected: Option<u32>,
    /// Several sounds chosen with Ctrl or Shift, to drag or correct together.
    pub picked: BTreeSet<u32>,
    pub scroll_to_selected: bool,
    /// Waiting rows already moved to the front of the queue.
    pub asked: HashSet<u32>,
    pub loop_on: bool,
    /// Playing before it was analysed, so whether to loop is still open.
    pub loop_open: bool,
    pub knob_turn: f32,
    pub knob_color: egui::Color32,
    pub counts: [usize; Kind::ALL.len()],
    pub form_counts: [usize; 3],
    arranged: Instant,
    dirty: bool,
    results_changed: bool,
    pub paused: bool,
    message: Option<(String, Instant)>,
    silent_since: Option<Instant>,
    last_save: Instant,
    pub taps: Taps,
    pub desktop: Desktop,
    /// Files from another program are over the window.
    hovering: bool,
    pub dragging: bool,
    /// The press that began a drag ends elsewhere, so its release is made up here.
    let_go: bool,
    /// Select this sound as soon as it is listed.
    pub sought: Option<PathBuf>,
    bell: Arc<Bell>,
    orders: Receiver<Order>,
    tray: Option<Tray>,
    /// Closing really means it this time.
    quitting: bool,
    /// As the window library last had it.
    in_front: bool,
    minimized: bool,
    /// The desktop hides minimized windows itself.
    desktop_tucks: bool,
    /// Brought up by the quick key: Escape puts it away again.
    called: bool,
    /// Walking the list from the search box, where Space plays instead of typing.
    auditioning: bool,
    watch: Option<quick::Watch>,
    way: quick::Way,
    menu_key: bool,
    choice: Option<Receiver<Choice>>,
    held: bool,
    /// Folder numbers that are really files added on their own.
    pub singles: BTreeSet<usize>,
    /// The match on show, and the list to go back to.
    pub matched: Option<Match>,
    pub genie: Genie,
    pub glyphs: Glyphs,
    /// Cards torn off and thrown away.
    pub litter: Litter,
    pub table: Turntable,
    burn: Burn,
    updates: Updates,
    /// The one on an empty page.
    idle_table: Turntable,
    pub cover: Cover,
    /// Sounds whose best guess was asked for.
    pub guessed: HashSet<PathBuf>,
    /// How far the list is stretched past its end.
    pub pull: f32,
    pub next: Option<Change>,
    ghost: Option<Ghost>,
    /// Waiting for a yes before these leave the library.
    pub leaving: Option<Vec<PathBuf>>,
    pub renaming: Option<Renaming>,
    /// Every renaming since the start, old names first, to undo them.
    pub renamed: Vec<Vec<(PathBuf, PathBuf)>>,
    /// The message that comes with a way to undo it.
    pub undo_note: Option<String>,
    /// The key wheel at the top sets what to pitch to rather than what to list.
    aiming: bool,
    /// Where the selected row was last drawn.
    pub row_at: Rect,
}

/// What came back from a file dialog.
enum Choice {
    Folder(PathBuf),
    Files(Vec<PathBuf>),
    Export(PathBuf),
    Nothing,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, settings: Settings, extra: Vec<PathBuf>, listener: Option<link::Listener>) -> Self {
        let surface = Surface::install(&cc.egui_ctx, settings.boring);
        let ctx = cc.egui_ctx.clone();
        // Results arrive in bursts; a short delay folds them into one frame.
        let wake = Arc::new(move || ctx.request_repaint_after(Duration::from_millis(40)));
        let mut lib = Library::open(&settings::cache_file(), settings.effort.threads(), wake.clone());
        lib.keep_fixes_in(&settings::fixes_file());
        lib.keep_removed_in(&settings::removed_file());
        for f in &settings.folders {
            lib.add(f);
        }
        let ctx = cc.egui_ctx.clone();
        let desktop = Desktop::new(cc, Arc::new(move || ctx.request_repaint()));
        let (tx, orders) = channel();
        let bell = Arc::new(Bell::new(desktop.raiser(), tx, cc.egui_ctx.clone()));
        if let Some(listener) = listener {
            let bell = bell.clone();
            std::thread::spawn(move || {
                loop {
                    let Some(call) = listener.next() else {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    };
                    bell.ring(Ask::Call(call.paths), call.token);
                }
            });
        }
        #[cfg(target_os = "linux")]
        quick::menu::repair();
        let way = quick::way(desktop.is_wayland());
        let message = lib.cache_error.clone().map(|e| (format!("Results will not be remembered: {e}"), Instant::now()));
        let checking = settings.checking;
        let settings = Settings { checking: false, ..settings };
        let mut app = Self {
            lib,
            aside: Page::new(Library::unsaved(1, wake)),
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
            loop_open: false,
            knob_turn: 12.0,
            knob_color: cap_face(),
            counts: [0; Kind::ALL.len()],
            form_counts: [0; 3],
            arranged: Instant::now(),
            dirty: true,
            results_changed: false,
            paused: false,
            message,
            silent_since: None,
            last_save: Instant::now(),
            picked: BTreeSet::new(),
            taps: Taps::default(),
            desktop,
            hovering: false,
            dragging: false,
            let_go: false,
            sought: None,
            bell,
            orders,
            tray: None,
            quitting: false,
            in_front: true,
            minimized: false,
            desktop_tucks: false,
            called: false,
            auditioning: false,
            watch: None,
            way,
            menu_key: menu_key(),
            choice: None,
            held: false,
            singles: BTreeSet::new(),
            matched: None,
            genie: Genie::default(),
            glyphs: Glyphs::default(),
            litter: Litter::default(),
            table: Turntable::default(),
            burn: Burn::default(),
            updates: Updates::default(),
            idle_table: Turntable::default(),
            cover: Cover::default(),
            guessed: HashSet::new(),
            pull: 0.0,
            next: None,
            ghost: None,
            leaving: None,
            renaming: None,
            renamed: Vec::new(),
            undo_note: None,
            aiming: false,
            row_at: Rect::ZERO,
        };
        if app.settings.on_top {
            app.keep_on_top(&cc.egui_ctx);
        }
        if app.settings.quick_key && way == quick::Way::Ourselves {
            app.watch_keys();
        }
        if app.settings.tray {
            app.show_tray();
        }
        if app.settings.minimize_to_tray {
            app.tuck_minimized();
        }
        app.turn_to(checking);
        app.take_in(extra);
        app.focus_search(&cc.egui_ctx);
        app
    }

    /// The sounds an action on `id` applies to, in list order.
    pub fn targets(&self, id: u32) -> Vec<u32> {
        if self.picked.contains(&id) { self.rows.iter().copied().filter(|r| self.picked.contains(r)).collect() } else { vec![id] }
    }

    /// Something shown in the list changed, but not which sound is selected.
    pub fn redraw_list(&mut self) {
        self.dirty = true;
    }

    pub fn drag_out(&mut self, id: u32, frame: &eframe::Frame) {
        let paths: Vec<PathBuf> = self.targets(id).into_iter().filter_map(|i| Some(self.entry(i)?.path.clone())).collect();
        match self.desktop.drag(frame, &paths) {
            Ok(()) => {
                self.dragging = true;
                self.let_go = true;
            }
            Err(e) => self.say(format!("Could not start dragging: {e}")),
        }
    }

    fn keep_on_top(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.settings.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
    }

    fn watch_keys(&mut self) {
        let bell = self.bell.clone();
        match quick::Watch::start(move || bell.ring(Ask::Call(Vec::new()), None)) {
            Ok(w) => self.watch = Some(w),
            Err(e) => {
                self.settings.quick_key = false;
                self.say(format!("Could not use {}: {e}", quick::KEYS));
            }
        }
    }

    fn show_tray(&mut self) {
        match Tray::new(self.bell.clone()) {
            Ok(t) => self.tray = Some(t),
            Err(e) => self.say(format!("Could not show the {} icon: {e}", tray::PLACE)),
        }
    }

    fn follow(&mut self, order: Order, ctx: &egui::Context) {
        match order {
            Order::Show(paths) => {
                self.called = true;
                self.take_in(paths);
                self.focus_search(ctx);
            }
            Order::PutAway => self.put_away(ctx),
            Order::ChooseFiles => {
                self.turn_to(true);
                self.choose_files(ctx);
            }
            Order::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Out of sight and quiet, picking up where it was when called again.
    fn put_away(&mut self, ctx: &egui::Context) {
        self.quiet();
        self.hide(ctx, false);
    }

    fn quiet(&mut self) {
        if self.player.playing() {
            self.player.toggle();
        }
    }

    /// `away`: off the taskbar as well, leaving only the tray icon.
    fn hide(&mut self, ctx: &egui::Context, away: bool) {
        let by_desktop = self.desktop.hide(away);
        let gone = away && !by_desktop && !self.desktop.is_wayland();
        self.bell.put_away(gone);
        if !by_desktop {
            ctx.send_viewport_cmd(if gone { egui::ViewportCommand::Visible(false) } else { egui::ViewportCommand::Minimized(true) });
        }
    }

    /// Pass the choice on to a desktop that sees to minimized windows itself.
    fn tuck_minimized(&mut self) {
        self.desktop_tucks = self.desktop.tuck_minimized(self.settings.minimize_to_tray && self.tray.is_some());
    }

    /// Follow a window minimized by its own button to the tray.
    fn watch_minimizing(&mut self, ctx: &egui::Context, in_front: bool, minimized: bool) {
        let before = std::mem::replace(&mut self.minimized, minimized);
        let was_in_front = std::mem::replace(&mut self.in_front, in_front);
        if !self.settings.minimize_to_tray || self.tray.is_none() || self.desktop_tucks || !self.desktop.can_tuck() {
            return;
        }
        if minimized && !before && tray::in_place() {
            self.desktop.withdraw();
            self.hide(ctx, true);
        } else if was_in_front && !in_front {
            // Word of the lost focus can come before the window counts as minimized.
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    fn focus_search(&mut self, ctx: &egui::Context) {
        let id = egui::Id::unique("search");
        self.auditioning = false;
        ctx.memory_mut(|m| m.request_focus(id));
        // Select what is there, so typing starts a new search.
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        let end = egui::text::CCursor::new(self.filter.text.chars().count());
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
        state.store(ctx, id);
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

    pub fn last_said(&self) -> Option<String> {
        self.message.as_ref().map(|m| m.0.clone())
    }

    pub fn refilter(&mut self) {
        self.picked.clear();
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
        let looped = e.status.ready().is_some_and(|a| a.form() == Form::Loop);
        let path = e.path.clone();
        self.loop_open = e.status.ready().is_none();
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

    /// Play the selected sound from its beginning, whatever it is doing now.
    pub fn restart(&mut self) {
        let Some(id) = self.selected else { return };
        if self.entry(id).is_some_and(|e| Some(&e.path) == self.player.path.as_ref()) {
            self.player.seek(0.0);
            if !self.player.playing() {
                self.player.toggle();
            }
            self.silent_since = None;
        } else {
            self.play(id);
        }
    }

    /// Narrow the list to sounds that sit well with this one, or undo that.
    pub fn goes_with(&mut self, id: u32) {
        if self.mixing(id) {
            return self.unmatch();
        }
        let Some(e) = self.entry(id) else { return };
        let Some(a) = e.status.ready() else { return };
        let r = self.reading();
        let key = r.key(a);
        let tempo = r.tempo(a).map(|t| ((t.0 * 0.94).round(), (t.0 * 1.06).round()));
        if key.is_none() && tempo.is_none() {
            self.say("This sound has no key or tempo to match against");
            return;
        }
        let (root, single) = (self.filter.root, self.filter.single);
        let filter = Filter { key, tempo, root, single, ..Default::default() };
        self.start_match(Match { id, to: Some(filter.clone()), was: self.filter.clone(), sort: self.sort });
        self.filter = filter;
        self.sort = (Column::Name, false);
        self.like = None;
        self.refilter();
    }

    /// Sort everything by likeness to this one, or undo that.
    pub fn find_similar(&mut self, id: u32) {
        if self.like == Some(id) {
            return self.unmatch();
        }
        self.start_match(Match { id, to: None, was: self.filter.clone(), sort: self.sort });
        let (root, single) = (self.filter.root, self.filter.single);
        self.filter = Filter { root, single, ..Default::default() };
        self.like = Some(id);
        self.sort = (Column::Likeness, false);
        self.refilter();
    }

    /// Whether the list still shows what goes with this sound.
    pub fn mixing(&self, id: u32) -> bool {
        self.matched.as_ref().is_some_and(|m| m.id == id && m.to.as_ref() == Some(&self.filter))
    }

    /// From one match to the next, the way back stays the list before the first.
    fn start_match(&mut self, new: Match) {
        let chained = self.like.is_some() || self.matched.as_ref().is_some_and(|m| m.to.as_ref() == Some(&self.filter));
        self.matched = Some(match self.matched.take() {
            Some(old) if chained => Match { was: old.was, sort: old.sort, ..new },
            _ => new,
        });
    }

    fn unmatch(&mut self) {
        self.like = None;
        (self.filter, self.sort) = self.matched.take().map_or((Filter::default(), (Column::Name, false)), |m| (m.was, m.sort));
        self.refilter();
    }

    pub fn copy_file(&mut self, id: u32) {
        let paths: Vec<PathBuf> = self.targets(id).into_iter().filter_map(|i| Some(self.entry(i)?.path.clone())).collect();
        let n = paths.len();
        match arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&paths)) {
            Ok(()) => self.say(if n == 1 { "File copied".into() } else { format!("{n} files copied") }),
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

    /// Paths handed over from outside: folders are for keeping, files for a look.
    fn take_in(&mut self, paths: Vec<PathBuf>) {
        let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.is_dir());
        for (paths, checking) in [(folders, false), (files, true)] {
            if !paths.is_empty() {
                self.turn_to(checking);
                self.add_paths(paths);
            }
        }
    }

    pub fn add_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut unread = 0;
        self.ready_check();
        let kept = !self.settings.checking;
        for p in paths {
            let p = std::path::absolute(&p).unwrap_or(p);
            let folder = p.is_dir();
            if !folder {
                if !needle_core::decode::is_supported(&p) || !p.is_file() {
                    unread += 1;
                    continue;
                }
                // The first of several is the one to look at.
                self.sought.get_or_insert_with(|| p.clone());
            }
            // Adding something again is how to undo removing it.
            let back = match self.lib.bring_back(&p) {
                Ok(n) => n > 0,
                Err(e) => {
                    self.say(format!("Could not save the change: {e}"));
                    true
                }
            };
            // Anything inside a listed folder is there already.
            if kept && let Some(outer) = self.settings.folders.iter().find(|f| p != **f && p.starts_with(f)) {
                if back {
                    self.lib.add(outer);
                } else if folder {
                    let text = format!("Already included in {}", outer.file_name().unwrap_or(outer.as_os_str()).to_string_lossy());
                    self.say(text);
                }
                continue;
            }
            self.lib.add(&p);
            if kept && !self.settings.folders.contains(&p) {
                self.settings.folders.push(p);
            }
        }
        if unread > 0 {
            self.say(if unread == 1 { "Needle can’t read that kind of file".into() } else { format!("Skipped {unread} files Needle can’t read") });
        }
        self.dirty = true;
    }

    /// Show a sound that was just handed over, once it is in the list.
    fn show_sought(&mut self) {
        let Some(path) = &self.sought else { return };
        let Some(id) = self.lib.find(path).map(|i| i as u32) else {
            if !self.lib.roots.iter().flatten().any(|r| r.scanning) {
                self.sought = None;
            }
            return;
        };
        self.sought = None;
        self.lib.prioritise(id as usize);
        if !self.rows.contains(&id) {
            self.clear_filters();
        }
        self.dirty = true;
        self.scroll_to_selected = true;
        self.selected = None;
        self.select(id, self.settings.autoplay);
    }

    /// File dialogs run beside the window, which keeps drawing and answering.
    fn ask(&mut self, ctx: &egui::Context, dialog: impl FnOnce() -> Choice + Send + 'static) {
        if self.choice.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.choice = Some(rx);
        let ctx = ctx.clone();
        let run = move || {
            let _ = tx.send(dialog());
            ctx.request_repaint();
        };
        // macOS only allows dialogs on the main thread, where they nest properly.
        if cfg!(target_os = "macos") {
            run();
        } else {
            std::thread::spawn(run);
        }
    }

    pub fn choose_folder(&mut self, ctx: &egui::Context) {
        self.ask(ctx, || rfd::FileDialog::new().set_title("Choose a folder of sounds").pick_folder().map_or(Choice::Nothing, Choice::Folder));
    }

    pub fn choose_files(&mut self, ctx: &egui::Context) {
        self.ask(ctx, || {
            let dialog = rfd::FileDialog::new().set_title("Choose sounds to check").add_filter("Sounds", needle_core::decode::EXTENSIONS);
            dialog.pick_files().map_or(Choice::Nothing, Choice::Files)
        });
    }

    pub fn remove_folder(&mut self, id: usize) {
        if !self.settings.checking && let Some(Some(r)) = self.lib.roots.get(id) {
            let path = r.path.clone();
            self.settings.folders.retain(|f| *f != path);
        }
        self.player.stop();
        self.lib.remove_root(id);
        // Entry numbers shift, so anything remembered by number is dropped.
        self.selected = None;
        self.picked.clear();
        self.like = None;
        self.matched = None;
        if self.sort.0 == Column::Likeness {
            self.sort = (Column::Name, false);
        }
        self.asked.clear();
        self.filter.root = None;
        self.filter.single = false;
        self.rows.clear();
        self.names.clear();
        self.dirty = true;
    }

    fn choose_export(&mut self, ctx: &egui::Context) {
        self.ask(ctx, || {
            let dialog = rfd::FileDialog::new().set_title("Export this list").set_file_name("needle.csv");
            dialog.add_filter("Spreadsheet (CSV)", &["csv"]).add_filter("JSON lines", &["json", "jsonl"]).save_file().map_or(Choice::Nothing, Choice::Export)
        });
    }

    fn export(&mut self, path: PathBuf) {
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

    pub fn rearrange(&mut self) {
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
        self.singles = self.lib.entries.iter().filter(|e| e.single).map(|e| e.root).collect();
        self.counts = [0; Kind::ALL.len()];
        self.form_counts = [0; 3];
        for a in self.lib.entries.iter().filter(|e| self.filter.root.is_none_or(|r| r == e.root) && (!self.filter.single || e.single)).filter_map(|e| e.status.ready()) {
            self.form_counts[a.form() as usize] += 1;
            if self.filter.form.is_none_or(|f| f == a.form()) {
                self.counts[a.kind(self.settings.trust_labels).0 as usize] += 1;
            }
        }
        self.dirty = false;
        self.results_changed = false;
        self.arranged = Instant::now();
    }

    fn keys(&mut self, ctx: &egui::Context) {
        // Like the red button, so it goes to the menu bar if that is where closing leads.
        if cfg!(target_os = "macos") && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.leaving.is_some() {
            return self.answer_keys(ctx);
        }
        if self.renaming.is_some() {
            return self.rename_keys(ctx);
        }
        if !egui::Popup::is_any_open(ctx) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2)) {
            self.ask_to_rename(None);
        }
        let typing = ctx.egui_wants_keyboard_input();
        let search = egui::Id::unique("search");
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.focus_search(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            if self.settings.checking { self.choose_files(ctx) } else { self.choose_folder(ctx) }
        }
        for (key, checking) in [(Key::Num1, false), (Key::Num2, true)] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                self.next = Some(Change::Turn(checking));
            }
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
                self.picked.clear();
                self.auditioning = in_search;
            }
        }
        if in_search && self.auditioning && self.selected.is_some() {
            // Shift first, as the plain key also matches with Shift held.
            let (restart, toggle) = ctx.input_mut(|i| {
                let hit = (i.consume_key(Modifiers::SHIFT, Key::Space), i.consume_key(Modifiers::NONE, Key::Space));
                if hit.0 || hit.1 {
                    i.events.retain(|e| !matches!(e, Event::Text(t) if t == " "));
                }
                hit
            });
            if restart {
                self.restart();
            } else if toggle {
                self.toggle_play();
            }
            let empty = self.filter.text.is_empty();
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete) || (empty && i.consume_key(Modifiers::NONE, Key::Backspace))) {
                self.ask_to_remove(None);
            }
        }
        // Files copied in a file manager, or a path from anywhere.
        let pasted: Vec<PathBuf> = ctx.input(|i| i.events.iter().filter_map(|e| if let Event::Paste(t) = e { Some(desktop::paths_in(t)) } else { None }).flatten().filter(|p| p.exists()).collect());
        if !pasted.is_empty() {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Paste(_))));
            self.add_paths(pasted);
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ctx) {
            if self.filter.narrows() || self.like.is_some() {
                self.clear_filters();
            } else if !self.picked.is_empty() {
                self.picked.clear();
            } else if std::mem::take(&mut self.called) {
                self.put_away(ctx);
            }
            ctx.memory_mut(|m| m.surrender_focus(search));
        }
        if !typing {
            // Consumed so a focused button is not pressed as well.
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Space)) {
                self.restart();
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
                self.toggle_play();
            }
            if !egui::Popup::is_any_open(ctx) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace)) {
                self.ask_to_remove(None);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                self.undo_rename();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
                self.picked = self.rows.iter().copied().collect();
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
        self.matched = None;
        if self.like.take().is_some() || self.sort.0 == Column::Likeness {
            self.sort = (Column::Name, false);
        }
        self.refilter();
    }

    fn top_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 8.0;

        let small = rect.width() < NARROW;
        let width = if small { rect.width() - 96.0 } else { (rect.width() * 0.36).clamp(240.0, 460.0) };
        let (field, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        self.surface.well(ui.painter(), field, 5);
        icons::search(ui.painter(), pos2(field.left() + 18.0, field.center().y), QUIET);
        let inner = Rect::from_min_max(field.min + vec2(34.0, 0.0), field.max - vec2(30.0, 0.0));
        let edit = egui::TextEdit::singleline(&mut self.filter.text)
            .id(egui::Id::unique("search"))
            .frame(egui::Frame::NONE)
            .font(body(14.0))
            .align(Align2::LEFT_CENTER)
            .hint_text(RichText::new(if width < 300.0 { "Name, “Am”, “128”" } else { "Search names, or try “Am”, “128”, “kick”" }).color(FAINT));
        let typed = ui.new_child(UiBuilder::new().max_rect(inner)).put(inner, edit);
        if typed.has_focus() {
            ui.painter().rect_stroke(field, 5, Stroke::new(1.5, LAMP.gamma_multiply(0.8)), StrokeKind::Inside);
        }
        if typed.changed() {
            self.auditioning = false;
            self.refilter();
        }
        if !self.filter.text.is_empty() {
            let x = Rect::from_center_size(pos2(field.right() - 16.0, field.center().y), vec2(24.0, 24.0));
            let r = ui.interact(x, egui::Id::unique("clear search"), Sense::click()).tip("Clear search");
            icons::cross(ui.painter(), x.center(), if r.hovered() { LEGEND } else { QUIET });
            if r.clicked() {
                self.filter.text.clear();
                self.refilter();
            }
        }

        if !small {
            ui.add_space(4.0);
            self.filter_buttons(ui, 32.0);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let r = widgets::icon_button(ui, &mut self.motion, vec2(36.0, 32.0), "Settings", false, LAMP, icons::sliders);
            if update::newer(&self.settings.latest, update::HERE) {
                ui.painter().circle_filled(r.rect.right_top() + vec2(-5.0, 5.0), 3.0, LAMP);
            }
            let compact = ui.ctx().content_rect().width() < settings::WIDE;
            let popup = crate::correct::popup(&r, 292.0);
            // The small window can be shorter than the settings, which then scroll.
            let room = (ui.ctx().content_rect().bottom() - r.rect.bottom() - 24.0).max(120.0);
            let shown = if compact { popup } else { popup.align(egui::RectAlign::BOTTOM_END) }.show(|ui| {
                egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| self.settings_menu(ui));
            });
            self.genie.pop(&mut self.motion, &r, shown);
            let name = if compact { "Full window" } else { "Small window" };
            if widgets::icon_button(ui, &mut self.motion, vec2(36.0, 32.0), name, false, LAMP, if compact { icons::grow } else { icons::shrink }).clicked() {
                self.settings.compact = !compact;
                let size = if compact { self.settings.window } else { self.settings.small };
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(size.into()));
            }
            if !small && widgets::lamp_button(ui, &mut self.motion, vec2(66.0, 32.0), "Export", false, LAMP).tip("Save the listed sounds as CSV or JSON").clicked() {
                self.choose_export(ui.ctx());
            }
        });
    }

    /// Lower ones, for the small window, also say less.
    fn filter_buttons(&mut self, ui: &mut Ui, height: f32) {
        let small = height < 32.0;
        let notation = self.settings.notation;
        let label = match self.filter.key {
            Some(k) if small => k.show(notation),
            Some(k) if self.filter.neighbours => format!("Mixes with {}", k.show(notation)),
            Some(k) => format!("Key {}", k.show(notation)),
            None => "Key".into(),
        };
        let wide = |s: &str| 28.0 + s.chars().count() as f32 * 6.7;
        let r = widgets::lamp_button(ui, &mut self.motion, vec2(wide(&label).max(if small { 54.0 } else { 64.0 }), height), &label, self.filter.key.is_some(), LAMP);
        let wheel = (crate::correct::room(&r) - 82.0).clamp(180.0, 268.0);
        let shown = crate::correct::popup(&r, wheel.max(236.0)).show(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let across = wheel.max(236.0);
            ui.set_width(across);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (aiming, name, tip) in [(false, "List a key", "Narrows the list to one key"), (true, "Pitch to a key", "Shows how many semitones each sound is from one key")] {
                    if widgets::lamp_button(ui, &mut self.motion, vec2((across - 6.0) / 2.0, 28.0), name, self.aiming == aiming, LAMP).tip(tip).clicked() {
                        self.aiming = aiming;
                    }
                }
            });
            if self.aiming {
                let target = self.settings.target;
                if let Some(k) = ui.vertical_centered(|ui| widgets::key_wheel(ui, &mut self.motion, wheel, target, false, false, notation)).inner {
                    self.aim((target != Some(k)).then_some(k));
                }
                ui.add_enabled_ui(target.is_some(), |ui| {
                    if widgets::lamp_button(ui, &mut self.motion, vec2(across, 27.0), "Hide the steps", false, LAMP).clicked() {
                        self.aim(None);
                    }
                });
                return;
            }
            if let Some(k) = widgets::key_wheel(ui, &mut self.motion, wheel, self.filter.key, self.filter.neighbours, true, notation) {
                self.filter.key = (self.filter.key != Some(k)).then_some(k);
                self.dirty = true;
            }
            if deck::switch(ui, &mut self.motion, wheel.max(236.0), &mut self.filter.neighbours, "Include keys that mix well").changed() {
                self.dirty = true;
            }
        });
        self.genie.pop(&mut self.motion, &r, shown);

        let label = match self.filter.tempo {
            Some((a, b)) if small && a.round() == b.round() => format!("{a:.0}"),
            Some((a, b)) if small => format!("{a:.0}–{b:.0}"),
            Some((a, b)) if a == b => format!("{a} BPM"),
            Some((a, b)) => format!("{a} to {b} BPM"),
            None => "Tempo".into(),
        };
        let r = widgets::lamp_button(ui, &mut self.motion, vec2(wide(&label).max(if small { 64.0 } else { 72.0 }), height), &label, self.filter.tempo.is_some(), LAMP);
        let shown = crate::correct::popup(&r, 236.0).show(|ui| self.tempo_menu(ui));
        self.genie.pop(&mut self.motion, &r, shown);

        if self.filter.narrows() || self.like.is_some() {
            let r = if small {
                widgets::icon_button(ui, &mut self.motion, vec2(30.0, height), "Clear every filter (Esc)", false, LAMP, icons::cross)
            } else {
                widgets::lamp_button(ui, &mut self.motion, vec2(74.0, height), "Show all", false, LAMP).tip("Clear every filter (Esc)")
            };
            if r.clicked() {
                self.clear_filters();
            }
        }
    }

    fn tempo_menu(&mut self, ui: &mut Ui) {
        ui.set_width(236.0);
        let heard = self.current().and_then(|(_, a)| self.reading().tempo(a?)).map(|t| t.0);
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
        if deck::switch(ui, &mut self.motion, 236.0, &mut self.filter.octaves, "Include half and double time").changed() {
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
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for n in Naming::ALL {
                let tip = match n {
                    Naming::AsFound => "Major and minor, whichever was detected",
                    Naming::Minor => "Names every major key by its relative minor: D shows as Bm. The detected key stays beside it.",
                    Naming::Major => "Names every minor key by its relative major: Bm shows as D. The detected key stays beside it.",
                };
                if widgets::lamp_button(ui, &mut self.motion, vec2(92.0, 28.0), n.label(), self.settings.naming == n, LAMP).tip(tip).clicked() {
                    self.settings.naming = n;
                    self.dirty = true;
                }
            }
        });
        ui.label(RichText::new("Analysis speed").color(QUIET));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for e in Effort::ALL {
                if widgets::lamp_button(ui, &mut self.motion, vec2(92.0, 28.0), e.label(), self.settings.effort == e, LAMP).clicked() {
                    self.settings.effort = e;
                    let library = if self.settings.checking { &mut self.aside.lib } else { &mut self.lib };
                    library.set_threads(e.threads());
                }
            }
        });
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| ui.label(RichText::new(self.settings.effort.meaning()).color(QUIET).size(12.5)));
        ui.separator();
        if deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.trust_labels, "Trust names and tags").tip("Takes “Lead 04 128 BPM F#m”, or a key and tempo written in the file, at its word. Needle still listens, and marks sounds that disagree.").changed() {
            self.dirty = true;
        }
        deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.guess, "Guess unclear keys").tip("Shows the nearest key with a question mark where none is clear. Filters keep to clear keys.");
        deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.autoplay, "Play sounds when selected");
        if deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.level_previews, "Turn loud previews down").tip("Plays everything at no more than −16 LUFS. Files are not changed.").changed() {
            self.apply_volume();
        }
        deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.warn_renaming, "Warn before renaming files");
        if deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.reduce_motion, "Reduce motion").changed() {
            self.motion.reduced = self.settings.reduce_motion;
        }
        let boring = deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.boring, "I am boring (OLED black)").tip("Flat and black, without the metal, paper and lamps.");
        self.burn.warm(ui.ctx());
        if boring.changed() && !self.motion.reduced {
            self.burn.light(!self.settings.boring, boring.rect.right_center() - vec2(27.0, 0.0));
        }
        if !self.desktop.is_wayland() && deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.on_top, "Keep above other windows").changed() {
            self.keep_on_top(ui.ctx());
        }
        self.quick_key_setting(ui);
        if deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.tray, format!("Show in the {}", tray::PLACE)).tip("Click the icon to call up Needle, and again to put it away.").changed() {
            self.tray = None;
            if self.settings.tray {
                self.show_tray();
            }
            self.tuck_minimized();
        }
        if self.tray.is_some() && self.desktop.can_stay() {
            deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.close_to_tray, format!("Close to the {}", tray::PLACE)).tip(format!("Closing the window keeps Needle running. To quit, use the menu of the {} icon.", tray::PLACE));
        }
        if self.tray.is_some() && self.desktop.can_tuck() && deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.minimize_to_tray, format!("Minimize to the {}", tray::PLACE)).changed() {
            self.tuck_minimized();
        }
        ui.separator();
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            let n = self.library().fix_count();
            let fixes = match n {
                0 => String::new(),
                1 => " and 1 correction".into(),
                n => format!(" and {} corrections", grouped(n)),
            };
            ui.label(RichText::new(format!("Results{fixes} are kept on this computer. The sound in your files is never changed.")).color(QUIET).size(12.0));
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::lamp_button(ui, &mut self.motion, vec2(143.0, 28.0), "Show corrections", false, LAMP).tip("Open the folder holding corrections.json, to back it up or share it").clicked() {
                let file = settings::fixes_file();
                let dir = file.parent().unwrap_or(&file).to_path_buf();
                if std::fs::create_dir_all(&dir).is_err() || opener::open(&dir).is_err() {
                    self.say(format!("Could not open {}", dir.display()));
                }
            }
            if widgets::lamp_button(ui, &mut self.motion, vec2(143.0, 28.0), "Listen again", false, LAMP).tip("Analyse every listed sound from scratch. Corrections stay.").clicked() {
                let ids: Vec<usize> = self.rows.iter().map(|i| *i as usize).collect();
                self.lib.redo(&ids);
                self.asked.clear();
                self.dirty = true;
            }
        });
        ui.separator();
        deck::switch(ui, &mut self.motion, 292.0, &mut self.settings.updates, "Look for updates").tip("Asks GitHub once a day whether there is a newer Needle. Nothing about you or your sounds is sent, and nothing is installed.");
        ui.horizontal(|ui| {
            let newer = update::newer(&self.settings.latest, update::HERE);
            let state = match self.updates.last {
                _ if self.updates.asking() => ", asking GitHub…",
                _ if newer => "",
                Some(update::Outcome::Current) => ", up to date",
                Some(update::Outcome::Unreachable) => ", GitHub did not answer",
                _ => "",
            };
            ui.label(RichText::new(format!("Needle {}{state}", update::HERE)).color(QUIET).size(12.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if newer {
                    let text = format!("Get {}", self.settings.latest);
                    if widgets::lamp_button(ui, &mut self.motion, vec2(92.0, 26.0), &text, true, LAMP).tip("Opens the download page").clicked() && opener::open_browser(update::PAGE).is_err() {
                        self.say(format!("Could not open {}", update::PAGE));
                    }
                } else if widgets::lamp_button(ui, &mut self.motion, vec2(92.0, 26.0), "Check now", false, LAMP).clicked() {
                    self.ask_for_updates(ui.ctx());
                }
            });
        });
    }

    fn ask_for_updates(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.updates.ask(move || ctx.request_repaint());
    }

    fn look_for_updates(&mut self, ctx: &egui::Context) {
        if let Some(version) = self.updates.heard() {
            if update::newer(&version, update::HERE) && version != self.settings.latest {
                self.say(format!("Needle {version} is out. Get it from the settings."));
            }
            self.settings.latest = version;
        }
        let now = update::now();
        if self.settings.updates && update::due(self.settings.asked, now) {
            // Counts even without an answer, so that being offline does not mean asking all day.
            self.settings.asked = now;
            self.ask_for_updates(ctx);
        }
    }

    fn quick_key_setting(&mut self, ui: &mut Ui) {
        let text = format!("Call up with {}", quick::KEYS);
        match self.way {
            quick::Way::Ourselves => {
                let mut on = self.watch.is_some();
                if deck::switch(ui, &mut self.motion, 292.0, &mut on, text).tip("From any program, while Needle is running. Press it again to put Needle away.").changed() {
                    self.settings.quick_key = on;
                    self.watch = None;
                    if on {
                        self.watch_keys();
                    }
                }
            }
            quick::Way::Kde => {
                let mut on = self.menu_key;
                if deck::switch(ui, &mut self.motion, 292.0, &mut on, text).tip("From any program, even when Needle is closed. Adds Needle to your app menu. Change the key in System Settings, under Shortcuts.").changed() {
                    match write_menu(on) {
                        Ok(()) => {
                            self.menu_key = on;
                            self.say(if on { format!("{} now calls up Needle", quick::KEYS) } else { "Quick key removed".into() });
                        }
                        Err(e) => self.say(format!("Could not set the quick key: {e}")),
                    }
                }
            }
            quick::Way::ByHand => {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.label(RichText::new("For a quick key, bind the command “needle” in your desktop’s keyboard settings. Running it again calls up this window.").color(QUIET).size(12.0));
                });
            }
        }
    }

    fn side(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        let ui = &mut ui;
        egui::ScrollArea::vertical().id_salt("side").auto_shrink(false).show(ui, |ui| {
            self.tabs(ui, SIDE - 12.0);
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut remove = None;
            let singles = self.singles.clone();
            for (id, root) in self.lib.roots.clone().into_iter().enumerate() {
                let Some(root) = root else { continue };
                if singles.contains(&id) {
                    continue;
                }
                let name = root.path.file_name().map_or_else(|| root.path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
                self.glyphs.look(&name);
                let on = self.filter.root == Some(id);
                let count = if root.missing { "offline".into() } else { grouped(root.files) };
                let (r, x) = self.side_row(ui, ("root", id), &name, &count, on, true, !root.missing);
                let r = r.tip(if root.missing { format!("{} is not connected", root.path.display()) } else { root.path.display().to_string() });
                r.context_menu(|ui| {
                    if ui.button("Scan again").clicked() {
                        self.lib.rescan(id);
                        ui.close();
                    }
                    let gone = self.lib.removed_from(&root.path);
                    if gone > 0 && ui.button(if gone == 1 { "Bring back 1 removed sound".into() } else { format!("Bring back {} removed sounds", grouped(gone)) }).clicked() {
                        self.add_paths([root.path.clone()]);
                        ui.close();
                    }
                    if ui.button("Remove from Needle").tip("The files stay where they are").clicked() {
                        remove = Some(id);
                        ui.close();
                    }
                });
                if x {
                    remove = Some(id);
                } else if r.clicked() {
                    self.filter.root = (!on).then_some(id);
                    self.filter.single = false;
                    self.refilter();
                }
            }
            if let Some(id) = remove {
                self.remove_folder(id);
            }
            if !singles.is_empty() && !self.settings.checking {
                let on = self.filter.single;
                let (r, x) = self.side_row(ui, ("singles", 0), "Single files", &grouped(singles.len()), on, true, true);
                if x {
                    for id in singles {
                        self.remove_folder(id);
                    }
                } else if r.tip("Files added on their own").clicked() {
                    self.filter.single = !on;
                    self.filter.root = None;
                    self.refilter();
                }
            }
            ui.add_space(4.0);
            if self.settings.checking {
                self.check_actions(ui, SIDE - 12.0);
                ui.spacing_mut().item_spacing.y = 2.0;
            } else if widgets::lamp_button(ui, &mut self.motion, vec2(SIDE - 12.0, 28.0), "Add folder", false, LAMP).clicked() {
                self.choose_folder(ui.ctx());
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
        if lit > 0.01 && !flat() {
            p.add(egui::Shadow { offset: [0, 0], blur: 9, spread: 1, color: LAMP.gamma_multiply(0.55 * lit) }.as_shape(Rect::from_center_size(lamp, vec2(6.0, 6.0)), CornerRadius::same(3)));
        }
        if flat() {
            p.circle_filled(lamp, 2.7, mix(cap_face(), LAMP, lit));
        } else {
            p.circle_filled(lamp + vec2(0.0, 0.8), 3.8, light(28));
            p.circle_filled(lamp, 3.6, dark(150));
            p.circle_filled(lamp, 2.7, mix(theme::shade(LAMP, -0.68), LAMP, lit));
        }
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
        let undo = self.undo_note.is_some() && self.undo_note == self.last_said() && !self.renamed.is_empty();
        if self.message.as_ref().is_some_and(|m| m.1.elapsed() > Duration::from_secs(if undo { 15 } else { 6 })) {
            self.message = None;
        }
        let text = if let Some((m, _)) = &self.message {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
            m.clone()
        } else if total == 0 {
            String::new()
        } else if self.picked.len() > 1 {
            format!("{} sounds picked", grouped(self.picked.len()))
        } else if self.rows.len() == total {
            if total == 1 { "1 sound".into() } else { format!("{} sounds", grouped(total)) }
        } else {
            format!("{} of {} sounds", grouped(self.rows.len()), grouped(total))
        };
        let small = ui.ctx().content_rect().width() < settings::WIDE;
        let text = if self.settings.checking && self.message.is_none() && total > 0 && !small { format!("{text}, not saved") } else { text };
        let ink = if self.message.is_some() { LAMP } else { QUIET };
        if small {
            let actions = |ui: &mut Ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if undo { self.undo_button(ui) } else { self.foot_actions(ui, done < total) }
                self.progress(ui, done, total, true);
                // What is left of the row is for words.
                let rest = ui.available_rect_before_wrap();
                let mut job = egui::text::LayoutJob::simple_singleline(text.clone(), body(12.5), ink);
                job.wrap = egui::text::TextWrapping::truncate_at_width(rest.width() - 4.0);
                let g = ui.painter().layout_job(job);
                let cut = g.elided;
                ui.painter().galley(pos2(rect.left(), rest.center().y - g.size().y / 2.0), g, ink);
                if cut {
                    ui.interact(rest, egui::Id::unique("foot words"), Sense::hover()).tip(text);
                }
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
            return;
        }
        ui.label(RichText::new(text).color(ink).size(12.5));
        if undo {
            self.undo_button(ui);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.progress(ui, done, total, false));
    }

    fn undo_button(&mut self, ui: &mut Ui) {
        let keys = if cfg!(target_os = "macos") { "Cmd Z" } else { "Ctrl Z" };
        if widgets::lamp_button(ui, &mut self.motion, vec2(56.0, 23.0), "Undo", false, LAMP).tip(format!("Give the files their old names ({keys})")).clicked() {
            self.undo_rename();
        }
    }

    fn progress(&mut self, ui: &mut Ui, done: usize, total: usize, small: bool) {
        let show = self.motion.to("progress", (done < total) as u8 as f32, SMOOTH).clamp(0.0, 1.0);
        if show > 0.02 {
            ui.scope(|ui| {
                ui.set_opacity(show);
                let draw = if self.paused { icons::play } else { icons::pause };
                let name = if self.paused { "Resume listening" } else { "Pause listening" };
                let (hit, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                let c = if r.hovered() { LEGEND } else { QUIET };
                draw(&ui.painter().with_clip_rect(hit), hit.center(), c);
                if r.tip(name).clicked() {
                    self.paused = !self.paused;
                    self.lib.set_paused(self.paused);
                }
                let (bar, _) = ui.allocate_exact_size(vec2(if small { 56.0 } else { 180.0 }, 7.0), Sense::hover());
                self.surface.well(ui.painter(), bar, 3);
                let part = self.motion.to("progress bar", done as f32 / total.max(1) as f32, SMOOTH).clamp(0.0, 1.0);
                let fill = Rect::from_min_size(bar.min + vec2(1.5, 1.5), vec2((bar.width() - 3.0) * part, 4.0));
                ui.painter().rect_filled(fill, 2, if self.paused { FAINT } else { LAMP });
                let left = total - done;
                ui.label(RichText::new(if small { format!("{} to go", grouped(left)) } else if self.paused { format!("Paused, {} to go", grouped(left)) } else { format!("Listening, {} to go", grouped(left)) }).color(QUIET).size(12.5));
            });
        }
    }

    /// Changes of page, once the page being left has been drawn.
    fn scenes(&mut self, ui: &Ui, painted: egui::layers::ShapeIdx, rect: Rect) {
        let p = ui.painter();
        if let Some(change) = self.next.take() {
            let nothing = match change {
                Change::Turn(checking) => checking == self.settings.checking,
                Change::Clear => !self.settings.checking,
            };
            if nothing {
                return;
            }
            self.ghost = (!self.motion.reduced).then(|| Ghost::catch(p, painted, change));
            self.motion.forget("page");
            match change {
                Change::Turn(checking) => self.turn_to(checking),
                Change::Clear => self.clear_check(),
            }
            ui.ctx().request_repaint();
        } else if let Some(ghost) = &self.ghost {
            let offset = ghost.offset(&mut self.motion, rect);
            if offset != 0.0 {
                stage::shift(p, painted, vec2(offset, 0.0), rect);
            }
            if ghost.draw(p, rect, offset) {
                ui.ctx().request_repaint();
            } else {
                self.ghost = None;
            }
        }
    }

    fn empty(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter();
        let mut c = rect.center();
        let scanning = self.lib.roots.iter().flatten().any(|r| r.scanning);
        let (title, hint) = if self.settings.checking && self.lib.entries.is_empty() && !scanning {
            ("Drop sounds here to check them", "Key, tempo and character, right away. Nothing is added to your library or saved.")
        } else if self.lib.roots.iter().flatten().next().is_none() {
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
        if rect.height() > 400.0 {
            c.y += 62.0;
            // Set turning by sounds held over the window, or while looking for some.
            let hovering = self.hovering || ui.input(|i| !i.raw.hovered_files.is_empty());
            let record = Record { part: hovering.then_some(0.0), spinning: hovering || scanning, label: LAMP, picture: None };
            self.idle_table.draw(p, &mut self.motion, "idle", c - vec2(0.0, 134.0), 62.0, &record);
        }
        p.text(c - vec2(0.0, 38.0), Align2::CENTER_CENTER, title, body(22.0), LEGEND);
        let mut job = egui::text::LayoutJob::simple(hint.into(), body(13.5), QUIET, (rect.width() - 48.0).min(400.0));
        job.halign = egui::Align::Center;
        let hint = p.layout_job(job);
        let drop = hint.size().y;
        p.galley(c - vec2(0.0, 12.0), hint, QUIET);
        let size = vec2(132.0, 34.0);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(c + vec2(0.0, 24.0 + drop), size)));
        if self.lib.entries.is_empty() && !scanning {
            let checking = self.settings.checking;
            if widgets::lamp_button(&mut ui, &mut self.motion, size, if checking { "Choose files" } else { "Choose folder" }, true, LAMP).clicked() {
                if checking { self.choose_files(ui.ctx()) } else { self.choose_folder(ui.ctx()) }
            }
        } else if self.filter.narrows() && widgets::lamp_button(&mut ui, &mut self.motion, size, "Show all", false, LAMP).clicked() {
            self.clear_filters();
        }
    }
}

impl eframe::App for App {
    /// Also runs while the window is hidden, when nothing is drawn.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let (focused, minimized, closing) = ctx.input(|i| {
            let v = i.viewport();
            (v.focused == Some(true), v.minimized == Some(true), v.close_requested())
        });
        let minimized = self.desktop.minimized().unwrap_or(minimized);
        let in_front = focused && !minimized;
        self.bell.in_front(in_front);
        self.watch_minimizing(ctx, in_front, minimized);
        if closing && !self.quitting && self.settings.close_to_tray && self.tray.is_some() && self.desktop.can_stay() && !self.desktop.leaving() && tray::in_place() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quiet();
            self.hide(ctx, true);
        }
        while let Ok(order) = self.orders.try_recv() {
            self.follow(order, ctx);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        // egui may lay a frame out twice; time passes only once.
        let second = ctx.current_pass_index() > 0;
        self.motion.begin(if second { 0.0 } else { ctx.input(|i| i.stable_dt) });
        let look = self.burn.look(self.settings.boring, second, self.motion.dt());
        self.genie.changing = self.burn.burning();
        if look != flat() {
            Surface::dress(ctx, look);
            ui.set_style(ctx.global_style());
        }
        self.look_for_updates(ctx);
        if self.lib.poll() {
            self.results_changed = true;
        }
        self.aside.lib.poll();
        if self.results_changed {
            ctx.request_repaint_after(Duration::from_millis(260));
        }
        self.glyphs.look(&self.filter.text);
        self.glyphs.tend(ctx);
        if self.loop_open
            && let Some((e, Some(a))) = self.current()
        {
            let looped = a.form() == Form::Loop && self.player.path.as_ref() == Some(&e.path);
            self.loop_open = false;
            if looped {
                self.loop_on = true;
                self.player.set_looped(true);
            }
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
        while let Some(news) = self.desktop.news() {
            match news {
                News::Hover(on) => self.hovering = on,
                News::Dropped(paths) => self.add_paths(paths),
                News::DragEnded => self.dragging = false,
            }
        }
        if let Some(choice) = self.choice.as_ref().and_then(|c| c.try_recv().ok()) {
            self.choice = None;
            match choice {
                Choice::Folder(p) => {
                    self.turn_to(false);
                    self.add_paths([p]);
                }
                Choice::Files(p) => {
                    self.turn_to(true);
                    self.add_paths(p);
                }
                Choice::Export(p) => self.export(p),
                Choice::Nothing => {}
            }
        }
        // A preview that is still loading has the disk to itself.
        // So do files being checked, as someone is waiting for them.
        let hold = self.player.loading() || (self.settings.checking && self.lib.busy());
        if hold != self.held {
            self.held = hold;
            let library = if self.settings.checking { &self.aside.lib } else { &self.lib };
            library.hold(hold);
        }
        self.keys(ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.add_paths(dropped);
        }
        self.show_sought();
        self.rearrange();

        let full = ui.max_rect();
        self.surface.plate(ui.painter(), full);
        let area = full.shrink2(vec2(GAP, 0.0));
        let top = Rect::from_min_size(area.min, vec2(area.width(), TOP));
        let wide = full.width() >= settings::WIDE;
        // Buttons in the foot of the small window stay off its edge.
        let foot = Rect::from_min_size(pos2(area.left(), area.bottom() - if wide { FOOT } else { FOOT + 6.0 }), vec2(area.width(), FOOT));
        let mid = Rect::from_min_max(pos2(area.left(), top.bottom()), pos2(area.right(), foot.top()));
        let list = if wide {
            let side = Rect::from_min_size(mid.min, vec2(SIDE, mid.height()));
            let strip = Rect::from_min_max(pos2(mid.right() - STRIP, full.top() + GAP), mid.max);
            let list = Rect::from_min_max(pos2(side.right() + 4.0, mid.top()), pos2(strip.left() - GAP, mid.bottom()));
            self.top_bar(ui, Rect::from_min_max(top.min, pos2(list.right(), top.bottom())));
            self.side(ui, side);
            self.strip(ui, strip, frame);
            list
        } else {
            let bar = Rect::from_min_max(pos2(mid.left(), mid.bottom() - if full.height() >= TALL { TALL_BAR } else { BAR }), mid.max);
            self.top_bar(ui, top);
            self.small_strip(ui, bar, frame);
            let row = Rect::from_min_size(mid.min, vec2(mid.width(), 30.0));
            let narrow = top.width() < NARROW;
            // The filters keep the same place whether or not one is set.
            let width = if narrow { (mid.width() - 212.0).max(164.0) } else { mid.width() };
            self.tabs(&mut ui.new_child(UiBuilder::new().max_rect(row)), width);
            if narrow {
                let rest = Rect::from_min_max(pos2(row.left() + width + 10.0, row.top()), row.max);
                let mut filters = ui.new_child(UiBuilder::new().max_rect(rest).layout(egui::Layout::left_to_right(egui::Align::Min)));
                filters.spacing_mut().item_spacing.x = 6.0;
                self.filter_buttons(&mut filters, 30.0);
            }
            Rect::from_min_max(mid.min + vec2(0.0, 38.0), pos2(mid.right(), bar.top() - 8.0))
        };
        self.surface.well(ui.painter(), list, 6);
        let painted = ui.painter().add(egui::Shape::Noop);
        if self.rows.is_empty() {
            self.empty(ui, list);
        } else {
            self.list(ui, list.shrink(1.0), frame);
        }
        self.scenes(ui, painted, list.shrink(1.0));
        self.foot(ui, foot);
        self.confirm_removal(ui, list);
        self.rename_sheet(ui, list);

        if self.dragging {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        let hovering = self.hovering || ctx.input(|i| !i.raw.hovered_files.is_empty());
        let t = self.motion.to("drop", hovering as u8 as f32, QUICK).clamp(0.0, 1.0);
        if t > 0.01 {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            p.rect_filled(list, 6, well().gamma_multiply(0.88 * t));
            p.rect_stroke(list, 6, Stroke::new(2.5, LAMP.gamma_multiply(t)), StrokeKind::Inside);
            p.text(list.center(), Align2::CENTER_CENTER, if self.settings.checking { "Drop to check" } else { "Drop to add" }, body(22.0), LEGEND.gamma_multiply(t));
        }

        let changing = self.burn.burning();
        self.litter.tend(ctx, &self.motion, second || !changing, changing || !flat());
        self.burn.draw(ctx, second);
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
            let size = [r.width().round(), r.height().round()];
            self.settings.compact = r.width() < settings::WIDE;
            *(if self.settings.compact { &mut self.settings.small } else { &mut self.settings.window }) = size;
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        plate().to_normalized_gamma_f32()
    }

    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if std::mem::take(&mut self.let_go) {
            let pos = pos2(-1.0, -1.0);
            input.events.push(Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            input.events.push(Event::PointerGone);
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.desktop.close();
        let _ = self.settings.save(&settings::config_file());
    }
}

#[cfg(target_os = "linux")]
use desktop::quick::menu::{has_shortcut as menu_key, write as write_menu};

#[cfg(not(target_os = "linux"))]
fn menu_key() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
fn write_menu(_: bool) -> std::io::Result<()> {
    Ok(())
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
