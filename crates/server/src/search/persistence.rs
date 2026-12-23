//! Saving and restoring the search index.
use super::*;

impl Search {
    /// Reads `files.json` once.
    pub(super) fn load(&self) {
        let mut ix = self.index.lock().unwrap();
        if ix.loaded {
            return;
        }
        ix.loaded = true;
        let Some(d) = &self.dir else { return };
        // (The list and the kept words are sealed when the server has a key; what can't be opened is read again.)
        let table: Table = crate::sealed::own_read(&d.join("files.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        ix.next_stored = table.next;
        ix.roots = table.roots;
        ix.before = table.docs.into_iter().map(|d| (d.path.clone(), d)).collect();
    }

    pub(super) fn save(&self) {
        let Some(d) = &self.dir else { return };
        let _timer;
        let table = {
            let mut ix = self.index.lock().unwrap();
            if !ix.changed {
                return;
            }
            _timer = crate::performance::SAVE.time();
            ix.changed = false;
            Table { next: ix.next_stored, roots: ix.roots.clone(), docs: ix.docs.iter().flatten().chain(ix.before.values()).cloned().collect() }
        };
        // Only the index thread saves. Leave any changes made since the snapshot pending, too.
        let write = || -> std::io::Result<()> {
            let text = serde_json::to_vec(&table).map_err(std::io::Error::other)?;
            drop(table);
            make_private_dir(d)?;
            write_private(&d.join("files.json"), &text)
        };
        if let Err(error) = write() {
            crate::performance::SAVE_ERRORS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.index.lock().unwrap().changed = true;
            eprintln!("Could not save the search index, will retry on the next pass: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Prototype one immutable batch of replacements. Production still uses atomic snapshots.
    #[test]
    fn performance_index_checkpoint() {
        let dir = std::env::temp_dir().join(format!("fileflop-checkpoint-{}", crate::share::new_token()));
        make_private_dir(&dir).unwrap();
        let docs = (0..10_000).map(|i| Doc {
            path: format!("/example/notes/{i}.txt").into(), size: 1024, modified: 100,
            dev: 1, ino: i, how: How::Read, stored: None, bytes: 1024,
        }).collect();
        let mut table = Table { docs, ..Table::default() };
        let base = serde_json::to_vec(&table).unwrap();
        for d in &mut table.docs[..100] {
            d.modified += 1;
        }
        let start = Instant::now();
        let snapshot = serde_json::to_vec(&table).unwrap();
        write_private(&dir.join("files.json"), &snapshot).unwrap();
        let full = start.elapsed();
        let start = Instant::now();
        let delta = serde_json::to_vec(&table.docs[..100]).unwrap();
        write_private(&dir.join("batch.json"), &delta).unwrap();
        let incremental = start.elapsed();
        let mut restored: Table = serde_json::from_slice(&base).unwrap();
        let changes: Vec<Doc> = serde_json::from_slice(&crate::sealed::own_read(&dir.join("batch.json")).unwrap()).unwrap();
        let mut by_path: HashMap<_, _> = changes.into_iter().map(|d| (d.path.clone(), d)).collect();
        for doc in &mut restored.docs {
            if let Some(new) = by_path.remove(&doc.path) {
                *doc = new;
            }
        }
        assert_eq!(serde_json::to_vec(&restored).unwrap(), snapshot);
        eprintln!("10k docs, 100 replacements: snapshot {} bytes {full:?}, batch {} bytes {incremental:?}", snapshot.len(), delta.len());
        std::fs::remove_dir_all(dir).unwrap();
        assert!(delta.len() * 50 < snapshot.len());
        assert!(full < Duration::from_secs(5));
    }
}
