//! Writes raw measurements for the files listed on stdin, one JSON line each.
//! `dump <threads> < list.txt > out.ndjson`

use needle_core::Engine;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let threads: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(4);
    let files: Vec<String> = std::io::stdin().lock().lines().map_while(Result::ok).collect();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(std::io::BufWriter::new(std::io::stdout()));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut engine = Engine::new();
                while let Some(f) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let path = Path::new(f);
                    let line = match engine.measure(path) {
                        Ok(e) => {
                            let h = needle_core::NameHint::from_path(path);
                            let round = |v: &[f32]| v.iter().map(|x| (x * 1e4).round() / 1e4).collect::<Vec<f32>>();
                            serde_json::json!({
                                "path": f, "sec": e.seconds, "bpm": h.bpm, "root": h.root,
                                "mode": h.mode.map(|m| m as u8),
                                "tag_bpm": e.stream.tags.bpm, "genre": e.stream.tags.genre,
                                "chroma": e.tonal.chroma.iter().flatten().map(|x| (x * 1e4).round() / 1e4).collect::<Vec<f32>>(),
                                "tonalness": e.tonal.tonalness, "f0": e.tonal.f0, "voiced": e.tonal.voiced,
                                "cand": e.rhythm.candidates.iter().map(|c| (c.bpm, round(&c.features))).collect::<Vec<_>>(),
                                "timbre": round(&e.timbre),
                            })
                        }
                        Err(e) => serde_json::json!({ "path": f, "error": e.to_string() }),
                    };
                    let _ = writeln!(out.lock().expect("writer"), "{line}");
                }
            });
        }
    });
}
