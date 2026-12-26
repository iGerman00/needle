//! Which sounds are listed, and in what order. Pure logic, no drawing.

use needle_core::{Analysis, Guess, Form, Key, Kind, Notation, Source, key::{note_name, steps}};
use needle_library::Entry;

use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Kind,
    Key,
    Tempo,
    Length,
    Loudness,
    /// Semitones to the target key.
    Shift,
    Energy,
    Dance,
    Mood,
    /// Closest to a chosen sound first.
    Likeness,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub text: String,
    pub root: Option<usize>,
    /// Only sounds added one by one, outside any folder.
    pub single: bool,
    pub form: Option<Form>,
    pub kinds: Vec<Kind>,
    pub key: Option<Key>,
    /// Also list keys that mix with `key`.
    pub neighbours: bool,
    pub tempo: Option<(f32, f32)>,
    /// Also accept half and double time.
    pub octaves: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self { text: String::new(), root: None, single: false, form: None, kinds: Vec::new(), key: None, neighbours: true, tempo: None, octaves: true }
    }
}

impl Filter {
    pub fn narrows(&self) -> bool {
        !self.text.trim().is_empty() || self.root.is_some() || self.single || self.form.is_some() || !self.kinds.is_empty() || self.key.is_some() || self.tempo.is_some()
    }
}

/// How tempo and key are read under the current settings.
#[derive(Clone, Copy)]
pub struct Reading<'a> {
    pub settings: &'a Settings,
}

impl Reading<'_> {
    pub fn tempo(&self, a: &Analysis) -> Option<(f32, Source)> {
        a.bpm(self.settings.trust_labels)
    }

    pub fn kind(&self, a: &Analysis) -> Kind {
        a.kind(self.settings.trust_labels).0
    }

    pub fn key(&self, a: &Analysis) -> Option<Key> {
        a.key(self.settings.trust_labels).map(|k| k.0)
    }

    /// The key as it is to be named on screen. Filters and files go by the real one.
    pub fn shown(&self, k: Key) -> Key {
        k.named(self.settings.naming)
    }

    /// Semitones from this sound to the target key.
    pub fn shift(&self, a: &Analysis) -> Option<i8> {
        let target = self.settings.target?;
        match self.key(a) {
            Some(k) => Some(k.steps_to(target)),
            None => a.note(self.settings.trust_labels).map(|n| steps(n.0, target.tonic)),
        }
    }

    pub fn guess_text(&self, g: Guess) -> String {
        g.key().map_or_else(|| g.show(self.settings.notation), |k| format!("{}?", self.shown(k).show(self.settings.notation)))
    }

    /// Key, or the root note of a one-shot.
    pub fn key_text(&self, a: &Analysis) -> Option<String> {
        self.key(a).map(|k| self.shown(k).show(self.settings.notation)).or_else(|| a.note(self.settings.trust_labels).map(|n| note_name(n.0, self.settings.notation).to_string()))
    }
}

fn tempo_fits(bpm: f32, (lo, hi): (f32, f32), octaves: bool) -> bool {
    let within = |b: f32| b >= lo - 0.05 && b <= hi + 0.05;
    within(bpm) || (octaves && (within(bpm * 2.0) || within(bpm / 2.0)))
}

/// A search word matches the path, or states a key, tempo or type outright.
fn word_fits(word: &str, lower: &str, e: &Entry, r: &Reading) -> bool {
    if e.haystack.contains(lower) {
        return true;
    }
    let Some(a) = e.status.ready() else { return false };
    if a.tags.as_ref().is_some_and(|t| t.mentions(lower)) {
        return true;
    }
    if lower.len() >= 3 && (r.kind(a).label().to_ascii_lowercase().starts_with(lower) || a.form().label().to_ascii_lowercase().starts_with(lower)) {
        return true;
    }
    if let Ok(n) = lower.trim_end_matches("bpm").parse::<f32>() {
        return n >= 50.0 && r.tempo(a).is_some_and(|t| (t.0 - n).abs() < 0.5);
    }
    if let Some((lo, hi)) = lower.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))) {
        return r.tempo(a).is_some_and(|t| tempo_fits(t.0, (lo, hi), false));
    }
    r.key(a).is_some_and(|k| [k, r.shown(k)].into_iter().any(|k| {
        [Notation::Sharps, Notation::Flats].iter().any(|n| k.show(*n) == word || k.long_name(*n).replace(' ', "") == lower)
            || k.show(Notation::Camelot).eq_ignore_ascii_case(word)
    }))
}

pub fn passes(e: &Entry, f: &Filter, words: &[(String, String)], r: &Reading) -> bool {
    if f.root.is_some_and(|root| e.root != root) || (f.single && !e.single) || !words.iter().all(|(w, l)| word_fits(w, l, e, r)) {
        return false;
    }
    if f.form.is_none() && f.kinds.is_empty() && f.key.is_none() && f.tempo.is_none() {
        return true;
    }
    let Some(a) = e.status.ready() else { return false };
    if f.form.is_some_and(|x| a.form() != x) || (!f.kinds.is_empty() && !f.kinds.contains(&r.kind(a))) {
        return false;
    }
    if let Some(want) = f.key {
        let ok = match r.key(a) {
            Some(k) => r.shown(k) == r.shown(want) || (f.neighbours && want.mixes_with(k)),
            // A one-shot fits when its note is the tonic or the fifth.
            None => a.note(r.settings.trust_labels).is_some_and(|n| n.0 == want.tonic || (f.neighbours && n.0 == (want.tonic + 7) % 12)),
        };
        if !ok {
            return false;
        }
    }
    f.tempo.is_none_or(|range| r.tempo(a).is_some_and(|t| tempo_fits(t.0, range, f.octaves)))
}

pub fn words(text: &str) -> Vec<(String, String)> {
    text.split_whitespace().map(|w| (w.to_string(), w.to_lowercase())).collect()
}

/// Compare with embedded numbers in counting order: "Loop 9" before "Loop 10".
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Equal,
            (None, _) => return Less,
            (_, None) => return Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (m, rest_a) = number(a);
                let (n, rest_b) = number(b);
                let order = m.len().cmp(&n.len()).then(m.cmp(n));
                if order != Equal {
                    return order;
                }
                (a, b) = (rest_a, rest_b);
            }
            (Some(x), Some(y)) => {
                let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if order != Equal {
                    return order;
                }
                (a, b) = (&a[1..], &b[1..]);
            }
        }
    }
}

/// Leading digits without padding zeros, and what follows them.
fn number(s: &[u8]) -> (&[u8], &[u8]) {
    let zeros = s.iter().take_while(|c| **c == b'0').count();
    let digits = s[zeros..].iter().take_while(|c| c.is_ascii_digit()).count();
    s[zeros..].split_at(digits)
}

/// Every entry in name order. Kept between calls, as sorting a large library is
/// the one slow step here.
pub fn by_name(entries: &[Entry]) -> Vec<u32> {
    let mut ids: Vec<u32> = (0..entries.len() as u32).collect();
    ids.sort_by(|a, b| natural(&entries[*a as usize].name, &entries[*b as usize].name));
    ids
}

/// `names` is the result of [`by_name`]; equal values keep its order.
pub fn arrange(entries: &[Entry], names: &[u32], f: &Filter, sort: (Column, bool), like: Option<&Analysis>, r: &Reading) -> Vec<u32> {
    let words = words(&f.text);
    let mut ids: Vec<u32> = names.iter().copied().filter(|&i| passes(&entries[i as usize], f, &words, r)).collect();
    let (column, reversed) = sort;
    if column == Column::Name {
        if reversed {
            ids.reverse();
        }
        return ids;
    }
    // Sounds without a value go last whichever way the column runs.
    let value = |i: u32| -> Option<f32> {
        let e = &entries[i as usize];
        let a = e.status.ready()?;
        Some(match column {
            Column::Kind => r.kind(a) as u8 as f32 * 10.0 + a.form() as u8 as f32,
            Column::Key => match r.key(a) {
                Some(k) => r.shown(k).camelot_hour() as f32 * 2.0 + (r.shown(k).mode == needle_core::Mode::Major) as u8 as f32,
                None => 100.0 + a.note(r.settings.trust_labels)?.0 as f32,
            },
            Column::Tempo => r.tempo(a)?.0,
            Column::Length => a.seconds,
            Column::Loudness => a.levels.lufs,
            // Nearest first, whichever way.
            Column::Shift => r.shift(a).map(|n| n.unsigned_abs() as f32 + if n > 0 { 0.5 } else { 0.0 })?,
            Column::Energy => a.character.energy,
            Column::Dance => a.character.dance,
            Column::Mood => a.character.mood,
            Column::Likeness => -like?.similarity(a),
            Column::Name => 0.0,
        })
    };
    let mut keyed: Vec<(Option<f32>, u32)> = ids.into_iter().map(|i| (value(i), i)).collect();
    keyed.sort_by(|a, b| match (a.0, b.0) {
        (Some(x), Some(y)) => if reversed { y.total_cmp(&x) } else { x.total_cmp(&y) },
        (x, y) => y.is_some().cmp(&x.is_some()),
    });
    keyed.into_iter().map(|k| k.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_sort_as_numbers() {
        let mut v = vec!["Loop 10", "loop 9", "Loop 010b", "Kick", "Loop 1"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["Kick", "Loop 1", "loop 9", "Loop 10", "Loop 010b"]);
    }

    #[test]
    fn half_time_counts_when_asked() {
        assert!(tempo_fits(70.0, (138.0, 142.0), true));
        assert!(!tempo_fits(70.0, (138.0, 142.0), false));
        assert!(tempo_fits(174.0, (86.0, 88.0), true));
    }
}
