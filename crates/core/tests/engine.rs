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
