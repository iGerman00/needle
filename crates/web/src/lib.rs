//! The engine as a WebAssembly module with three functions, for `docs/check-worker.js`.
//!
//! The page asks for room with [`needle_room`], writes the file name followed by the
//! file into it, and calls [`needle_check`]. The answer is JSON at [`needle_answer`].
//! A panic stops the module; the worker then starts a new one.

use std::cell::RefCell;

use needle_core::{Analysis, Engine, Notation, Source, key::note_name};
use serde_json::{Value, json};

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine::new());
    static ROOM: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static ANSWER: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Room for `len` bytes, or null when the browser will not give that much.
#[unsafe(no_mangle)]
pub extern "C" fn needle_room(len: usize) -> *mut u8 {
    ROOM.with_borrow_mut(|room| {
        *room = Vec::new();
        if room.try_reserve_exact(len).is_err() {
            return std::ptr::null_mut();
        }
        room.resize(len, 0);
        room.as_mut_ptr()
    })
}

/// Analyse what was written into the room, whose first `name` bytes are the file name.
/// Returns the length of the answer.
#[unsafe(no_mangle)]
pub extern "C" fn needle_check(name: usize) -> usize {
    let mut bytes = ROOM.take();
    let name: Vec<u8> = bytes.drain(..name.min(bytes.len())).collect();
    let name = String::from_utf8_lossy(&name);
    let answer = match ENGINE.with_borrow_mut(|e| e.analyze_bytes(&name, bytes)) {
        Ok(a) => describe(&a),
        Err(e) => json!({ "error": e.to_string() }),
    };
    ANSWER.set(answer.to_string());
    ANSWER.with_borrow(String::len)
}

#[unsafe(no_mangle)]
pub extern "C" fn needle_answer() -> *const u8 {
    ANSWER.with_borrow(|a| a.as_ptr())
}

/// The decisions as the app shows them, with labels in names and tags trusted.
fn describe(a: &Analysis) -> Value {
    let from = |s: Source| match s {
        Source::Audio => "audio",
        Source::Name => "name",
        Source::Tag => "tag",
        Source::You => "you",
    };
    let (bpm, key, note, guess) = (a.bpm(true), a.key(true), a.note(true), a.guess(true));
    let (kind, sure) = a.kind(true);
    // The app offers a guess only when asked. Here it is shown at once, so not for drums.
    let guess = guess.filter(|_| !kind.is_drum());
    let tags = a.tags.as_deref();
    json!({
        "seconds": a.seconds,
        "form": a.form().label(),
        "kind": kind.label(),
        "sure": sure,
        "bpm": bpm.map(|b| b.0),
        "bpmFrom": bpm.map(|b| from(b.1)),
        "key": key.map(|k| k.0.show(Notation::Sharps)).or(note.map(|n| note_name(n.0, Notation::Sharps).to_string())),
        "keyFrom": key.map(|k| k.1).or(note.map(|n| n.1)).map(from),
        "camelot": key.map(|k| k.0.show(Notation::Camelot)),
        "note": note.is_some() && key.is_none(),
        "guess": guess.map(|g| g.show(Notation::Sharps)),
        "guessCamelot": guess.and_then(|g| g.key()).map(|k| k.show(Notation::Camelot)),
        "lufs": a.levels.lufs,
        "peak": a.levels.peak_db,
        "energy": a.character.energy,
        "dance": a.character.dance,
        "bright": a.character.bright,
        "mood": a.character.mood,
        "title": tags.and_then(|t| t.title.as_deref()),
        "artist": tags.and_then(|t| t.artist.as_deref()),
        "thumb": a.thumb,
    })
}
