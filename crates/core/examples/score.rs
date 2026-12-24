//! End-to-end check through the public API: `score reference.txt < paths`.
//! Reference lines are `name|tempo|key`; "-" skips the key.
use needle_core::{Engine, names};
use std::io::BufRead;
use std::path::Path;

fn main() {
    let reference = std::fs::read_to_string(std::env::args().nth(1).expect("reference file")).expect("readable");
    let mut engine = Engine::new();
    let (mut n, mut exact, mut octave, mut kn, mut ke, mut kr) = (0, 0, 0, 0, 0, 0);
    let start = std::time::Instant::now();
    for path in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Some(line) = reference.lines().find(|l| !l.starts_with('#') && path.contains(l.split('|').next().unwrap_or("\0"))) else { continue };
        let f: Vec<&str> = line.split('|').collect();
        let a = match engine.analyze(Path::new(&path)) { Ok(a) => a, Err(e) => { println!("ERR {path}: {e}"); continue } };
        let want: f32 = f[1].parse().expect("tempo");
        let got = a.heard_bpm.map_or(0.0, |b| b.value);
        n += 1;
        let ok = (got / want - 1.0).abs() < 0.015;
        let ok8 = [0.5, 1.0, 2.0].iter().any(|r| (got * r / want - 1.0).abs() < 0.015);
        exact += ok as u32; octave += ok8 as u32;
        let key = a.heard_key.map(|k| k.value);
        let mut mark = "";
        if f[2] != "-" {
            let (r, m) = names::parse_key(f[2]).expect("key");
            let want = needle_core::Key::new(r, m.unwrap_or(needle_core::Mode::Major));
            kn += 1;
            if key == Some(want) { ke += 1 } else { mark = " <key" }
            if key.is_some_and(|k| k.mixes_with(want)) { kr += 1 }
        }
        println!("{:42.42} want {want:6} got {got:7.2} ({:.2}){}  key want {:4} got {:4} ({:.2}){mark}", f[0], a.heard_bpm.map_or(0.0, |b| b.confidence), if ok { "" } else if ok8 { " <oct" } else { " <TEMPO" }, f[2], key.map_or("-".into(), |k| k.to_string()), a.heard_key.map_or(0.0, |k| k.confidence));
    }
    println!("tempo exact {exact}/{n}, octave-tolerant {octave}/{n}; key exact {ke}/{kn}, compatible {kr}/{kn}; {:.0} ms per file", start.elapsed().as_millis() as f32 / n as f32);
}
