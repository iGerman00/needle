//! The two pages behind the list. Library is kept; Check is for a quick look at
//! files, and forgets everything when it is cleared or Needle closes.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

use eframe::egui::{Ui, vec2};
use needle_core::Kind;
use needle_library::Library;

use crate::app::{App, Match, grouped};
use crate::stage::Change;
use crate::theme::LAMP;
use crate::view::{Column, Filter};
use crate::widgets;
use crate::widgets::Tip as _;

/// Workers for Check. Few, since it only ever holds a handful of files.
const HANDS: usize = 4;

/// Everything that belongs to one page. The page on show lives in [`App`] itself.
pub struct Page {
    pub lib: Library,
    pub filter: Filter,
    pub sort: (Column, bool),
    pub like: Option<u32>,
    pub matched: Option<Match>,
    pub rows: Vec<u32>,
    pub names: Vec<u32>,
    pub selected: Option<u32>,
    pub picked: BTreeSet<u32>,
    pub asked: HashSet<u32>,
    pub counts: [usize; Kind::ALL.len()],
    pub form_counts: [usize; 3],
    pub paused: bool,
    pub singles: BTreeSet<usize>,
}

impl Page {
    pub fn new(lib: Library) -> Self {
        Self {
            lib,
            filter: Filter::default(),
            sort: (Column::Name, false),
            like: None,
            matched: None,
            rows: Vec::new(),
            names: Vec::new(),
            selected: None,
            picked: BTreeSet::new(),
            asked: HashSet::new(),
            counts: [0; Kind::ALL.len()],
            form_counts: [0; 3],
            paused: false,
            singles: BTreeSet::new(),
        }
    }
}

impl App {
    fn swap(&mut self) {
        use std::mem::swap;
        let a = &mut self.aside;
        swap(&mut self.lib, &mut a.lib);
        swap(&mut self.filter, &mut a.filter);
        swap(&mut self.sort, &mut a.sort);
        swap(&mut self.like, &mut a.like);
        swap(&mut self.matched, &mut a.matched);
        swap(&mut self.rows, &mut a.rows);
        swap(&mut self.names, &mut a.names);
        swap(&mut self.selected, &mut a.selected);
        swap(&mut self.picked, &mut a.picked);
        swap(&mut self.asked, &mut a.asked);
        swap(&mut self.counts, &mut a.counts);
        swap(&mut self.form_counts, &mut a.form_counts);
        swap(&mut self.paused, &mut a.paused);
        swap(&mut self.singles, &mut a.singles);
        self.settings.checking = !self.settings.checking;
        self.redraw_list();
    }

    /// Show Check, or the library.
    pub fn turn_to(&mut self, checking: bool) {
        if self.settings.checking == checking {
            return;
        }
        self.player.stop();
        self.leaving = None;
        self.renaming = None;
        self.swap();
        self.sought = None;
        self.scroll_to_selected = true;
    }

    /// The library, whichever page is on show.
    pub fn library(&self) -> &Library {
        if self.settings.checking { &self.aside.lib } else { &self.lib }
    }

    /// Before files go into Check: go by corrections made in the library since.
    pub fn ready_check(&mut self) {
        if self.settings.checking {
            self.lib.borrow_fixes(&self.aside.lib);
            self.lib.set_threads(HANDS.min(self.settings.effort.threads().max(2)));
        }
    }

    pub fn tabs(&mut self, ui: &mut Ui, width: f32) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let size = vec2((width - 4.0) / 2.0, 30.0);
            let on = self.settings.checking;
            if widgets::lamp_button(ui, &mut self.motion, size, "Library", !on, LAMP).tip("Your folders and files, kept (Ctrl+1)").clicked() {
                self.next = Some(Change::Turn(false));
            }
            if widgets::lamp_button(ui, &mut self.motion, size, "Check", on, LAMP).tip("Look at files without adding them (Ctrl+2)").clicked() {
                self.next = Some(Change::Turn(true));
            }
        });
    }

    /// Buttons for Check, above its counts.
    pub fn check_actions(&mut self, ui: &mut Ui, width: f32) {
        ui.spacing_mut().item_spacing.y = 6.0;
        if widgets::lamp_button(ui, &mut self.motion, vec2(width, 28.0), "Choose files", false, LAMP).clicked() {
            self.choose_files(ui.ctx());
        }
        if self.lib.entries.is_empty() {
            return;
        }
        let some = self.picked.len() > 1;
        let label = if some { format!("Add {} to library", grouped(self.picked.len())) } else { "Add all to library".into() };
        if widgets::lamp_button(ui, &mut self.motion, vec2(width, 28.0), &label, false, LAMP).clicked() {
            let ids: Vec<u32> = if some { self.picked.iter().copied().collect() } else { (0..self.lib.entries.len() as u32).collect() };
            self.keep(&ids);
        }
        if widgets::lamp_button(ui, &mut self.motion, vec2(width, 28.0), "Clear", false, LAMP).tip("Forget these. The files stay where they are.").clicked() {
            self.next = Some(Change::Clear);
        }
    }

    /// The same buttons along the foot of the small window, last one first.
    pub fn foot_actions(&mut self, ui: &mut Ui, busy: bool) {
        let height = 23.0;
        if !self.settings.checking {
            if !busy && widgets::lamp_button(ui, &mut self.motion, vec2(80.0, height), "Add folder", false, LAMP).clicked() {
                self.choose_folder(ui.ctx());
            }
            return;
        }
        if self.lib.entries.is_empty() {
            return;
        }
        if widgets::lamp_button(ui, &mut self.motion, vec2(52.0, height), "Clear", false, LAMP).tip("Forget these. The files stay where they are.").clicked() {
            self.next = Some(Change::Clear);
        }
        if busy {
            return;
        }
        let some = self.picked.len() > 1;
        let label = if some { format!("Add {}", grouped(self.picked.len())) } else { "Add all".into() };
        if widgets::lamp_button(ui, &mut self.motion, vec2(66.0, height), &label, false, LAMP).tip("Add to your library").clicked() {
            let ids: Vec<u32> = if some { self.picked.iter().copied().collect() } else { (0..self.lib.entries.len() as u32).collect() };
            self.keep(&ids);
        }
        if ui.available_width() > 250.0 && widgets::lamp_button(ui, &mut self.motion, vec2(88.0, height), "Choose files", false, LAMP).clicked() {
            self.choose_files(ui.ctx());
        }
    }

    pub fn clear_check(&mut self) {
        let roots: Vec<usize> = (0..self.lib.roots.len()).filter(|&i| self.lib.roots[i].is_some()).collect();
        for id in roots {
            self.remove_folder(id);
        }
    }

    /// Move sounds from Check into the library, with their results and corrections.
    pub fn keep(&mut self, ids: &[u32]) {
        let ids: Vec<usize> = ids.iter().map(|i| *i as usize).collect();
        // A folder that was dropped whole is kept as a folder.
        let whole = ids.len() == self.lib.entries.len();
        let mut paths: Vec<PathBuf> = Vec::new();
        for e in ids.iter().filter_map(|&i| self.lib.entries.get(i)) {
            let root = self.lib.roots.get(e.root).and_then(|r| r.as_ref());
            let path = root.filter(|_| whole).map_or(&e.path, |r| &r.path);
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        let known: BTreeSet<PathBuf> = self.settings.folders.iter().cloned().collect();
        let learnt = self.aside.lib.learn(&self.lib, &ids);
        self.swap();
        self.add_paths(paths);
        self.swap();
        self.sought = None;
        let fresh = self.settings.folders.iter().any(|f| !known.contains(f));
        self.say(match (learnt, fresh, ids.len()) {
            (Err(e), ..) => format!("Could not save corrections: {e}"),
            (_, false, _) => "Already in your library".into(),
            (_, _, 1) => "Added to your library".into(),
            (_, _, n) => format!("Added {} sounds to your library", grouped(n)),
        });
    }
}
