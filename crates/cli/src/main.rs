use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::channel;

use needle_core::{Analysis, Notation, key::note_name};
use needle_library::{Library, export};

const HELP: &str = "\
Usage: needle-cli [options] <file or folder>...

  --csv, --json     Machine-readable output (JSON is one object per line)
  --audio-only      Ignore tempo and key written in file names and tags
  --guess           Show the nearest key, as Am?, where none is clear
  --notation <n>    sharps, flats, camelot or open
  --threads <n>     Worker threads (default: half the cores)
  --cache <file>    Reuse results between runs
  -h, --help        This text
  -V, --version     Version
";

enum Format {
    Table,
    Csv,
    Json,
}

fn main() -> ExitCode {
    match run() {
        Ok(failures) if failures > 0 => ExitCode::from(2),
        Ok(_) => ExitCode::SUCCESS,
        // The reader went away, as in `needle-cli ... | head`.
        Err(e) if e.contains("Broken pipe") => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("needle-cli: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<usize, String> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let (mut format, mut trust, mut notation, mut cache) = (Format::Table, true, Notation::Sharps, None);
    let mut guess = false;
    let mut threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2));
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.to_str() {
            Some("-h" | "--help") => {
                print!("{HELP}");
                return Ok(0);
            }
            Some("-V" | "--version") => {
                println!("needle-cli {}", env!("CARGO_PKG_VERSION"));
                return Ok(0);
            }
            Some("--csv") => format = Format::Csv,
            Some("--json") => format = Format::Json,
            Some("--audio-only") => trust = false,
            Some("--guess") => guess = true,
            Some("--cache") => cache = Some(PathBuf::from(value("--cache")?)),
            Some("--threads") => {
                threads = value("--threads")?.to_str().and_then(|v| v.parse().ok()).ok_or("--threads needs a number")?
            }
            Some("--notation") => {
                notation = match value("--notation")?.to_str() {
                    Some("sharps") => Notation::Sharps,
                    Some("flats") => Notation::Flats,
                    Some("camelot") => Notation::Camelot,
                    Some("open") => Notation::OpenKey,
                    _ => return Err("--notation is sharps, flats, camelot or open".into()),
                }
            }
            Some(o) if o.starts_with('-') => return Err(format!("unknown option {o} (try --help)")),
            _ => paths.push(arg.into()),
        }
    }
    if paths.is_empty() {
        return Err("name a file or folder (try --help)".into());
    }
    if let Some(p) = paths.iter().find(|p| !p.exists()) {
        return Err(format!("{} does not exist", p.display()));
    }

    let throwaway = cache.is_none().then(|| std::env::temp_dir().join(format!("needle-cli-{}.redb", std::process::id())));
    let file = cache.or(throwaway.clone()).expect("one of the two is set");
    let (tx, rx) = channel();
    let mut lib = Library::open(&file, threads, std::sync::Arc::new(move || { let _ = tx.send(()); }));
    if let Some(e) = &lib.cache_error {
        eprintln!("needle-cli: {e}; continuing without it");
    }
    for p in &paths {
        lib.add(p);
    }
    while lib.busy() {
        // The timeout only guards against a wake-up lost between poll and wait.
        let _ = rx.recv_timeout(std::time::Duration::from_millis(200));
        while rx.try_recv().is_ok() {}
        lib.poll();
    }

    let mut out = BufWriter::new(std::io::stdout().lock());
    let err = |e: std::io::Error| e.to_string();
    let ready = || lib.entries.iter().filter_map(|e| Some((e.path.as_path(), e.status.ready()?)));
    match format {
        Format::Csv => export::csv(&mut out, ready(), trust, notation).map_err(err)?,
        Format::Json => export::json(&mut out, ready(), trust).map_err(err)?,
        Format::Table => {
            for e in &lib.entries {
                if let Some(a) = e.status.ready() {
                    writeln!(out, "{}", row(&e.name, a, trust, guess, notation)).map_err(err)?;
                }
            }
        }
    }
    out.flush().map_err(err)?;
    let mut failures = 0;
    for e in &lib.entries {
        if let needle_library::Status::Failed(why) = &e.status {
            failures += 1;
            eprintln!("{}: {why}", e.path.display());
        }
    }
    drop(lib);
    if let Some(f) = throwaway {
        let _ = std::fs::remove_file(f);
    }
    Ok(failures)
}

fn row(name: &str, a: &Analysis, trust: bool, guess: bool, notation: Notation) -> String {
    let bpm = a.bpm(trust).map_or("-".into(), |b| format!("{}", b.0));
    let key = a.key(trust).map(|k| k.0.show(notation)).or(a.note(trust).map(|n| note_name(n.0, notation).into()));
    let key = key.or(a.guess(trust).filter(|_| guess).map(|g| g.show(notation))).unwrap_or("-".into());
    format!("{bpm:>6}  {key:<5}  {:<8}  {:<10}  {:>6.1} LUFS  {:>7.2}s  {name}", a.form().label(), a.kind(trust).0.label(), a.levels.lufs, a.seconds)
}
