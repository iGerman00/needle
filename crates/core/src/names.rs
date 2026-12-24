//! Reads what a file name already claims: "Lead Loop 35 - Em 150 BPM.wav".

use crate::key::{Key, Mode};
use crate::verdict::Kind;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NameHint {
    pub bpm: Option<f32>,
    /// Pitch class of a named root.
    pub root: Option<u8>,
    /// Present only when the name states a mode.
    pub mode: Option<Mode>,
    pub kind: Option<Kind>,
}

impl NameHint {
    pub fn key(&self) -> Option<Key> {
        Some(Key::new(self.root?, self.mode?))
    }

    pub fn from_path(path: &Path) -> Self {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let mut hint = parse(stem);
        // Construction kits often put tempo and key on the folder only.
        for folder in path.ancestors().skip(1).take(2) {
            if hint.bpm.is_some() && hint.root.is_some() {
                break;
            }
            let Some(name) = folder.file_name().and_then(|n| n.to_str()) else { break };
            let f = parse(name);
            // A folder has to say "BPM"; bare numbers in folder names are catalogue numbers.
            if hint.bpm.is_none() && name.to_ascii_lowercase().contains("bpm") {
                hint.bpm = f.bpm;
            }
            if hint.root.is_none() && f.mode.is_some() {
                hint.root = f.root;
                hint.mode = f.mode;
            }
        }
        let folder = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");
        // "Snares & Claps" says nothing about any one file in it.
        hint.kind = kinds(stem).first().copied().or_else(|| match kinds(folder)[..] {
            [one] => Some(one),
            _ => None,
        });
        hint
    }
}

fn split(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() || c == '#' || c == '♯' || c == '♭' || (c == '.' && cur.chars().all(|c| c.is_ascii_digit()) && !cur.is_empty()) {
            cur.push(match c { '♯' => '#', '♭' => 'b', c => c });
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn tempo(s: &str) -> Option<f32> {
    let v: f32 = s.trim_end_matches('.').parse().ok()?;
    (50.0..=220.0).contains(&v).then_some(v)
}

/// "C#m", "Ebmin", "F" to a pitch class and an optional mode.
pub fn parse_key(token: &str) -> Option<(u8, Option<Mode>)> {
    let mut chars = token.chars();
    let base = match chars.next()? {
        'C' => 0, 'D' => 2, 'E' => 4, 'F' => 5, 'G' => 7, 'A' => 9, 'B' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (acc, rest) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b') {
        (11, r)
    } else if rest.to_ascii_lowercase().starts_with("sharp") {
        (1, &rest[5..])
    } else if rest.to_ascii_lowercase().starts_with("flat") {
        (11, &rest[4..])
    } else {
        (0, rest)
    };
    let mode = match rest {
        "" => None,
        "m" => Some(Mode::Minor),
        "M" => Some(Mode::Major),
        r => Some(mode_word(r)?),
    };
    Some(((base + acc) % 12, mode))
}

fn mode_word(s: &str) -> Option<Mode> {
    match s.to_ascii_lowercase().as_str() {
        "min" | "minor" => Some(Mode::Minor),
        "maj" | "major" => Some(Mode::Major),
        _ => None,
    }
}

/// Every type named in `text`, most telling first: in "808 Kick" the kick wins.
fn kinds(text: &str) -> Vec<Kind> {
    const WORDS: &[(Kind, &[&str])] = &[
        (Kind::Drums, &["drumloop", "drumloops", "drums", "breakbeat", "drum loop", "drum loops", "top loop", "drum break", "drum fill"]),
        (Kind::Kick, &["kick", "kicks", "bassdrum", "bassdrums", "bass drum"]),
        (Kind::Snare, &["snare", "snares", "rimshot"]),
        (Kind::Clap, &["clap", "claps", "snap", "snaps"]),
        (Kind::Hat, &["hat", "hats", "hihat", "hihats"]),
        (Kind::Cymbal, &["crash", "crashes", "cymbal", "cymbals", "ride", "rides"]),
        (Kind::Tom, &["tom", "toms"]),
        (Kind::Percussion, &["perc", "percs", "percussion", "percussions", "conga", "bongo", "shaker", "tambourine", "cowbell"]),
        (Kind::Fx, &["fx", "sfx", "riser", "risers", "downlifter", "downlifters", "uplifter", "uplifters", "impact", "impacts", "sweep", "sweeps", "foley", "whoosh"]),
        (Kind::Vocal, &["vocal", "vocals", "vox", "acapella", "vocoder", "choir", "chant", "chants"]),
        (Kind::Bass, &["bass", "808", "808s", "reese", "subbass"]),
        (Kind::Guitar, &["guitar", "guitars", "ukulele", "banjo"]),
        (Kind::Keys, &["piano", "rhodes", "organ", "marimba"]),
        (Kind::Orchestral, &["strings", "violin", "cello", "brass", "trumpet", "flute", "orchestra", "orchestral", "sax"]),
        (Kind::Pad, &["pad", "pads", "ambience", "atmosphere", "drone"]),
        (Kind::Synth, &["synth", "synths", "lead", "leads", "pluck", "plucks", "arp", "arps", "stab", "stabs"]),
    ];
    let spaced: String = std::iter::once(' ')
        .chain(text.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }))
        .chain(std::iter::once(' '))
        .collect::<String>()
        .replace(" hi hat", " hihat");
    // "Kick1" is a kick; "808" stays a number.
    let words: Vec<&str> = spaced.split_whitespace().map(|w| match w.trim_end_matches(|c: char| c.is_ascii_digit()) { "" => w, t => t }).collect();
    let line = format!(" {} ", words.join(" "));
    // Genre and pack names that contain an instrument.
    let line = [" bass house ", " future bass ", " drum and bass ", " drum n bass "].iter().fold(line, |l, g| l.replace(g, " "));
    WORDS.iter().filter(|(_, names)| names.iter().any(|n| line.contains(&format!(" {n} ")))).map(|w| w.0).collect()
}

pub fn parse(text: &str) -> NameHint {
    let tokens = split(text);
    let mut hint = NameHint::default();
    for (i, t) in tokens.iter().enumerate() {
        let low = t.to_ascii_lowercase();
        if low == "bpm" {
            let before = i.checked_sub(1).and_then(|j| tempo(&tokens[j]));
            let after = tokens.get(i + 1).and_then(|n| tempo(n));
            hint.bpm = before.or(after).or(hint.bpm);
        } else if let Some(n) = low.strip_suffix("bpm").or_else(|| low.strip_prefix("bpm")) {
            hint.bpm = tempo(n).or(hint.bpm);
        }
    }
    // Later tokens win: packs put the key at the end, and "A" or "E" early on is
    // usually a word or a variant letter.
    let bare_ok = |i: usize| i > 0 && (i + 1 == tokens.len() || tempo(&tokens[i + 1]).is_some() || tokens[i + 1].eq_ignore_ascii_case("bpm") || tempo(&tokens[i - 1]).is_some() || tokens[i - 1].eq_ignore_ascii_case("bpm") || tokens[i - 1].eq_ignore_ascii_case("key"));
    for i in (0..tokens.len()).rev() {
        let Some((root, mode)) = parse_key(&tokens[i]) else { continue };
        let next = tokens.get(i + 1).and_then(|t| mode_word(t));
        let sharp = tokens[i].contains('#') || (tokens[i].len() >= 2 && tokens[i].as_bytes()[1] == b'b');
        if let Some(m) = mode.or(next) {
            hint.root = Some(root);
            hint.mode = Some(m);
            break;
        }
        if hint.root.is_none() && (sharp || bare_ok(i)) {
            hint.root = Some(root);
        }
    }
    // "SHE_Bass_Loop_125_C#m_1": a plausible bare number beside a stated key.
    if hint.bpm.is_none() && hint.root.is_some() {
        for i in 1..tokens.len() {
            let near = |j: usize| tokens.get(j).is_some_and(|t| parse_key(t).is_some());
            if tokens[i].len() >= 2 && (near(i + 1) || near(i - 1)) && tokens[i].parse::<f32>().is_ok_and(|v| (70.0..=180.0).contains(&v)) && !tokens[i].starts_with('0') {
                hint.bpm = tempo(&tokens[i]);
            }
        }
    }
    hint
}

#[cfg(test)]
mod tests {
    use super::*;
    use Mode::*;

    #[test]
    fn reads_common_pack_styles() {
        let t = |s: &str, bpm: Option<f32>, root: Option<u8>, mode: Option<Mode>| {
            assert_eq!(parse(s), NameHint { bpm, root, mode, kind: None }, "{s}");
        };
        t("Cymatics - Vocal Essentials Vocoder Loop 9 - 128 BPM D# Maj", Some(128.0), Some(3), Some(Major));
        t("Cymatics - Guitar Melody Loop 8 - 128 BPM Dmin", Some(128.0), Some(2), Some(Minor));
        t("SHE_Bass_Loop_125_C#m_1", Some(125.0), Some(1), Some(Minor));
        t("Ultrasonic - Riser 11 - 128 BPM - C", Some(128.0), Some(0), None);
        t("VEDM Bass Shots  046 G", None, Some(7), None);
        t("10 Pad 126 Em", Some(126.0), Some(4), Some(Minor));
        t("BSHE_Drum_Loop_15 (126 BPM)", Some(126.0), None, None);
        t("KSHMR_Big_Kick_01__A_", None, Some(9), None);
        t("Kick1", None, None, None);
        t("A Little Sound - Same Thing", None, None, None);
        t("Vocal 174bpm Bbmin", Some(174.0), Some(10), Some(Minor));
    }

    #[test]
    fn names_state_a_type() {
        let t = |p: &str, k: Option<Kind>| assert_eq!(NameHint::from_path(Path::new(p)).kind, k, "{p}");
        t("Kits/01 Drums Verse.wav", Some(Kind::Drums));
        t("x/808 Kick 04.wav", Some(Kind::Kick));
        t("x/Hi-Hat_Closed3.wav", Some(Kind::Hat));
        t("808s/Zay G.wav", Some(Kind::Bass));
        t("Snares & Claps/07.wav", None);
        t("Future Bass Essentials/Melody 3.wav", None);
        t("x/Leader Tomorrow.wav", None);
        t("x/Synth Bass Loop.wav", Some(Kind::Bass));
    }

    #[test]
    fn folder_fills_the_gaps() {
        let h = NameHint::from_path(Path::new("Kits/Kit5 (124 BPM, A#min)/Drop Bass.wav"));
        assert_eq!(h, NameHint { bpm: Some(124.0), root: Some(10), mode: Some(Minor), kind: Some(Kind::Bass) });
        let h = NameHint::from_path(Path::new("Drumloops 120 BPM/VEDH Drumloop 077.wav"));
        assert_eq!(h.bpm, Some(120.0));
    }
}
