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
