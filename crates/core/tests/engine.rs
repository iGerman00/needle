//! End-to-end checks on synthesised audio, where the right answer is known.

use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

use needle_core::{Engine, Error, Form, Key, Mode};

const RATE: u32 = 44_100;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("needle-{}-{name}", std::process::id())))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn wav(path: &Path, x: &[f32], channels: u16) {
    let data: Vec<u8> = x.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + data.len() as u32).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(channels.to_le_bytes());
    b.extend(RATE.to_le_bytes());
    b.extend((RATE * channels as u32 * 2).to_le_bytes());
    b.extend((channels * 2).to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((data.len() as u32).to_le_bytes());
    b.extend(data);
    std::fs::write(path, b).unwrap();
}

/// Kick on every beat, noise hat between, chords every bar.
fn groove(bpm: f32, bars: usize, chords: &[[i32; 3]]) -> Vec<f32> {
    let beat = 60.0 / bpm;
    let n = (bars as f32 * 4.0 * beat * RATE as f32).round() as usize;
    let mut seed = 1u32;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            let in_beat = t % beat;
            let kick = (TAU * (50.0 * in_beat - 6.0 * (-in_beat * 30.0).exp())).sin() * (-in_beat * 14.0).exp();
            let hat = noise * (-((t + beat / 2.0) % beat) * 60.0).exp() * 0.2;
            let chord = if chords.is_empty() {
                0.0
            } else {
                let c = chords[(t / (4.0 * beat)) as usize % chords.len()];
                c.iter().map(|m| {
                    let f = 440.0 * 2f32.powf((*m as f32 - 69.0) / 12.0);
                    (1..5).map(|h| (TAU * f * h as f32 * t).sin() / (h * h) as f32).sum::<f32>()
                }).sum::<f32>() * 0.11
            };
            kick * 0.55 + hat + chord
        })
        .collect()
}

#[test]
fn hears_tempo_and_key() {
    let mut engine = Engine::new();
    // i - VI - III - VII, then I - IV - V - I.
    let minor = |r: i32| vec![[r, r + 3, r + 7], [r - 4, r, r + 3], [r + 3, r + 7, r + 10], [r - 2, r + 2, r + 5]];
    let major = |r: i32| vec![[r, r + 4, r + 7], [r + 5, r + 9, r + 12], [r + 7, r + 11, r + 14], [r, r + 4, r + 7]];
    for (bpm, chords, key) in [
        (124.0, minor(57), Key::new(9, Mode::Minor)),
        (100.0, minor(61), Key::new(1, Mode::Minor)),
        (128.0, major(60), Key::new(0, Mode::Major)),
        (140.0, major(55), Key::new(7, Mode::Major)),
    ] {
        let f = Temp::new(&format!("groove{bpm}.wav"));
        wav(&f.0, &groove(bpm, 8, &chords), 1);
        let a = engine.analyze(&f.0).unwrap();
        assert_eq!(a.form(), Form::Loop);
        let heard = a.heard_bpm.expect("tempo").value;
        assert!((heard - bpm).abs() < 0.1, "wanted {bpm}, heard {heard}");
        let k = a.heard_key.expect("key").value;
        assert!(k.mixes_with(key), "wanted {key}, heard {k}");
    }
}

#[test]
fn meters_follow_the_standard() {
    // BS.1770: a full-scale 997 Hz sine in one channel reads -3.01 LUFS.
    let sine: Vec<f32> = (0..RATE * 4).map(|i| (TAU * 997.0 * i as f32 / RATE as f32).sin()).collect();
    let f = Temp::new("sine.wav");
    wav(&f.0, &sine, 1);
    let a = Engine::new().analyze(&f.0).unwrap();
    assert!((a.levels.lufs + 3.01).abs() < 0.1, "{}", a.levels.lufs);

    // Quarter-rate sine sampled off its crests: samples peak at -3 dB, the wave at 0.
    let hidden: Vec<f32> = (0..RATE).map(|i| (TAU * 0.25 * i as f32 + TAU / 8.0).sin()).collect();
    wav(&f.0, &hidden, 1);
    let a = Engine::new().analyze(&f.0).unwrap();
    assert!(a.levels.peak_db.abs() < 0.4, "{}", a.levels.peak_db);
}

#[test]
fn a_struck_note_reports_its_root() {
    let note: Vec<f32> = (0..RATE).map(|i| {
        let t = i as f32 / RATE as f32;
        (1..6).map(|h| (TAU * 98.0 * h as f32 * t).sin() / h as f32).sum::<f32>() * 0.4 * (-t * 3.0).exp()
    }).collect();
    let f = Temp::new("note.wav");
    wav(&f.0, &note, 1);
    let a = Engine::new().analyze(&f.0).unwrap();
    assert_eq!(a.form(), Form::OneShot);
    assert_eq!(a.heard_note.expect("root").value, 7);
    assert!(a.heard_bpm.is_none());
    assert!((a.pitch_hz.expect("pitch") - 98.0).abs() < 1.0);
}

#[test]
fn bad_files_are_errors_not_crashes() {
    let mut engine = Engine::new();
    let f = Temp::new("bad.wav");
    std::fs::write(&f.0, b"").unwrap();
    assert!(matches!(engine.analyze(&f.0), Err(Error::Empty)));
    std::fs::write(&f.0, b"this is not audio at all, only text").unwrap();
    assert!(engine.analyze(&f.0).is_err());
    assert!(matches!(engine.analyze(Path::new("/nowhere/at/all.wav")), Err(Error::Io(_))));

    // A recorder that crashed leaves both sizes at zero.
    wav(&f.0, &groove(120.0, 4, &[]), 1);
    let mut crashed = std::fs::read(&f.0).unwrap();
    crashed[4..8].fill(0);
    crashed[40..44].fill(0);
    std::fs::write(&f.0, crashed).unwrap();
    assert!((engine.analyze(&f.0).unwrap().seconds - 8.0).abs() < 0.01);

    // A download that stopped halfway still analyses.
    wav(&f.0, &groove(120.0, 4, &[]), 1);
    let whole = std::fs::read(&f.0).unwrap();
    std::fs::write(&f.0, &whole[..whole.len() / 2]).unwrap();
    assert!(engine.analyze(&f.0).is_ok());
}

#[test]
fn odd_but_valid_audio_is_fine() {
    let mut engine = Engine::new();
    let f = Temp::new("odd.wav");
    for len in [1usize, 2, 17, 500, 3000] {
        for channels in [1u16, 2, 6] {
            wav(&f.0, &vec![0.25; len * channels as usize], channels);
            engine.analyze(&f.0).unwrap_or_else(|e| panic!("{len} frames, {channels} channels: {e}"));
        }
    }
    wav(&f.0, &vec![0.0; RATE as usize * 3], 1);
    let a = engine.analyze(&f.0).unwrap();
    assert!(a.heard_bpm.is_none() && a.heard_key.is_none() && a.heard_note.is_none());
}

#[test]
fn a_padded_format_chunk_reads_the_same() {
    let f = Temp::new("padded.wav");
    wav(&f.0, &groove(120.0, 4, &[]), 1);
    let mut engine = Engine::new();
    let plain = engine.analyze(&f.0).unwrap();
    let mut b = std::fs::read(&f.0).unwrap();
    b[16] = 20;
    b.splice(36..36, [0u8; 4]);
    std::fs::write(&f.0, b).unwrap();
    let padded = engine.analyze(&f.0).unwrap();
    assert_eq!((plain.seconds, plain.levels.lufs, plain.heard_bpm.map(|b| b.value)), (padded.seconds, padded.levels.lufs, padded.heard_bpm.map(|b| b.value)));
}

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = name.to_vec();
    b.extend((body.len() as u32).to_le_bytes());
    b.extend(body);
    b.resize(b.len() + b.len() % 2, 0);
    b
}

/// Append chunks to a WAV and correct its size.
fn append(path: &Path, extra: &[Vec<u8>]) {
    let mut b = std::fs::read(path).unwrap();
    b.extend(extra.concat());
    let size = (b.len() as u32 - 8).to_le_bytes();
    b[4..8].copy_from_slice(&size);
    std::fs::write(path, b).unwrap();
}

#[test]
fn reads_what_is_written_inside() {
    let file = Temp::new("tagged.wav");
    wav(&file.0, &groove(120.0, 4, &[]), 1);
    let frame = |id: &[u8; 4], text: &str| {
        let mut f = id.to_vec();
        f.extend((text.len() as u32 + 1).to_be_bytes());
        f.extend([0, 0, 0]);
        f.extend(text.as_bytes());
        f
    };
    let frames = [frame(b"TPE1", "Someone"), frame(b"TKEY", "8A"), frame(b"TBPM", "119")].concat();
    let mut id3 = b"ID3\x03\x00\x00\x00\x00".to_vec();
    id3.extend([(frames.len() >> 7) as u8, (frames.len() & 127) as u8]);
    id3.extend(frames);
    append(&file.0, &[chunk(b"LIST", &[b"INFO".to_vec(), chunk(b"INAM", b"A title\0")].concat()), chunk(b"id3 ", &id3)]);
    let a = Engine::new().analyze(&file.0).unwrap();
    // The website hands over bytes instead of a path; nothing may come out different.
    let name = file.0.file_name().unwrap().to_str().unwrap();
    let b = Engine::new().analyze_bytes(name, std::fs::read(&file.0).unwrap()).unwrap();
    assert_eq!(serde_json::to_value(&a).unwrap(), serde_json::to_value(&b).unwrap());
    let tags = a.tags.as_ref().unwrap();
    assert_eq!((tags.title.as_deref(), tags.artist.as_deref()), (Some("A title"), Some("Someone")));
    assert_eq!(a.tag_key, Some(Key::new(9, Mode::Minor)));
    assert_eq!(a.tag_bpm, Some(119.0));
}

#[test]
fn a_loop_chunk_counts_only_when_it_fits() {
    for (bpm, want) in [(120.0f32, Some(120.0)), (133.0, None)] {
        let file = Temp::new(&format!("acid{bpm}.wav"));
        wav(&file.0, &groove(120.0, 4, &[]), 1);
        let mut acid = vec![0u8; 12];
        acid.extend(16u32.to_le_bytes());
        acid.extend([4, 0, 4, 0]);
        acid.extend(bpm.to_le_bytes());
        append(&file.0, &[chunk(b"acid", &acid)]);
        assert_eq!(Engine::new().analyze(&file.0).unwrap().tag_bpm, want);
    }
}

#[test]
fn a_guess_stands_in_only_where_nothing_is_clear() {
    let file = Temp::new("guess.wav");
    wav(&file.0, &groove(120.0, 8, &[[57, 60, 64], [53, 57, 60], [55, 59, 62], [57, 60, 64]]), 1);
    let mut a = Engine::new().analyze(&file.0).unwrap();
    assert!(a.key(false).is_some() && a.guess(false).is_none());
    assert_eq!(a.key_ranks[0].value, a.heard_key.unwrap().value);
    a.heard_key = None;
    a.heard_note = None;
    assert!(a.guess(false).unwrap().show(needle_core::Notation::Sharps).ends_with('?'));
    a.fix.keyless = true;
    assert!(a.guess(false).is_none(), "marked as having no key");
    a.fix.key = Some(a.key_ranks[0].value);
    assert!(a.key(false).is_some(), "a key set later wins");
}
