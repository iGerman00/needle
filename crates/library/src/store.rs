use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use needle_core::Analysis;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

const RESULTS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("results");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Record {
    pub version: u32,
    pub size: u64,
    pub modified: u64,
    pub result: Result<Analysis, String>,
}

/// Crash-safe result cache in a single file.
pub struct Store {
    db: Database,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        }
        match Database::create(path) {
            Ok(db) => Ok(Self { db }),
            Err(redb::DatabaseError::DatabaseAlreadyOpen) => Err("another Needle window is using the cache".into()),
            Err(first) => {
                // Only a cache: set a damaged file aside and start again.
                let aside = path.with_extension("damaged");
                std::fs::rename(path, &aside).map_err(|_| format!("could not open the cache: {first}"))?;
                Database::create(path).map(|db| Self { db }).map_err(|e| format!("could not create the cache: {e}"))
            }
        }
    }

    pub fn load(&self) -> HashMap<Vec<u8>, Record> {
        let read = || -> Result<_, redb::Error> {
            let tx = self.db.begin_read()?;
            let table = tx.open_table(RESULTS)?;
            let mut out = HashMap::new();
            for row in table.iter()? {
                let (k, v) = row?;
                // Rows from an older layout fail to parse and are simply redone.
                if let Ok(r) = postcard::from_bytes(v.value()) {
                    out.insert(k.value().to_vec(), r);
                }
            }
            Ok(out)
        };
        read().unwrap_or_default()
    }

    pub fn put(&self, rows: &[(Vec<u8>, Record)]) -> Result<(), redb::Error> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(RESULTS)?;
            for (k, r) in rows {
                if let Ok(bytes) = postcard::to_stdvec(r) {
                    table.insert(k.as_slice(), bytes.as_slice())?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// Batches writes on its own thread; dropping it flushes.
pub(crate) struct Writer {
    tx: Option<Sender<(Vec<u8>, Record)>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Writer {
    pub fn new(store: Arc<Store>) -> Self {
        let (tx, rx) = channel();
        let thread = std::thread::spawn(move || {
            let mut batch = Vec::new();
            loop {
                let got = rx.recv_timeout(Duration::from_millis(1500));
                let closed = matches!(got, Err(RecvTimeoutError::Disconnected));
                let idle = got.is_err();
                batch.extend(got.ok());
                if (idle || batch.len() >= 500) && !batch.is_empty() {
                    let _ = store.put(&batch);
                    batch.clear();
                }
                if closed {
                    return;
                }
            }
        });
        Self { tx: Some(tx), thread: Some(thread) }
    }

    pub fn put(&self, key: Vec<u8>, record: Record) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((key, record));
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
