//! Turns measurements into the answers people see.

use serde::{Deserialize, Serialize};

use crate::key::{Key, Mode, Notation, note_name};
use crate::meter::Levels;
use crate::model::{self, softmax};
use crate::names::NameHint;
use crate::tags::Tags;
use crate::timbre::{self, Character};
use crate::{Evidence, tonal};

/// Columns in the overview waveform.
pub const THUMB: usize = 128;
/// Bytes in the similarity fingerprint.
pub const PRINT: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Kick, Snare, Clap, Hat, Cymbal, Tom, Percussion, Bass, Synth, Pad, Keys, Guitar, Orchestral, Vocal, Fx, Drums, Mix,
}

impl Kind {
    /// Order matches the outputs of the type model.
    pub const ALL: [Kind; 17] = [
        Self::Kick, Self::Snare, Self::Clap, Self::Hat, Self::Cymbal, Self::Tom, Self::Percussion, Self::Bass,
        Self::Synth, Self::Pad, Self::Keys, Self::Guitar, Self::Orchestral, Self::Vocal, Self::Fx, Self::Drums, Self::Mix,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Kick => "Kick", Self::Snare => "Snare", Self::Clap => "Clap", Self::Hat => "Hat",
            Self::Cymbal => "Cymbal", Self::Tom => "Tom", Self::Percussion => "Percussion", Self::Bass => "Bass",
            Self::Synth => "Synth", Self::Pad => "Pad", Self::Keys => "Keys", Self::Guitar => "Guitar",
            Self::Orchestral => "Orchestral", Self::Vocal => "Vocal", Self::Fx => "FX", Self::Drums => "Drums",
            Self::Mix => "Full mix",
        }
    }

    pub fn is_drum(self) -> bool {
        matches!(self, Self::Kick | Self::Snare | Self::Clap | Self::Hat | Self::Cymbal | Self::Tom | Self::Percussion | Self::Drums)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Form {
    OneShot,
    Loop,
    Song,
}

impl Form {
    pub const ALL: [Form; 3] = [Self::OneShot, Self::Loop, Self::Song];

    pub fn label(self) -> &'static str {
        match self {
            Self::OneShot => "One-shot",
            Self::Loop => "Loop",
            Self::Song => "Song",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Detected<T> {
    pub value: T,
    /// Model probability, 0..=1.
    pub confidence: f32,
}

/// Where a displayed value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Audio,
    /// The file or folder name states it.
    Name,
    /// Metadata inside the file states it.
    Tag,
    /// Corrected by hand.
    You,
}

/// The nearest answer where nothing is certain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Guess {
    Key(Detected<Key>),
    Note(Detected<u8>),
}

impl Guess {
    pub fn confidence(self) -> f32 {
        match self {
            Self::Key(d) => d.confidence,
            Self::Note(d) => d.confidence,
        }
    }

    pub fn key(self) -> Option<Key> {
        if let Self::Key(d) = self { Some(d.value) } else { None }
    }

    /// With a question mark, so it never passes for an answer.
    pub fn show(self, n: Notation) -> String {
        match self {
            Self::Key(d) => format!("{}?", d.value.show(n)),
            Self::Note(d) => format!("{}?", note_name(d.value, n)),
        }
    }
}

/// Corrections made by hand. They win over everything else.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Fix {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
    /// Root note, for one-shots.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<u8>,
    /// Has no key and should not be given one, not even as a guess.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keyless: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<Form>,
}

impl Fix {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    pub seconds: f32,
    pub sample_rate: u32,
    pub channels: u16,
    pub heard_form: Form,
    /// The `heard_` fields come from the audio, never from names or tags.
    pub heard_kind: Detected<Kind>,
    pub heard_bpm: Option<Detected<f32>>,
    /// Second-best tempo, usually half or double.
    pub other_bpm: Option<f32>,
    pub heard_key: Option<Detected<Key>>,
    /// The likeliest keys, best first, however weak the evidence. For when someone
    /// wants a guess rather than no answer.
    pub key_ranks: Vec<Detected<Key>>,
    /// Root of a one-shot or bass note, as a pitch class.
    pub heard_note: Option<Detected<u8>>,
    /// The likeliest root, however weak the evidence.
    pub note_guess: Option<Detected<u8>>,
    /// Fundamental in Hz where one is clear.
    pub pitch_hz: Option<f32>,
    /// Cents away from A440.
    pub tuning: f32,
    pub levels: Levels,
    pub character: Character,
    pub onsets: u32,
    pub hint: NameHint,
    pub tag_bpm: Option<f32>,
    pub tag_key: Option<Key>,
    /// What else is written in the file, if anything.
    pub tags: Option<Box<Tags>>,
    #[serde(with = "serde_bytes_vec")]
    pub thumb: Vec<u8>,
    #[serde(with = "serde_bytes_vec")]
    pub print: Vec<u8>,
    /// Kept apart from results, so a new analysis never loses it.
    #[serde(skip)]
    pub fix: Fix,
}

mod serde_bytes_vec {
    //! Hex in JSON so exports stay readable, raw bytes in the cache.
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        if s.is_human_readable() {
            s.serialize_str(&v.iter().map(|b| format!("{b:02x}")).collect::<String>())
        } else {
            v.serialize(s)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        if !d.is_human_readable() {
            return Vec::deserialize(d);
        }
        let s = String::deserialize(d)?;
        if !s.is_ascii() || s.len() % 2 != 0 {
            return Err(D::Error::custom("not hex"));
        }
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(D::Error::custom)).collect()
    }
}

/// Loops lean towards minor keys far more than songs do. The key model is trained
/// even-handed; this puts the lean back (value printed by `training/train.py`).
const LOOP_MINOR_LEAN: f32 = 0.9;

/// Below this the audio alone does not support a tempo or key claim.
const SHOW_BPM: f32 = 0.30;
const SHOW_KEY: f32 = 0.25;
const SHOW_NOTE: f32 = 0.45;

impl Analysis {
    pub fn form(&self) -> Form {
        self.fix.form.unwrap_or(self.heard_form)
    }

    /// Type to show, and whether it can be relied on.
    pub fn kind(&self, trust_labels: bool) -> (Kind, bool) {
        if let Some(k) = self.fix.kind {
            return (k, true);
        }
        match self.hint.kind {
            // Song titles use these words freely.
            Some(k) if trust_labels && self.form() != Form::Song => (k, true),
            _ => (self.heard_kind.value, self.heard_kind.confidence > 0.5),
        }
    }

    /// Tempo to show. With `trust_labels`, a tempo written in the name or tags wins.
    pub fn bpm(&self, trust_labels: bool) -> Option<(f32, Source)> {
        if let Some(b) = self.fix.bpm {
            return Some((b, Source::You));
        }
        if trust_labels && self.form() != Form::OneShot {
            if let Some(b) = self.hint.bpm {
                return Some((b, Source::Name));
            }
            if let Some(b) = self.tag_bpm {
                return Some((b, Source::Tag));
            }
        }
        self.heard_bpm.map(|d| (d.value, Source::Audio))
    }

    /// Key to show for anything with harmony.
    pub fn key(&self, trust_labels: bool) -> Option<(Key, Source)> {
        if let Some(k) = self.fix.key {
            return Some((k, Source::You));
        }
        // A note set by hand replaces a guessed key.
        if self.fix.note.is_some() || self.fix.keyless || self.kind(trust_labels).0.is_drum() {
            return None;
        }
        if trust_labels {
            if let Some(k) = self.hint.key() {
                return Some((k, Source::Name));
            }
            if let Some(k) = self.tag_key {
                return Some((k, Source::Tag));
            }
            // The name gives a root but no mode: keep our mode when the root agrees.
            if let (Some(root), Some(k)) = (self.hint.root, self.heard_key)
                && self.form() != Form::OneShot
            {
                return Some((Key::new(root, k.value.mode), Source::Name));
            }
        }
        self.heard_key.map(|d| (d.value, Source::Audio))
    }

    /// Root note to show for one-shots, where a full key would be a guess.
    pub fn note(&self, trust_labels: bool) -> Option<(u8, Source)> {
        if let Some(n) = self.fix.note {
            return Some((n, Source::You));
        }
        if self.fix.keyless || self.form() != Form::OneShot {
            return None;
        }
        if trust_labels && let Some(r) = self.hint.root {
            return Some((r, Source::Name));
        }
        self.heard_note.map(|d| (d.value, Source::Audio))
    }

    /// What to offer when [`Self::key`] and [`Self::note`] have no answer.
    pub fn guess(&self, trust_labels: bool) -> Option<Guess> {
        if self.fix.keyless || self.key(trust_labels).is_some() || self.note(trust_labels).is_some() {
            return None;
        }
        if self.form() == Form::OneShot {
            self.note_guess.map(Guess::Note)
        } else {
            self.key_ranks.first().copied().map(Guess::Key)
        }
    }

    /// The label and the audio clearly disagree. Half and double tempo, and
    /// closely related keys, are not disagreements.
    pub fn bpm_conflict(&self) -> bool {
        let (Some(label), Some(d)) = (self.hint.bpm.or(self.tag_bpm), self.heard_bpm) else { return false };
        self.fix.bpm.is_none() && d.confidence > 0.85 && self.form() != Form::OneShot && [0.5, 1.0, 2.0].iter().all(|r| (d.value * r / label - 1.0).abs() > 0.03)
    }

    pub fn key_conflict(&self) -> bool {
        let (Some(label), Some(d)) = (self.hint.key().or(self.tag_key), self.heard_key) else { return false };
        self.fix.key.is_none() && self.fix.note.is_none() && !self.fix.keyless && d.confidence > 0.8 && !label.mixes_with(d.value) && label.tonic != d.value.tonic
    }

    /// 0..=1, one meaning indistinguishable to the type model.
    pub fn similarity(&self, other: &Self) -> f32 {
        let (mut ab, mut aa, mut bb) = (0u64, 0u64, 0u64);
        for (a, b) in self.print.iter().zip(&other.print) {
            let (a, b) = (*a as u64, *b as u64);
            ab += a * b;
            aa += a * a;
            bb += b * b;
        }
        if aa == 0 || bb == 0 {
            return 0.0;
        }
        let shape = ab as f32 / ((aa as f32) * (bb as f32)).sqrt();
        let length = (-(self.seconds.max(0.02) / other.seconds.max(0.02)).ln().abs() * 0.12).exp();
        shape * length
    }
}

fn best(p: &[f32]) -> (usize, f32) {
    p.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0))
}

/// Score each pitch class as a possible tonic by viewing the chroma from it.
fn from_each_tonic(net: &model::Mlp, chroma: &tonal::Chroma, minor_lean: f32) -> Vec<f32> {
    let mut view = [0.0f32; 12 * tonal::LAYERS];
    let mut out = Vec::with_capacity(24);
    for k in 0..12 {
        for (l, row) in chroma.iter().enumerate() {
            for i in 0..12 {
                view[l * 12 + i] = row[(i + k) % 12];
            }
        }
        out.extend(net.run(&view).1);
        if net.outputs() == 2 {
            out[k * 2 + 1] += minor_lean;
        }
    }
    softmax(&mut out);
    out
}

/// Output `i` of the key model.
fn key_of(i: usize) -> Key {
    Key::new((i / 2) as u8, if i.is_multiple_of(2) { Mode::Major } else { Mode::Minor })
}

pub fn decide(e: &Evidence, hint: NameHint) -> Analysis {
    let (hidden, mut types) = model::TYPE.run(&e.timbre);
    softmax(&mut types);
    if e.seconds < 75.0 {
        // Few packs label their mixes, so the model learned "Mix" mostly from songs.
        types[Kind::Mix as usize] *= 0.5;
    }
    let (_, mut form) = model::FORM.run(&e.timbre);
    softmax(&mut form);
    let form = if e.seconds > 75.0 {
        Form::Song
    } else if form[1] > 0.5 && e.seconds > 0.9 {
        Form::Loop
    } else {
        Form::OneShot
    };
    if form == Form::Song {
        types[Kind::Drums as usize] *= 0.3;
    } else if form == Form::OneShot {
        types[Kind::Drums as usize] *= 0.2;
    }
    let sum: f32 = types.iter().sum();
    let (k, p) = best(&types);
    let kind = Detected { value: Kind::ALL[k], confidence: p / sum.max(1e-6) };

    let silent = e.levels.peak_db < -66.0;
    let mut heard_bpm = None;
    let mut other_bpm = None;
    if form != Form::OneShot && !silent && !e.rhythm.candidates.is_empty() {
        let mut scores: Vec<f32> = e.rhythm.candidates.iter().map(|c| model::TEMPO.run(&c.features).1[0]).collect();
        softmax(&mut scores);
        let (i, p) = best(&scores);
        let bpm = tidy(e.rhythm.candidates[i].bpm, e.seconds);
        if p >= SHOW_BPM {
            heard_bpm = Some(Detected { value: bpm, confidence: p });
            scores[i] = -1.0;
            let (j, q) = best(&scores);
            if q > 0.04 {
                other_bpm = Some(tidy(e.rhythm.candidates[j].bpm, e.seconds));
            }
        }
    }

    let pitched = e.tonal.chroma[5].iter().any(|v| *v > 0.0) && !silent;
    let mut heard_key = None;
    let mut heard_note = None;
    let mut key_ranks = Vec::new();
    let mut note_guess = None;
    // Noise makes the models sure of nothing in particular, so weigh them by how
    // much of the sound is pitch at all.
    let footing = (e.tonal.tonalness / 0.4).min(1.0);
    if pitched {
        let mut p = from_each_tonic(&model::KEY, &e.tonal.chroma, if form == Form::Song { 0.0 } else { LOOP_MINOR_LEAN });
        for _ in 0..3 {
            let (i, c) = best(&p);
            p[i] = 0.0;
            key_ranks.push(Detected { value: key_of(i), confidence: c * footing });
        }
        let (i, c) = best(&from_each_tonic(&model::ROOT, &e.tonal.chroma, 0.0));
        note_guess = Some(Detected { value: i as u8, confidence: c * footing });
    }
    if pitched && form != Form::OneShot && !kind.value.is_drum() && e.tonal.tonalness > 0.12 {
        let (i, p) = best(&from_each_tonic(&model::KEY, &e.tonal.chroma, if form == Form::Song { 0.0 } else { LOOP_MINOR_LEAN }));
        if p >= SHOW_KEY {
            heard_key = Some(Detected { value: key_of(i), confidence: p });
        }
    }
    let can_ring = !matches!(kind.value, Kind::Hat | Kind::Cymbal | Kind::Clap | Kind::Drums | Kind::Snare | Kind::Percussion) || e.tonal.voiced > 0.6;
    if pitched && form == Form::OneShot && can_ring && e.tonal.tonalness > 0.3 {
        let (i, p) = best(&from_each_tonic(&model::ROOT, &e.tonal.chroma, 0.0));
        if p >= SHOW_NOTE {
            heard_note = Some(Detected { value: i as u8, confidence: p });
        }
    }
    let pitch_hz = (e.tonal.f0 > 0.0 && e.tonal.voiced > 0.4 && form != Form::Song && !kind.value.is_drum() | (kind.value == Kind::Kick) | (kind.value == Kind::Tom)).then_some(e.tonal.f0);

    let character = timbre::character(&e.mel, &e.tonal, &e.rhythm, &e.levels, e.seconds, heard_bpm.map(|b| b.value),
        heard_key.map(|k| if k.value.mode == Mode::Major { 0.5 + 0.5 * k.confidence } else { 0.5 - 0.5 * k.confidence }));

    let top = hidden.iter().copied().fold(1e-6f32, f32::max);
    Analysis {
        seconds: e.seconds,
        sample_rate: e.stream.sample_rate,
        channels: e.stream.channels,
        heard_form: form,
        heard_kind: kind,
        heard_bpm,
        other_bpm,
        heard_key,
        key_ranks,
        heard_note,
        note_guess,
        pitch_hz,
        tuning: e.tonal.tuning,
        levels: e.levels,
        character,
        onsets: e.rhythm.onsets.len() as u32,
        hint,
        tag_bpm: e.stream.tags.bpm,
        tag_key: e.stream.tags.key,
        tags: (!e.stream.tags.is_empty()).then(|| Box::new(e.stream.tags.clone())),
        thumb: e.thumb.to_vec(),
        print: hidden.iter().take(PRINT).map(|v| (v / top * 255.0) as u8).collect(),
        fix: Fix::default(),
    }
}

/// Round to a whole tempo when the measurement cannot tell the difference.
fn tidy(bpm: f32, seconds: f32) -> f32 {
    let slack = (bpm * 0.006 / seconds.max(0.5) * 2.0).clamp(0.06, 0.5);
    if (bpm - bpm.round()).abs() <= slack { bpm.round() } else { (bpm * 100.0).round() / 100.0 }
}

pub fn thumbnail(x: &[f32]) -> [u8; THUMB] {
    let mut out = [0u8; THUMB];
    let peaks: Vec<f32> = (0..THUMB)
        .map(|i| x[i * x.len() / THUMB..(i + 1) * x.len() / THUMB].iter().fold(0.0f32, |a, v| a.max(v.abs())))
        .collect();
    let top = peaks.iter().copied().fold(1e-6f32, f32::max);
    for (o, p) in out.iter_mut().zip(peaks) {
        *o = (p / top * 255.0) as u8;
    }
    out
}
