//! What the maker of a file wrote inside it: ID3 (also inside WAV and AIFF), Vorbis
//! comments, MP4 atoms, APE, RIFF INFO, and the tempo in the ACID loop chunk.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use lofty::config::ParseOptions;
use lofty::file::{TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};
use serde::{Deserialize, Serialize};

use crate::key::{Key, Mode};
use crate::names;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: Option<String>,
    pub label: Option<String>,
    pub composer: Option<String>,
    pub comment: Option<String>,
    pub bpm: Option<f32>,
    pub key: Option<Key>,
    /// There is a picture to fetch with [`cover`].
    pub cover: bool,
}

impl Tags {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Take from `other` whatever is missing here.
    pub fn fill(&mut self, other: Self) {
        let text = |mine: &mut Option<String>, theirs| {
            if mine.is_none() {
                *mine = theirs;
            }
        };
        text(&mut self.title, other.title);
        text(&mut self.artist, other.artist);
        text(&mut self.album, other.album);
        text(&mut self.genre, other.genre);
        text(&mut self.year, other.year);
        text(&mut self.label, other.label);
        text(&mut self.composer, other.composer);
        text(&mut self.comment, other.comment);
        self.bpm = self.bpm.or(other.bpm);
        self.key = self.key.or(other.key);
        self.cover |= other.cover;
    }

    /// Whether any written field contains `lower`, which is in lower case.
    pub fn mentions(&self, lower: &str) -> bool {
        [&self.title, &self.artist, &self.album, &self.genre, &self.label, &self.composer].into_iter().flatten().any(|t| t.to_lowercase().contains(lower))
    }
}

/// Fit for one line on screen: no control characters, no padding, no essays.
pub(crate) fn clean(text: &str) -> Option<String> {
    let line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(400).collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then_some(line)
}

pub(crate) fn tempo(text: &str) -> Option<f32> {
    let digits: String = text.trim().replace(',', ".").chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse().ok().filter(|b| (20.0..400.0).contains(b))
}

/// "8A", "1m", "F#m", "A minor". Without a mode a tag means major.
pub(crate) fn key(text: &str) -> Option<Key> {
    let first = text.split(['/', ',', ';', '|']).next()?.trim();
    code(first).or_else(|| {
        let joined: String = first.split_whitespace().collect();
        let (root, mode) = names::parse_key(&joined)?;
        Some(Key::new(root, mode.unwrap_or(Mode::Major)))
    })
}

/// A Camelot or Open Key code.
fn code(text: &str) -> Option<Key> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let hour: u8 = text[..digits].parse().ok().filter(|h| (1..=12).contains(h))?;
    let open = (hour + 6) % 12 + 1;
    match &text[digits..] {
        "A" | "a" => Some(Key::from_camelot(hour, Mode::Minor)),
        "B" | "b" => Some(Key::from_camelot(hour, Mode::Major)),
        "m" => Some(Key::from_camelot(open, Mode::Minor)),
        "d" => Some(Key::from_camelot(open, Mode::Major)),
        _ => None,
    }
}

fn options() -> ParseOptions {
    ParseOptions::new().read_properties(false).read_cover_art(true)
}

fn open(path: &Path) -> Option<TaggedFile> {
    Probe::open(path).ok()?.options(options()).guess_file_type().ok()?.read().ok()
}

fn from_tag(tag: &Tag) -> Tags {
    let text = |keys: &[ItemKey]| keys.iter().find_map(|k| tag.get_string(*k).and_then(clean));
    let comment = text(&[ItemKey::Comment]);
    Tags {
        title: text(&[ItemKey::TrackTitle]),
        artist: text(&[ItemKey::TrackArtist, ItemKey::AlbumArtist]),
        album: text(&[ItemKey::AlbumTitle]),
        genre: text(&[ItemKey::Genre]),
        // Dates come as "2018-03-01T12:00"; the year is the part worth reading.
        year: text(&[ItemKey::RecordingDate, ItemKey::Year, ItemKey::ReleaseDate])
            .and_then(|d| d.get(..4).filter(|y| y.bytes().all(|b| b.is_ascii_digit()) && *y > "1000").map(String::from)),
        label: text(&[ItemKey::Label, ItemKey::Publisher]),
        composer: text(&[ItemKey::Composer]),
        bpm: text(&[ItemKey::Bpm, ItemKey::IntegerBpm]).and_then(|t| tempo(&t)),
        // Key finders often write "8A - Energy 6" into the comment.
        key: text(&[ItemKey::InitialKey]).and_then(|t| key(&t)).or_else(|| code(comment.as_deref()?.split_whitespace().next()?)),
        comment,
        cover: !tag.pictures().is_empty(),
    }
}

/// Everything written in the file. A strange tag never costs the analysis: whatever
/// cannot be read is left out.
pub fn read(path: &Path) -> Tags {
    gather(|| open(path), || File::open(path).ok())
}

/// The same for a file in memory.
pub fn read_from(bytes: &[u8]) -> Tags {
    let open = || Probe::new(Cursor::new(bytes)).options(options()).guess_file_type().ok()?.read().ok();
    gather(open, || Some(Cursor::new(bytes)))
}

fn gather<R: Read + Seek>(tagged: impl Fn() -> Option<TaggedFile>, plain: impl Fn() -> Option<R>) -> Tags {
    catch_unwind(AssertUnwindSafe(|| {
        let mut out = Tags::default();
        if let Some(file) = tagged() {
            file.primary_tag().into_iter().chain(file.tags()).for_each(|t| out.fill(from_tag(t)));
        }
        out.bpm = out.bpm.or_else(|| loop_tempo(plain()?));
        out
    }))
    .unwrap_or_default()
}

/// The front cover, or failing that the first picture, as stored.
pub fn cover(path: &Path) -> Option<Vec<u8>> {
    catch_unwind(AssertUnwindSafe(|| {
        let file = open(path)?;
        let mut pictures = file.tags().iter().flat_map(|t| t.pictures());
        let front = file.tags().iter().find_map(|t| t.get_picture_type(PictureType::CoverFront));
        front.or_else(|| pictures.next()).map(|p| p.data().to_vec())
    }))
    .ok()
    .flatten()
}

/// Tempo from the ACID chunk of a WAV. Programs fill it with their project tempo
/// whatever the sound is, so it counts only where whole bars fit the length.
/// The root note beside it is nearly always an untouched default and is not used.
fn loop_tempo(mut f: impl Read + Seek) -> Option<f32> {
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    if !head.starts_with(b"RIFF") || &head[8..] != b"WAVE" {
        return None;
    }
    let word = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (mut rate, mut length, mut acid) = (0, 0, None);
    let mut at = 12u64;
    for _ in 0..64 {
        let mut chunk = [0u8; 8];
        if f.seek(SeekFrom::Start(at)).is_err() || f.read_exact(&mut chunk).is_err() {
            break;
        }
        let n = word(&chunk, 4) as u64;
        match &chunk[..4] {
            b"fmt " if n >= 12 => {
                let mut b = [0u8; 12];
                f.read_exact(&mut b).ok()?;
                rate = word(&b, 8);
            }
            b"data" => length = n,
            b"acid" if n >= 24 => {
                let mut b = [0u8; 24];
                f.read_exact(&mut b).ok()?;
                acid = Some(b);
            }
            _ => {}
        }
        at += 8 + n + (n & 1);
    }
    let b = acid?;
    let (one_shot, beats, bpm) = (word(&b, 0) & 1 == 1, word(&b, 12), f32::from_bits(word(&b, 20)));
    if one_shot || beats == 0 || beats % 4 != 0 || rate == 0 || !(40.0..=250.0).contains(&bpm) {
        return None;
    }
    let seconds = length as f32 / rate as f32;
    ((beats as f32 * 60.0 / bpm / seconds - 1.0).abs() < 0.012).then_some((bpm * 100.0).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_in_every_common_spelling() {
        for (text, want) in [("8A", "Am"), ("8B", "C"), ("1m", "Am"), ("1d", "C"), ("6m", "G#m"), ("F#m", "F#m"), ("Bbm", "A#m"), ("A minor", "Am"), ("C", "C"), ("Eb Major", "D#"), ("4A/Fm", "Fm")] {
            assert_eq!(key(text).map(|k| k.to_string()).as_deref(), Some(want), "{text}");
        }
        for text in ["", "13A", "0A", "o", "8", "None"] {
            assert_eq!(key(text), None, "{text}");
        }
    }

    #[test]
    fn tempos_and_text() {
        assert_eq!(tempo("128"), Some(128.0));
        assert_eq!(tempo("127,5 BPM"), Some(127.5));
        assert_eq!(tempo("0"), None);
        assert_eq!(clean(" a\0 b\n"), Some("a b".into()));
        assert_eq!(clean("\0 "), None);
    }
}
