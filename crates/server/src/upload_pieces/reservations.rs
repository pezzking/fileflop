//! Per-person accounting. The parts on disk remain authoritative across restarts.
//! Only the quota check and reservation are serialized, never reading a request body.
use super::*;
use std::sync::LazyLock;

struct Part {
    root: String,
    bytes: u64,
    owner: Option<Arc<()>>,
}

#[derive(Default)]
struct Book {
    loaded: bool,
    parts: HashMap<String, Part>,
}

type Shared = Arc<Mutex<Book>>;
static BOOKS: LazyLock<Mutex<HashMap<PathBuf, Shared>>> = LazyLock::new(Default::default);

fn book(dir: &Path) -> Shared {
    BOOKS.lock().unwrap_or_else(|e| e.into_inner()).entry(dir.to_owned()).or_default().clone()
}

impl Book {
    fn load(&mut self, dir: &Path, notes: &[(String, Note)]) {
        self.parts.retain(|_, part| part.owner.is_some());
        for (id, note) in notes {
            if let Some(bytes) = have_of(dir, id) {
                self.parts.entry(id.clone()).or_insert_with(|| Part { root: note.root.clone(), bytes, owner: None });
            }
        }
        self.loaded = true;
    }

    fn others(&self, root: &str, except: &str) -> u64 {
        self.parts.iter().filter(|(id, p)| id.as_str() != except && p.root == root)
            .fold(0u64, |sum, (_, p)| sum.saturating_add(p.bytes))
    }
}

pub(super) fn starting(dir: &Path) -> Vec<(String, Note)> {
    let shared = book(dir);
    let mut b = shared.lock().unwrap_or_else(|e| e.into_inner());
    let notes = all_of(dir);
    b.load(dir, &notes);
    notes
}

pub(super) fn held_for(dir: &Path, root: &str, except: &str) -> u64 {
    let shared = book(dir);
    let mut b = shared.lock().unwrap_or_else(|e| e.into_inner());
    if !b.loaded {
        b.load(dir, &all_of(dir));
    }
    b.others(root, except)
}

pub(super) struct Piece<'a> {
    book: Shared,
    dir: &'a Path,
    id: &'a str,
    owner: Arc<()>,
}

pub(super) fn reserve<'a>(dir: &'a Path, root: &str, id: &'a str, bytes: u64, turn: &Turn,
    check: impl FnOnce(u64) -> Result<(), Answer>) -> Result<Piece<'a>, Answer> {
    let shared = book(dir);
    let mut b = shared.lock().unwrap_or_else(|e| e.into_inner());
    if !b.loaded {
        b.load(dir, &all_of(dir));
    }
    check(b.others(root, id))?;
    let owner = Arc::new(());
    if !turn.while_mine(|| {
        b.parts.insert(id.into(), Part { root: root.into(), bytes, owner: Some(owner.clone()) });
    }) {
        return Err(gone());
    }
    drop(b);
    Ok(Piece { book: shared, dir, id, owner })
}

impl Drop for Piece<'_> {
    fn drop(&mut self) {
        let mut b = self.book.lock().unwrap_or_else(|e| e.into_inner());
        let Some(p) = b.parts.get_mut(self.id) else { return };
        // A stalled connection must not shrink a newer piece's reservation.
        if p.owner.as_ref().is_some_and(|o| Arc::ptr_eq(o, &self.owner)) {
            p.owner = None;
            if let Some(bytes) = have_of(self.dir, self.id) {
                p.bytes = bytes;
            } else {
                b.loaded = false;
            }
        }
    }
}

pub(super) fn removed(dir: &Path, id: &str) {
    book(dir).lock().unwrap_or_else(|e| e.into_inner()).parts.remove(id);
}

// Reconcile idle books lazily after each cleanup pass.
pub(super) fn expire() {
    BOOKS.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, b| Arc::strong_count(b) > 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservations_include_concurrent_pieces_and_recover_partial_writes() {
        let dir = std::env::temp_dir().join(format!("fileflop-parts-{}", new_id()));
        std::fs::create_dir(&dir).unwrap();
        let id = new_id();
        let other = new_id();
        let note = Note { root: "home".into(), ..Default::default() };
        for name in [&id, &other] {
            std::fs::write(dir.join(name), b"abc").unwrap();
            crate::store::write_own_json(&note_path(&dir, name), &note).unwrap();
        }
        let turn = Turn::take(&id, false).map_err(|e| e.status_code()).unwrap();
        let piece = reserve(&dir, "home", &id, 12, &turn, |others| {
            assert_eq!(others, 3);
            Ok(())
        }).map_err(|e| e.status_code()).unwrap();
        assert_eq!(held_for(&dir, "home", &other), 12);
        assert_eq!(held_for(&dir, "different", ""), 0);
        let second = Turn::take(&other, false).map_err(|e| e.status_code()).unwrap();
        assert!(reserve(&dir, "home", &other, 8, &second, |held| {
            assert_eq!(held, 12);
            Err(gone())
        }).is_err());
        std::fs::write(dir.join(&id), b"abcdef").unwrap();
        drop(piece);
        assert_eq!(held_for(&dir, "home", ""), 9);
        remove(&dir, &id);
        assert_eq!(held_for(&dir, "home", ""), 3);
        expire();
        assert_eq!(held_for(&dir, "home", ""), 3);
        remove(&dir, &other);
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn performance_upload_accounting() {
        let dir = std::env::temp_dir().join(format!("fileflop-measure-{}", new_id()));
        std::fs::create_dir(&dir).unwrap();
        for _ in 0..MOST_EACH {
            let id = new_id();
            std::fs::write(dir.join(&id), b"abc").unwrap();
            crate::store::write_own_json(&note_path(&dir, &id), &Note { root: "home".into(), ..Default::default() }).unwrap();
        }
        let notes = starting(&dir);
        let expected = 3 * (MOST_EACH - 1) as u64;
        let id = &notes[0].0;
        let start = Instant::now();
        for _ in 0..100 {
            let total: u64 = all_of(&dir).iter().filter(|(i, n)| i != id && n.root == "home").filter_map(|(i, _)| have_of(&dir, i)).sum();
            assert_eq!(total, expected);
        }
        let scan = start.elapsed();
        // Keep this book live if another test runs the hourly sweep concurrently.
        let shared = book(&dir);
        let start = Instant::now();
        for _ in 0..100 {
            assert_eq!(held_for(&dir, "home", id), expected);
        }
        let cached = start.elapsed();
        eprintln!("100 quota lookups, {MOST_EACH} parts: disk {scan:?}, cached {cached:?}");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(held_for(&dir, "home", id), expected, "warm checks use the book even with the directory gone");
        drop(shared);
        expire();
        assert!(cached < scan + Duration::from_millis(100));
    }
}
