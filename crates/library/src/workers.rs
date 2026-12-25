use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};

use needle_core::Engine;

use crate::{Entry, Event, Wake};

pub struct Job {
    id: usize,
    path: PathBuf,
    size: u64,
    modified: u64,
}

impl Job {
    pub fn new(id: usize, e: &Entry) -> Self {
        Self { id, path: e.path.clone(), size: e.size, modified: e.modified }
    }
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    paused: bool,
    /// A preview is loading; the disk is its own for a moment.
    held: bool,
    threads: usize,
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    bell: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Pool {
    shared: Arc<Shared>,
    spawned: usize,
    tx: Sender<Event>,
    wake: Wake,
}

impl Pool {
    pub fn new(threads: usize, tx: Sender<Event>, wake: Wake) -> Self {
        return_big_buffers();
        let mut pool = Self { shared: Arc::new(Shared { queue: Mutex::default(), bell: Condvar::new() }), spawned: 0, tx, wake };
        pool.set_threads(threads);
        pool
    }

    pub fn set_threads(&mut self, n: usize) {
        let n = n.clamp(1, 64);
        self.shared.lock().threads = n;
        while self.spawned < n {
            let (me, shared, tx, wake) = (self.spawned, self.shared.clone(), self.tx.clone(), self.wake.clone());
            let spawned = std::thread::Builder::new().name(format!("analysis-{me}")).spawn(move || work(me, &shared, &tx, &wake));
            if spawned.is_err() {
                break;
            }
            self.spawned += 1;
        }
        self.shared.bell.notify_all();
    }

    pub fn push(&self, jobs: Vec<Job>) {
        self.shared.lock().jobs.extend(jobs);
        self.shared.bell.notify_all();
    }

    pub fn clear(&self) {
        self.shared.lock().jobs.clear();
    }

    pub fn prioritise(&self, id: usize) {
        let mut q = self.shared.lock();
        if let Some(i) = q.jobs.iter().position(|j| j.id == id)
            && let Some(j) = q.jobs.remove(i)
        {
            q.jobs.push_front(j);
        }
    }

    pub fn hold(&self, held: bool) {
        self.shared.lock().held = held;
        self.shared.bell.notify_all();
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.lock().paused = paused;
        self.shared.bell.notify_all();
    }
}

/// glibc learns to keep freed multi-megabyte buffers for reuse, once per thread.
/// A fixed threshold hands decoded songs straight back to the system instead.
fn return_big_buffers() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only sets allocator tunables and is safe to call at any time.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 1024 * 1024);
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.bell.notify_all();
    }
}

/// Reads from this thread wait behind everyone else's.
fn yield_disk() {
    #[cfg(target_os = "linux")]
    // SAFETY: ioprio_set takes three integers; 1, 0 means the calling thread.
    unsafe {
        const BEST_EFFORT_LAST: libc::c_long = (2 << 13) | 7;
        libc::syscall(libc::SYS_ioprio_set, 1 as libc::c_long, 0 as libc::c_long, BEST_EFFORT_LAST);
    }
}

fn work(me: usize, shared: &Shared, tx: &Sender<Event>, wake: &Wake) {
    // A DAW running next door always gets the CPU first.
    let _ = thread_priority::set_current_thread_priority(thread_priority::ThreadPriority::Min);
    yield_disk();
    let mut engine = Engine::new();
    loop {
        let job = {
            let mut q = shared.lock();
            loop {
                if q.closed {
                    return;
                }
                if !q.paused && !q.held && me < q.threads && let Some(j) = q.jobs.pop_front() {
                    break j;
                }
                q = shared.bell.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        // One hostile file must not take the app down.
        let result = catch_unwind(AssertUnwindSafe(|| engine.analyze(&job.path)));
        let result = match result {
            Ok(Ok(a)) => Ok(Box::new(a)),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => {
                engine = Engine::new();
                Err("the decoder gave up on this file".into())
            }
        };
        if tx.send(Event::Done { id: job.id, path: job.path, size: job.size, modified: job.modified, result }).is_err() {
            return;
        }
        wake();
    }
}
