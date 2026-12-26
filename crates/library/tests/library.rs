use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use needle_library::{Library, Status};

fn tone(path: &Path, hz: f32) {
    let data: Vec<u8> = (0..22_050).flat_map(|i| (((i as f32 * hz * std::f32::consts::TAU / 44_100.0).sin() * 9000.0) as i16).to_le_bytes()).collect();
    let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0data".to_vec();
    b.extend((data.len() as u32).to_le_bytes());
    b.extend(data);
    std::fs::write(path, b).unwrap();
}

fn settle(lib: &mut Library) {
    let start = Instant::now();
    while lib.busy() {
        assert!(start.elapsed() < Duration::from_secs(30), "never finished");
        lib.poll();
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn open(cache: &Path) -> Library {
    Library::open(cache, 2, Arc::new(|| {}))
}

#[test]
fn results_survive_a_restart_and_follow_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (sounds, cache) = (dir.path().join("sounds"), dir.path().join("cache.redb"));
    std::fs::create_dir_all(sounds.join("__MACOSX")).unwrap();
    tone(&sounds.join("a.wav"), 220.0);
    tone(&sounds.join("b.wav"), 330.0);
    tone(&sounds.join("._a.wav"), 220.0);
    tone(&sounds.join("__MACOSX/c.wav"), 220.0);
    std::fs::write(sounds.join("broken.wav"), b"nope").unwrap();
    std::fs::write(sounds.join("notes.txt"), b"hi").unwrap();

    let mut lib = open(&cache);
    let root = lib.add(&sounds);
    settle(&mut lib);
    assert_eq!(lib.entries.len(), 3);
    assert_eq!(lib.entries.iter().filter(|e| e.status.ready().is_some()).count(), 2);
    assert!(lib.entries.iter().any(|e| matches!(e.status, Status::Failed(_))));

    // Scanning again adds nothing; removing a folder leaves the files alone.
    lib.rescan(root);
    settle(&mut lib);
    assert_eq!(lib.entries.len(), 3);
    lib.remove_root(root);
    assert!(lib.entries.is_empty() && sounds.join("a.wav").exists());
    drop(lib);

    // Paused workers prove the second run is served from the cache.
    let before = std::fs::metadata(sounds.join("b.wav")).unwrap().len();
    std::fs::write(sounds.join("b.wav"), vec![0u8; before as usize + 10]).unwrap();
    let mut lib = open(&cache);
    lib.set_paused(true);
    lib.add(&sounds);
    let start = Instant::now();
    while lib.entries.len() < 3 && start.elapsed() < Duration::from_secs(10) {
        lib.poll();
        std::thread::sleep(Duration::from_millis(3));
    }
    let status = |n: &str| lib.entries.iter().find(|e| e.name == n).unwrap().status.clone();
    assert!(status("a.wav").ready().is_some());
    assert!(matches!(status("b.wav"), Status::Waiting), "an edited file is analysed again");
}

#[test]
fn a_damaged_cache_is_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache.redb");
    std::fs::write(&cache, vec![7u8; 9000]).unwrap();
    let mut lib = open(&cache);
    assert!(lib.cache_error.is_none());
    tone(&dir.path().join("a.wav"), 220.0);
    lib.add(&dir.path().join("a.wav"));
    settle(&mut lib);
    assert!(lib.entries[0].status.ready().is_some());
    assert!(dir.path().join("cache.damaged").exists());
}

#[test]
fn corrections_outlive_the_cache_and_a_move() {
    use needle_core::{Fix, Key, Kind, Mode, Source};
    let dir = tempfile::tempdir().unwrap();
    let (sounds, fixes) = (dir.path().join("sounds"), dir.path().join("corrections.json"));
    std::fs::create_dir_all(sounds.join("new")).unwrap();
    tone(&sounds.join("a.wav"), 220.0);
    let first = |cache: &str| {
        let mut lib = open(&dir.path().join(cache));
        lib.keep_fixes_in(&fixes);
        lib.add(&sounds);
        settle(&mut lib);
        lib
    };
    let mut lib = first("one.redb");
    let key = Key::new(6, Mode::Minor);
    lib.fix(&[0], |a| Fix { key: Some(key), kind: Some(Kind::Kick), ..a.fix }).unwrap();
    lib.redo(&[0]);
    settle(&mut lib);
    let a = lib.entries[0].status.ready().unwrap();
    assert_eq!(a.key(true), Some((key, Source::You)), "a drum still shows a key set by hand");
    drop(lib);

    std::fs::rename(sounds.join("a.wav"), sounds.join("new/a.wav")).unwrap();
    let mut lib = first("two.redb");
    assert_eq!(lib.entries[0].status.ready().unwrap().kind(false).0, Kind::Kick);
    lib.fix(&[0], |_| Fix::default()).unwrap();
    assert_ne!(lib.entries[0].status.ready().unwrap().key(true).map(|k| k.1), Some(Source::You));
}

#[test]
fn renamed_sounds_keep_everything() {
    use needle_core::{Fix, Key, Mode, Source};
    let dir = tempfile::tempdir().unwrap();
    let (sounds, fixes, cache) = (dir.path().join("sounds"), dir.path().join("corrections.json"), dir.path().join("cache.redb"));
    std::fs::create_dir_all(&sounds).unwrap();
    for (i, n) in ["a.wav", "b.wav", "c.wav"].iter().enumerate() {
        tone(&sounds.join(n), 220.0 + 110.0 * i as f32);
    }
    let alone = dir.path().join("alone.wav");
    tone(&alone, 500.0);
    let mut lib = open(&cache);
    lib.keep_fixes_in(&fixes);
    let root = lib.add(&sounds);
    let single = lib.add(&alone);
    while lib.entries.len() < 4 {
        lib.poll();
    }
    // Renamed while still being analysed: every answer must reach the right sound.
    let (b, b2) = (sounds.join("b.wav"), sounds.join("lead F#m 128bpm.wav"));
    let (done, failed) = needle_library::rename::rename(&[(b.clone(), b2.clone()), (alone.clone(), dir.path().join("solo.wav"))]);
    assert!(failed.is_empty());
    lib.follow(&done).unwrap();
    lib.rescan(root);
    settle(&mut lib);
    assert_eq!(lib.entries.len(), 4);
    assert_eq!(lib.find(&b), None);
    let i = lib.find(&b2).unwrap();
    assert!((lib.entries[i].status.ready().unwrap().pitch_hz.unwrap() - 330.0).abs() < 3.0);
    assert_eq!(lib.roots[single].as_ref().unwrap().path, dir.path().join("solo.wav"));

    // And afterwards, with a correction, there and back.
    let key = Key::new(1, Mode::Minor);
    lib.fix(&[i], |a| Fix { key: Some(key), ..a.fix }).unwrap();
    let (done, _) = needle_library::rename::rename(&[(b2.clone(), b.clone())]);
    lib.follow(&done).unwrap();
    assert_eq!(lib.entries[i].name, "b.wav");
    let a = lib.entries[i].status.ready().unwrap();
    assert_eq!((a.hint.bpm, a.key(true)), (None, Some((key, Source::You))));
    assert_eq!(lib.fix_count(), 1);
    drop(lib);

    let mut lib = open(&cache);
    lib.keep_fixes_in(&fixes);
    lib.set_paused(true);
    lib.add(&sounds);
    settle(&mut lib);
    let i = lib.find(&b).unwrap();
    assert_eq!(lib.entries[i].status.ready().unwrap().key(true), Some((key, Source::You)), "known without another analysis");
}

#[test]
fn checked_sounds_leave_no_trace_until_kept() {
    use needle_core::{Fix, Key, Mode, Source};
    let dir = tempfile::tempdir().unwrap();
    let (sounds, fixes, cache) = (dir.path().join("sounds"), dir.path().join("corrections.json"), dir.path().join("cache.redb"));
    std::fs::create_dir_all(&sounds).unwrap();
    tone(&sounds.join("a.wav"), 220.0);
    let mut lib = open(&cache);
    lib.keep_fixes_in(&fixes);
    settle(&mut lib);

    let mut check = Library::unsaved(1, Arc::new(|| {}));
    check.borrow_fixes(&lib);
    check.add(&sounds.join("a.wav"));
    settle(&mut check);
    let key = Key::new(6, Mode::Minor);
    check.fix(&[0], |a| Fix { key: Some(key), ..a.fix }).unwrap();
    assert!(!fixes.exists() && lib.entries.is_empty() && lib.fix_count() == 0);

    // Kept with its correction, and without being analysed again.
    lib.learn(&check, &[0]).unwrap();
    lib.set_paused(true);
    lib.add(&sounds.join("a.wav"));
    settle(&mut lib);
    assert_eq!(lib.entries[0].status.ready().unwrap().key(true), Some((key, Source::You)));
    drop(lib);
    let mut lib = open(&cache);
    lib.keep_fixes_in(&fixes);
    lib.set_paused(true);
    lib.add(&sounds.join("a.wav"));
    settle(&mut lib);
    assert_eq!(lib.entries[0].status.ready().unwrap().key(true), Some((key, Source::You)));
}

#[test]
fn removed_sounds_stay_out_until_brought_back() {
    let dir = tempfile::tempdir().unwrap();
    let (sounds, removed, cache) = (dir.path().join("sounds"), dir.path().join("removed.json"), dir.path().join("cache.redb"));
    std::fs::create_dir_all(&sounds).unwrap();
    for (i, n) in ["a.wav", "b.wav", "c.wav"].iter().enumerate() {
        tone(&sounds.join(n), 220.0 + 110.0 * i as f32);
    }
    let alone = dir.path().join("alone.wav");
    tone(&alone, 500.0);
    let names = |lib: &Library| {
        let mut n: Vec<String> = lib.entries.iter().map(|e| e.name.clone()).collect();
        n.sort();
        n.join(" ")
    };
    let mut lib = open(&cache);
    lib.keep_removed_in(&removed);
    let root = lib.add(&sounds);
    lib.add(&alone);
    // Removed while still being analysed: every answer must reach the right sound.
    while lib.entries.len() < 4 {
        lib.poll();
    }
    let ids = [lib.find(&sounds.join("a.wav")).unwrap(), lib.find(&alone).unwrap()];
    lib.remove(&ids).unwrap();
    settle(&mut lib);
    assert_eq!(names(&lib), "b.wav c.wav");
    for e in &lib.entries {
        let hz = e.status.ready().unwrap().pitch_hz.unwrap();
        assert!((hz - if e.name == "b.wav" { 330.0 } else { 440.0 }).abs() < 3.0, "{} at {hz}", e.name);
    }
    assert_eq!(lib.roots.iter().flatten().count(), 1, "a file added on its own leaves with its root");
    assert_eq!(lib.roots[root].as_ref().unwrap().files, 2);
    assert!(sounds.join("a.wav").exists() && alone.exists());
    lib.rescan(root);
    settle(&mut lib);
    assert_eq!(names(&lib), "b.wav c.wav");
    drop(lib);

    let mut lib = open(&cache);
    lib.keep_removed_in(&removed);
    let root = lib.add(&sounds);
    settle(&mut lib);
    assert_eq!(names(&lib), "b.wav c.wav");
    assert_eq!(lib.removed_from(&sounds), 1);
    assert_eq!(lib.bring_back(&sounds).unwrap(), 1);
    lib.rescan(root);
    settle(&mut lib);
    assert_eq!(names(&lib), "a.wav b.wav c.wav");

    // A folder taken out and added again starts afresh, from results already known.
    lib.remove(&[0]).unwrap();
    lib.remove_root(root);
    lib.set_paused(true);
    lib.add(&sounds);
    settle(&mut lib);
    assert_eq!(names(&lib), "a.wav b.wav c.wav");
}
