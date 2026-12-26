//! Musical keys and the notations people actually use for them.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
pub const FLATS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum Mode {
    Major,
    Minor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub struct Key {
    /// Pitch class of the tonic, C = 0.
    pub tonic: u8,
    pub mode: Mode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Notation {
    #[default]
    Sharps,
    Flats,
    Camelot,
    OpenKey,
}

impl Notation {
    pub const ALL: [Notation; 4] = [Self::Sharps, Self::Flats, Self::Camelot, Self::OpenKey];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sharps => "Sharps",
            Self::Flats => "Flats",
            Self::Camelot => "Camelot",
            Self::OpenKey => "Open Key",
        }
    }

    /// The one worth showing beside this: a code beside a name, a name beside a code.
    pub fn other(self) -> Self {
        match self {
            Self::Sharps | Self::Flats => Self::Camelot,
            Self::Camelot | Self::OpenKey => Self::Sharps,
        }
    }
}

/// Which of two relative keys to name. They share every note, so either will do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Naming {
    #[default]
    AsFound,
    Minor,
    Major,
}

impl Naming {
    pub const ALL: [Naming; 3] = [Self::AsFound, Self::Minor, Self::Major];

    pub fn label(self) -> &'static str {
        match self {
            Self::AsFound => "As detected",
            Self::Minor => "All minor",
            Self::Major => "All major",
        }
    }
}

/// The shortest way from one pitch class to another, in semitones: -5..=6.
pub fn steps(from: u8, to: u8) -> i8 {
    let up = ((to + 12 - from % 12) % 12) as i8;
    if up > 6 { up - 12 } else { up }
}

impl Key {
    pub const fn new(tonic: u8, mode: Mode) -> Self {
        Self { tonic: tonic % 12, mode }
    }

    /// Position 0..24: majors first, then minors.
    pub fn index(self) -> usize {
        self.tonic as usize + if self.mode == Mode::Minor { 12 } else { 0 }
    }

    pub fn from_index(i: usize) -> Self {
        Self::new((i % 12) as u8, if i % 24 < 12 { Mode::Major } else { Mode::Minor })
    }

    /// Hour on the Camelot wheel, 1..=12.
    pub fn camelot_hour(self) -> u8 {
        let major = if self.mode == Mode::Major { self.tonic } else { (self.tonic + 3) % 12 };
        (major * 7 + 7) % 12 + 1
    }

    pub fn from_camelot(hour: u8, mode: Mode) -> Self {
        let major = ((hour + 12 - 8) % 12 * 7) % 12;
        match mode {
            Mode::Major => Self::new(major, mode),
            Mode::Minor => Self::new(major + 9, mode),
        }
    }

    pub fn relative(self) -> Self {
        match self.mode {
            Mode::Major => Self::new(self.tonic + 9, Mode::Minor),
            Mode::Minor => Self::new(self.tonic + 3, Mode::Major),
        }
    }

    pub fn named(self, naming: Naming) -> Self {
        match naming {
            Naming::Minor if self.mode == Mode::Major => self.relative(),
            Naming::Major if self.mode == Mode::Minor => self.relative(),
            _ => self,
        }
    }

    /// Semitones to pitch this by, so that it shares its notes with `target`.
    pub fn steps_to(self, target: Self) -> i8 {
        let me = if self.mode == target.mode { self } else { self.relative() };
        steps(me.tonic, target.tonic)
    }

    /// Same key, its relative, or a fifth either way: the harmonic-mixing set.
    pub fn mixes_with(self, other: Self) -> bool {
        let d = (self.camelot_hour() + 12 - other.camelot_hour()) % 12;
        if self.mode == other.mode { matches!(d, 0 | 1 | 11) } else { d == 0 }
    }

    pub fn show(self, n: Notation) -> String {
        let suffix = if self.mode == Mode::Minor { "m" } else { "" };
        match n {
            Notation::Sharps => format!("{}{suffix}", SHARPS[self.tonic as usize]),
            Notation::Flats => format!("{}{suffix}", FLATS[self.tonic as usize]),
            Notation::Camelot => {
                format!("{}{}", self.camelot_hour(), if self.mode == Mode::Minor { "A" } else { "B" })
            }
            Notation::OpenKey => {
                let h = (self.camelot_hour() + 4) % 12 + 1;
                format!("{h}{}", if self.mode == Mode::Minor { "m" } else { "d" })
            }
        }
    }

    pub fn long_name(self, n: Notation) -> String {
        let names = if n == Notation::Flats { FLATS } else { SHARPS };
        format!("{} {}", names[self.tonic as usize], if self.mode == Mode::Minor { "minor" } else { "major" })
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.show(Notation::Sharps))
    }
}

pub fn note_name(tonic: u8, n: Notation) -> &'static str {
    if n == Notation::Flats { FLATS[tonic as usize % 12] } else { SHARPS[tonic as usize % 12] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camelot_matches_the_printed_wheel() {
        let cases = [("Am", 9, Mode::Minor, "8A"), ("C", 0, Mode::Major, "8B"), ("G#m", 8, Mode::Minor, "1A"),
            ("B", 11, Mode::Major, "1B"), ("C#m", 1, Mode::Minor, "12A"), ("E", 4, Mode::Major, "12B"),
            ("Fm", 5, Mode::Minor, "4A"), ("F", 5, Mode::Major, "7B"), ("F#", 6, Mode::Major, "2B")];
        for (name, tonic, mode, code) in cases {
            let k = Key::new(tonic, mode);
            assert_eq!(k.to_string(), name);
            assert_eq!(k.show(Notation::Camelot), code);
            assert_eq!(Key::from_camelot(k.camelot_hour(), mode), k);
        }
        assert_eq!(Key::new(0, Mode::Major).show(Notation::OpenKey), "1d");
        assert_eq!(Key::new(9, Mode::Minor).show(Notation::OpenKey), "1m");
    }

    #[test]
    fn pitching_goes_the_short_way() {
        let (d, bm, gsm) = (Key::new(2, Mode::Major), Key::new(11, Mode::Minor), Key::new(8, Mode::Minor));
        assert_eq!(d.named(Naming::Minor), bm);
        assert_eq!(bm.named(Naming::Major), d);
        assert_eq!(bm.named(Naming::Minor), bm);
        assert_eq!(d.named(Naming::AsFound), d);
        assert_eq!(bm.steps_to(gsm), -3);
        assert_eq!(d.steps_to(gsm), -3);
        assert_eq!(gsm.steps_to(d), 3);
        for (a, b) in (0..24).flat_map(|a| (0..24).map(move |b| (Key::from_index(a), Key::from_index(b)))) {
            let n = a.steps_to(b);
            assert!((-5..=6).contains(&n));
            let moved = Key::new((a.tonic as i8 + n).rem_euclid(12) as u8, a.mode);
            assert!(moved == b || moved.relative() == b);
        }
    }

    #[test]
    fn neighbours_mix() {
        let am = Key::new(9, Mode::Minor);
        for k in [am, am.relative(), Key::new(4, Mode::Minor), Key::new(2, Mode::Minor)] {
            assert!(am.mixes_with(k));
        }
        assert!(!am.mixes_with(Key::new(9, Mode::Major)));
        assert_eq!(am.relative().relative(), am);
        assert!((0..24).all(|i| Key::from_index(i).index() == i));
    }
}
