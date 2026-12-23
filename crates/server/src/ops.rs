//! What can be done to files: copy, move, rename, trash and restore, zip and unzip.

use crate::model::{self, OWN_DIR};
use crate::store::{Meta, TrashItem};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Is there anything at all at `path`? A link counts, even one that leads nowhere (so nothing is ever
/// written through it).
/// Where sealed files are known (sealed.rs), a name is also taken by the other kind of it: "a.txt" by
/// "a.txt.ffenc" and the other way round, so the same shown name is never there twice.
pub fn taken(path: &Path) -> bool {
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    there(path) || (model::sealing_of(path).is_some() && model::sealed_twin(path).is_some_and(|t| there(&t)))
}

/// A name that isn't taken in `dir`: "Report.pdf", then "Report (2).pdf", "Report (3).pdf"...
/// A sealed file's name keeps its ending: "Report.pdf.ffenc", then "Report (2).pdf.ffenc".
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    if model::is_sealed_name(&first) {
        let free = free_path(dir, &model::shown_name(&first));
        return free.with_file_name(format!("{}{}", free.file_name().unwrap_or_default().to_string_lossy(), model::SEALED_ENDING));
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.to_string());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 2.. {
        let candidate = dir.join(format!("{stem} ({n}){ext}"));
        if !taken(&candidate) {
            return candidate;
        }
    }
    first
}

/// A free name in `dir` (see `free_path`), made there at once, an empty file or folder, so that nothing
/// else takes it meanwhile: what is put there then replaces only that.
pub fn claim_free(dir: &Path, name: &str, folder: bool) -> Result<PathBuf, String> {
    for _ in 0..1000 {
        let path = free_path(dir, name);
        let made = if folder { std::fs::create_dir(&path) } else { std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map(|_| ()) };
        match made {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(err(e)),
        }
    }
    Err("No free name was found here.".into())
}

/// As `claim_free`, for a file written where it stays (`sealed::target`: with the ending where files are
/// encrypted).
pub fn claim_target(dir: &Path, name: &str) -> Result<PathBuf, String> {
    for _ in 0..1000 {
        let path = crate::sealed::target(&free_path(dir, name))?;
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(err(e)),
        }
    }
    Err("No free name was found here.".into())
}

/// Puts the file `tmp` at `to`, never over anything that is there, also not over a file that came after
/// the name was chosen. False: the name is taken (and `tmp` stays). True: it is there, and `tmp` is gone.
/// First as a second name of the same file, which fails when the name is taken; on a disk without second
/// names, see `place_new_unlinked`.
pub fn place_new(tmp: &Path, to: &Path) -> Result<bool, String> {
    match std::fs::hard_link(tmp, to) {
        Ok(()) => {
            let _ = std::fs::remove_file(tmp);
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(_) => place_new_unlinked(tmp, to),
    }
}

// Copy across volumes under a reserved, invisible name. Publish only a
// complete file, with an exclusive rename where links aren't available.
pub(crate) fn place_new_unlinked(tmp: &Path, to: &Path) -> Result<bool, String> {
    let beside = to.with_file_name(format!("{}{}", model::SAVING_PREFIX, crate::share::new_token()));
    let mut input = std::fs::File::open(tmp).map_err(err)?;
    let mut out = std::fs::File::create_new(&beside).map_err(err)?;
    let result = (|| -> std::io::Result<()> {
        let expected = input.metadata()?.len();
        if std::io::copy(&mut input, &mut out)? != expected {
            return Err(std::io::Error::other("The file changed while being copied."));
        }
        out.sync_all()?;
        drop(out);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            use rustix::fs::{renameat_with, RenameFlags, CWD};
            match renameat_with(CWD, &beside, CWD, to, RenameFlags::NOREPLACE) {
                Ok(()) => return Ok(()),
                Err(rustix::io::Errno::EXIST) => return Err(std::io::ErrorKind::AlreadyExists.into()),
                Err(_) => {}
            }
        }
        std::fs::hard_link(&beside, to)
    })();
    let _ = std::fs::remove_file(beside);
    match result {
        Ok(()) => {
            let _ = std::fs::remove_file(tmp);
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(err(e)),
    }
}

/// Names can't be empty, hold a slash or be "." / "..".
pub fn valid_name(name: &str) -> Result<(), String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("Give it a name first.".into());
    }
    if n.contains('/') || n.contains('\\') || n.contains(':') {
        return Err("A name can't contain / \\ or :".into());
    }
    if n == "." || n == ".." || model::is_own(n) {
        return Err("That name is reserved.".into());
    }
    Ok(())
}

/// Where sealed files are opened (sealed.rs), nothing is made or brought in under a name ending in `.ffenc`:
/// a sealed file from elsewhere would be opened there as if this server had made it.
pub fn allowed_at(path: &Path) -> Result<(), String> {
    let ends = path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(model::SEALED_ENDING));
    if ends && model::sealing_of(path).is_some() {
        return Err(crate::sealed::OWN_ENDING.into());
    }
    Ok(())
}

/// The name `src` gets on the disk when it is copied or moved into `dir`. A sealed file stays as it is
/// among folders where sealed files are known, and gets its own name back anywhere else; a readable file
/// gets the ending where new files are sealed (and is sealed on the way, see `sealed::copy_one`).
fn arriving_name(src: &Path, dir: &Path) -> Result<String, String> {
    let name = src.file_name().ok_or("no name")?.to_string_lossy().to_string();
    let sealed = model::is_sealed_name(src);
    match model::sealing_of(dir) {
        None => Ok(if sealed { model::shown_name(src) } else { name }),
        Some(_) if sealed => Ok(name),
        Some(encrypt) => {
            allowed_at(&dir.join(&name))?;
            let is_dir = std::fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false);
            Ok(if encrypt && !is_dir { format!("{name}{}", model::SEALED_ENDING) } else { name })
        }
    }
}

/// Of a name that is there both readable and sealed, is this the one that isn't the file (see
/// `model::newer_of_twins`)? It is left out of copies and zip files.
fn loser(path: &Path) -> bool {
    model::sealing_of(path).is_some() && model::sealed_twin(path).is_some_and(|t| std::fs::symlink_metadata(&t).is_ok()) && model::newer_of_twins(path).is_some_and(|w| w != path)
}

/// Copies a file or folder. A link is copied as what it points to only when that is a file inside
/// `within` (the folder of the place it is copied from); other links are left out, so a copy never brings
/// in what lies outside. Without `within`, links are left out.
fn copy_tree(from: &Path, to: &Path, within: Option<&Path>) -> Result<(), String> {
    let md = std::fs::symlink_metadata(from).map_err(err)?;
    if md.is_dir() {
        std::fs::create_dir_all(to).map_err(err)?;
        for item in std::fs::read_dir(from).map_err(err)?.flatten() {
            if model::is_own(&item.file_name().to_string_lossy()) || loser(&item.path()) {
                continue;
            }
            copy_tree(&item.path(), &to.join(arriving_name(&item.path(), to)?), within)?;
        }
        Ok(())
    } else if md.file_type().is_symlink() {
        match within.and_then(|w| crate::share::inside(w, from)) {
            Some(real) if real.is_file() => crate::sealed::copy_one(&real, to),
            _ => Ok(()),
        }
    } else {
        crate::sealed::copy_one(from, to)
    }
}

/// Copies a file or folder into `dir` under a free name; returns the new path. `within`: the folder of
/// the place it comes from (see `copy_tree`).
pub fn copy_into(src: &Path, dir: &Path, within: &Path) -> Result<PathBuf, String> {
    if src.is_dir() && dir.starts_with(src) {
        return Err(format!("\"{}\" can't be copied into itself.", model::shown_name(src)));
    }
    let name = arriving_name(src, dir)?;
    // (A link that leads outside the place is left out: nothing is made for it.)
    let is_link = std::fs::symlink_metadata(src).map(|m| m.file_type().is_symlink()).unwrap_or(false);
    if is_link && crate::share::inside(within, src).is_none_or(|real| !real.is_file()) {
        return Ok(free_path(dir, &name));
    }
    let is_dir = std::fs::symlink_metadata(src).map(|m| m.is_dir()).unwrap_or(false);
    let dest = claim_free(dir, &name, is_dir)?;
    if let Err(e) = copy_tree(src, &dest, Some(within)) {
        // (Nothing half is left: a folder that could only be copied in part goes again. It is the one
        // made for this copy, never another.)
        if is_dir {
            let _ = std::fs::remove_dir_all(&dest);
        } else {
            let _ = std::fs::remove_file(&dest);
        }
        return Err(e);
    }
    Ok(dest)
}

/// `dest` already has the name `src` must have there (`arriving_name`).
fn move_path(src: &Path, dest: &Path) -> Result<(), String> {
    // As it is, when nothing has to be sealed or opened on the way: a file that keeps its kind, a folder that
    // stays among folders with the same rule. (Homes and sections are on one disk: without this look a move
    // from an encrypted place to a readable one would be a plain rename, and leave sealed files there.)
    let is_dir = std::fs::symlink_metadata(src).map(|m| m.is_dir()).unwrap_or(false);
    let as_it_is = if is_dir { model::sealing_of(src) == model::sealing_of(dest) } else { model::is_sealed_name(src) == model::is_sealed_name(dest) };
    if as_it_is && std::fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    // Another disk, or another rule: copy, then remove.
    if let Err(e) = copy_tree(src, dest, None) {
        if is_dir {
            let _ = std::fs::remove_dir_all(dest);
        }
        return Err(e);
    }
    if src.is_dir() {
        std::fs::remove_dir_all(src).map_err(err)
    } else {
        std::fs::remove_file(src).map_err(err)
    }
}

/// Moves a file or folder into `dir`; returns the new path.
pub fn move_into(src: &Path, dir: &Path) -> Result<PathBuf, String> {
    if src.parent() == Some(dir) {
        return Ok(src.to_path_buf());
    }
    if src.is_dir() && dir.starts_with(src) {
        return Err(format!("\"{}\" can't be moved into itself.", model::shown_name(src)));
    }
    let (dest, claimed) = claim_new(src, dir)?;
    move_path(src, &dest).inspect_err(|_| unclaim(&dest, claimed))?;
    Ok(dest)
}

/// A free name in `dir` for `src` to be moved to. For a file, made there at once (see `claim_free`), and
/// `move_path` puts it over that one: a file that came meanwhile is never replaced. (A folder or a link
/// isn't: a rename never puts a folder over a folder that holds something, and a moved link that can't be
/// renamed isn't copied.) The second: whether something was made.
fn claim_new(src: &Path, dir: &Path) -> Result<(PathBuf, bool), String> {
    let name = arriving_name(src, dir)?;
    let is_file = std::fs::symlink_metadata(src).map(|m| m.is_file()).unwrap_or(false);
    if is_file {
        claim_free(dir, &name, false).map(|p| (p, true))
    } else {
        Ok((free_path(dir, &name), false))
    }
}

/// Takes away what `claim_new` made when nothing came of it (only while it is still empty).
fn unclaim(dest: &Path, claimed: bool) {
    if claimed && std::fs::symlink_metadata(dest).is_ok_and(|m| m.is_file() && m.len() == 0) {
        let _ = std::fs::remove_file(dest);
    }
}

/// Puts a file that was written in scratch space the way `stored_as` says (`sealed::create`) into `dir`
/// under the name people will see, `shown` (a free one when that is taken); returns where it is.
/// Never over a file that came meanwhile (`place_new`): then under the next free name.
pub fn place_written(tmp: &Path, dir: &Path, shown: &str) -> Result<PathBuf, String> {
    for _ in 0..1000 {
        let dest = crate::sealed::target(&free_path(dir, shown))?;
        if place_new(tmp, &dest)? {
            return Ok(dest);
        }
    }
    Err("No free name was found for it.".into())
}

/// Is `dest` only another spelling of `src` (other capitals) that the disk takes for the same file, as a
/// disk that ignores capitals does? Then "a.txt" may become "A.txt". On a disk that doesn't, "A.txt" is a
/// file of its own, and is never written over.
fn same_file_other_spelling(src: &Path, dest: &Path) -> bool {
    let (Some(a), Some(b)) = (src.file_name(), dest.file_name()) else { return false };
    if a == b || a.to_string_lossy().to_lowercase() != b.to_string_lossy().to_lowercase() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let same = match (std::fs::symlink_metadata(src), std::fs::symlink_metadata(dest)) {
            (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
            _ => false,
        };
        // (And the folder doesn't list the new spelling itself: two names of one file, a hard link, stay two.)
        same && !std::fs::read_dir(dest.parent().unwrap_or(Path::new("."))).is_ok_and(|rd| rd.flatten().any(|e| e.file_name() == b))
    }
    #[cfg(not(unix))]
    true
}

pub fn rename(src: &Path, new_name: &str) -> Result<PathBuf, String> {
    valid_name(new_name)?;
    let mut dest = src.parent().ok_or("no folder")?.join(new_name.trim());
    allowed_at(&dest)?;
    // (A sealed file stays one: it keeps its ending on the disk under the new name.)
    if model::is_sealed_name(src) {
        dest = dest.with_file_name(format!("{}{}", new_name.trim(), model::SEALED_ENDING));
    }
    if dest == src {
        return Ok(dest);
    }
    if taken(&dest) && !same_file_other_spelling(src, &dest) {
        return Err(format!("\"{}\" already exists here.", new_name.trim()));
    }
    std::fs::rename(src, &dest).map_err(err)?;
    Ok(dest)
}

pub fn tree_size(path: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(path) else { return 0 };
    if md.is_dir() {
        std::fs::read_dir(path).map(|rd| rd.flatten().map(|i| tree_size(&i.path())).sum()).unwrap_or(0)
    } else {
        md.len()
    }
}

/// How much a folder holds, for the details panel. Links are not followed (so nothing outside is
/// counted, and nothing twice through a link); a file with several hard links counts once; Fileflop's own
/// folder is left out. It stops at `time` or after looking at `items` things, and then says it isn't complete.
pub fn folder_size(dir: &Path, time: std::time::Duration, items: usize) -> fileflop_shared::api::FolderSize {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let until = std::time::Instant::now() + time;
    let mut out = fileflop_shared::api::FolderSize { files: 0, bytes: 0, complete: true };
    #[cfg(unix)]
    let mut seen = std::collections::HashSet::new();
    let mut looked = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for item in rd.flatten() {
            looked += 1;
            if looked > items || std::time::Instant::now() >= until {
                out.complete = false;
                return out;
            }
            if model::is_own(&item.file_name().to_string_lossy()) {
                continue;
            }
            let Ok(md) = std::fs::symlink_metadata(item.path()) else { continue };
            if md.is_dir() {
                stack.push(item.path());
            } else if md.is_file() {
                #[cfg(unix)]
                if md.nlink() > 1 && !seen.insert((md.dev(), md.ino())) {
                    continue;
                }
                out.files += 1;
                out.bytes += md.len();
            }
            // Links, and anything that is neither a file nor a folder, are not counted.
        }
    }
    out
}

fn trash_dir(home: &Path) -> PathBuf {
    home.join(OWN_DIR).join("trash")
}

/// Where a trashed item is kept: under its name, or (a sealed file) its name with the ending.
pub fn trash_path(home: &Path, item: &TrashItem) -> PathBuf {
    let plain = trash_dir(home).join(&item.id).join(&item.name);
    match model::sealed_twin(&plain).filter(|t| model::is_sealed_name(t) && std::fs::symlink_metadata(&plain).is_err() && std::fs::symlink_metadata(t).is_ok()) {
        Some(sealed) => sealed,
        None => plain,
    }
}

fn new_id() -> String {
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Something just moved to the trash: where it was, and its id there (to take it back, see `untrash`).
#[derive(Debug)]
pub struct Trashed {
    pub id: String,
    pub was: PathBuf,
}

/// Moves these to the trash of `home` and notes it there. `each` hears how each one went. When the notes
/// can't be read nothing is moved; when they can't be saved, everything goes back where it was: nothing is
/// ever in the trash without being listed there. Gives how many went.
pub fn trash_all(home: &Path, paths: &[PathBuf], mut each: impl FnMut(&Path, Result<(), String>)) -> Result<usize, String> {
    let mut done: Vec<Trashed> = Vec::new();
    let mut heard: Vec<(PathBuf, Result<(), String>)> = Vec::new();
    let saved = crate::with_meta(home, |meta| {
        for path in paths {
            match trash(home, meta, path) {
                Ok(t) => {
                    done.push(t);
                    heard.push((path.clone(), Ok(())));
                }
                Err(e) => heard.push((path.clone(), Err(e))),
            }
        }
    });
    if let Err(e) = saved {
        for t in done.iter().rev() {
            untrash(home, t);
        }
        return Err(e);
    }
    for (path, r) in heard {
        each(&path, r);
    }
    Ok(done.len())
}

/// Takes something that was just moved to the trash back where it was (its notes were not saved).
fn untrash(home: &Path, t: &Trashed) {
    let dir = trash_dir(home).join(&t.id);
    let Some(kept) = std::fs::read_dir(&dir).ok().and_then(|mut rd| rd.next()).and_then(|e| e.ok()).map(|e| e.path()) else { return };
    match move_path(&kept, &t.was) {
        Ok(()) => {
            let _ = std::fs::remove_dir(&dir);
            let from = model::rel(home, &t.was);
            crate::comments::moved(home, &crate::comments::parked(&t.id), &from);
            crate::collections::moved(home, &crate::comments::parked(&t.id), &from);
        }
        Err(e) => eprintln!("fileflop: {} couldn't be put back after its notes couldn't be saved; it is in {}: {e}", t.was.display(), dir.display()),
    }
}

/// Moves a file or folder to Fileflop's trash (inside the home folder), from where it can be put back.
/// (Through `trash_all`, which saves the notes and takes it back when they can't be.)
pub fn trash(home: &Path, meta: &mut Meta, path: &Path) -> Result<Trashed, String> {
    // (What is in the trash is noted in the place's notes: when those can't be opened, the note would be lost
    // and the file with it.)
    if crate::sealed::own_blocked(&home.join(OWN_DIR).join("meta.json")) {
        return Err("The notes of this place are encrypted and can't be opened now, so nothing can be moved to the trash.".into());
    }
    // (In the trash a file stays as it is on the disk; the list of the trash has the name people know.)
    let stored = path.file_name().ok_or("no name")?.to_string_lossy().to_string();
    let name = model::shown_name(path);
    let id = new_id();
    let dir = trash_dir(home).join(&id);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let is_dir = path.is_dir();
    let size = tree_size(path);
    // (What LibreOffice made of it is kept by its path, which changes now: it goes, and is made again when
    // the file is put back and opened.)
    crate::thumbs::forget(path, None);
    move_path(path, &dir.join(&stored))?;
    let from = model::rel(home, path);
    // Sharing links to it stop; stars, tags and notes wait for it to come back. Its comments are put aside
    // with it, so something new of the same name doesn't get them.
    meta.links.retain(|l| !(l.path == from || l.path.starts_with(&format!("{from}/"))));
    crate::comments::moved(home, &from, &crate::comments::parked(&id));
    crate::collections::moved(home, &from, &crate::comments::parked(&id));
    meta.trash.push(TrashItem { id: id.clone(), name, from, deleted: model::now(), is_dir, size });
    Ok(Trashed { id, was: path.to_path_buf() })
}

/// Puts a copy of a file in the trash of `home` and notes it there (see `trash_copy`); when the notes
/// can't be saved, the copy goes again.
pub fn trash_copy_noted(home: &Path, path: &Path) -> Result<(), String> {
    let mut made = None;
    let r = crate::with_meta(home, |meta| trash_copy(home, meta, path).map(|id| made = Some(id))).and_then(|r| r);
    if r.is_err() {
        if let Some(id) = made {
            let _ = std::fs::remove_dir_all(trash_dir(home).join(id));
        }
    }
    r
}

/// Puts a copy of a file in the trash and leaves the file where it is, so its stars, notes, comments and
/// links stay with it (an editor's save over a file that changed meanwhile, see editors.rs). Gives its id.
fn trash_copy(home: &Path, meta: &mut Meta, path: &Path) -> Result<String, String> {
    let stored = path.file_name().ok_or("no name")?.to_string_lossy().to_string();
    let name = model::shown_name(path);
    let id = new_id();
    let dir = trash_dir(home).join(&id);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let size = std::fs::copy(path, dir.join(&stored)).map_err(|e| {
        let _ = std::fs::remove_dir_all(&dir);
        err(e)
    })?;
    meta.trash.push(TrashItem { id: id.clone(), name, from: model::rel(home, path), deleted: model::now(), is_dir: false, size });
    Ok(id)
}

/// Puts a trashed item back where it was (under a free name if that place is taken) and notes it; returns
/// its path. When the notes can't be saved, it goes back in the trash.
pub fn restore_noted(home: &Path, id: &str) -> Result<PathBuf, String> {
    let mut back = None;
    let r = crate::with_meta(home, |meta| {
        // (Something left aside half way is back in the trash first; the rest waits for the next purge.)
        settle_going(home, meta);
        let b = restore_to(home, meta, id)?;
        let dest = b.dest.clone();
        back = Some(b);
        Ok(dest)
    });
    match (r, back) {
        (Ok(Ok(dest)), Some(b)) => {
            let now_rel = model::rel(home, &dest);
            crate::comments::moved(home, &crate::comments::parked(&b.id), &now_rel);
            crate::collections::moved(home, &crate::comments::parked(&b.id), &now_rel);
            Ok(dest)
        }
        (Ok(r), _) => r,
        (Err(e), back) => {
            if let Some(b) = back {
                let undone = b.kept.parent().map(|d| std::fs::create_dir_all(d).map_err(err)).unwrap_or(Ok(())).and_then(|()| move_path(&b.dest, &b.kept));
                if let Err(u) = undone {
                    eprintln!("fileflop: {} was put back, but its notes couldn't be saved, and it couldn't go back in the trash: {u}", b.dest.display());
                }
            }
            Err(e)
        }
    }
}

/// Where a trashed item was put back, and where it was kept in the trash.
struct Back {
    id: String,
    dest: PathBuf,
    kept: PathBuf,
}

/// Puts a trashed item back where it was (under a free name if that place is taken); returns its path.
/// (Its comments follow in `restore_noted`, once the notes are saved.)
#[cfg(test)]
pub fn restore(home: &Path, meta: &mut Meta, id: &str) -> Result<PathBuf, String> {
    restore_to(home, meta, id).map(|b| b.dest)
}

fn restore_to(home: &Path, meta: &mut Meta, id: &str) -> Result<Back, String> {
    let i = meta.trash.iter().position(|t| t.id == id).ok_or("not in the trash")?;
    let item = meta.trash[i].clone();
    let was = model::abs(home, &item.from);
    let dir = was.parent().unwrap_or(home).to_path_buf();
    std::fs::create_dir_all(&dir).map_err(err)?;
    let kept = trash_path(home, &item);
    let (dest, claimed) = claim_new(&kept, &dir)?;
    move_path(&kept, &dest).inspect_err(|_| unclaim(&dest, claimed))?;
    let _ = std::fs::remove_dir(trash_dir(home).join(&item.id));
    meta.trash.remove(i);
    let now_rel = model::rel(home, &dest);
    if now_rel != item.from {
        meta.moved(&item.from, &now_rel);
    }
    Ok(Back { id: item.id, dest, kept })
}

/// Where trashed items wait to be removed for good, out of the trash's list (see `purge_all`).
fn going_dir(home: &Path) -> PathBuf {
    home.join(OWN_DIR).join("trash-going")
}

/// A trashed item taken out of the list, its files set aside to be removed.
pub struct Going {
    id: String,
    /// Where its files are now (None: there were none).
    at: Option<PathBuf>,
    /// Where they were in the trash.
    back: PathBuf,
}

/// Removes these trashed items for good. Under the lock of the notes, each is only taken out of the list
/// and its files renamed aside (quick); they are removed once the notes are saved and the lock is let go,
/// so emptying a big trash holds up nobody's other changes. When the notes can't be saved, everything goes
/// back in the trash. What couldn't be done is added to `problems`. `ids`: None empties the trash.
pub fn purge_all(home: &Path, ids: Option<&[String]>, problems: &mut Vec<String>) -> Result<(), String> {
    let mut going = Vec::new();
    let mut leftovers = Vec::new();
    let saved = crate::with_meta(home, |meta| {
        leftovers = settle_going(home, meta);
        let ids: Vec<String> = ids.map(|i| i.to_vec()).unwrap_or_else(|| meta.trash.iter().map(|t| t.id.clone()).collect());
        for id in &ids {
            match purge(home, meta, id) {
                Ok(g) => going.push(g),
                Err(e) => problems.push(e),
            }
        }
    });
    if let Err(e) = saved {
        for g in &going {
            if let Some(at) = &g.at {
                let _ = std::fs::rename(at, &g.back);
            }
        }
        return Err(e);
    }
    for at in leftovers {
        if let Err(e) = std::fs::remove_dir_all(&at) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("fileflop: {} couldn't be removed: {e}", at.display());
            }
        }
    }
    for g in going {
        crate::comments::removed(home, &crate::comments::parked(&g.id));
        crate::collections::removed(home, &crate::comments::parked(&g.id));
        if let Some(at) = g.at {
            #[cfg(test)]
            test_hold(&at);
            if let Err(e) = std::fs::remove_dir_all(&at) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("fileflop: {} couldn't be removed: {e}", at.display());
                    problems.push(format!("Something couldn't be deleted for good: {e}"));
                }
            }
        }
    }
    Ok(())
}

/// What is left aside from an earlier time that stopped half way (the server was stopped, or a removal
/// failed): back in the trash while it is still listed there; what isn't is given, to be removed after
/// the notes' lock is let go. Said under that lock.
fn settle_going(home: &Path, meta: &Meta) -> Vec<PathBuf> {
    let mut leftovers = Vec::new();
    for item in std::fs::read_dir(going_dir(home)).into_iter().flatten().flatten() {
        let id = item.file_name().to_string_lossy().to_string();
        let back = trash_dir(home).join(&id);
        if !meta.trash.iter().any(|t| t.id == id) {
            leftovers.push(item.path());
        } else if std::fs::symlink_metadata(&back).is_err() {
            let _ = std::fs::create_dir_all(trash_dir(home));
            if let Err(e) = std::fs::rename(item.path(), &back) {
                eprintln!("fileflop: {} couldn't be put back in the trash: {e}", item.path().display());
            }
        }
    }
    leftovers
}

/// Takes a trashed item out of the list and sets its files aside (see `purge_all`, which removes them).
pub fn purge(home: &Path, meta: &mut Meta, id: &str) -> Result<Going, String> {
    let i = meta.trash.iter().position(|t| t.id == id).ok_or("not in the trash")?;
    let item = meta.trash[i].clone();
    let back = trash_dir(home).join(&item.id);
    let at = if std::fs::symlink_metadata(&back).is_ok() {
        let to = going_dir(home).join(&item.id);
        std::fs::create_dir_all(going_dir(home)).map_err(err)?;
        std::fs::rename(&back, &to).map_err(err)?;
        Some(to)
    } else {
        None
    };
    meta.trash.remove(i);
    meta.removed(&item.from);
    Ok(Going { id: item.id, at, back })
}

/// A test can hold the removal of something set aside here: while it holds `HOLD`, the removal waits
/// (and leaves `WAITING` beside it, to say it is there).
#[cfg(test)]
pub const HOLD: &str = "fileflop-test-hold";
#[cfg(test)]
pub const WAITING: &str = "fileflop-test-waiting";

#[cfg(test)]
fn test_hold(at: &Path) {
    if at.join(HOLD).exists() {
        let _ = std::fs::write(at.join(WAITING), "");
        while at.join(HOLD).exists() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

/// Deletes a file or folder for good, without the trash, and the pictures kept of it. A link inside a
/// folder is removed itself; what it leads to is left alone.
pub fn delete(path: &Path) -> Result<(), String> {
    crate::thumbs::forget(path, crate::store::cache_path().as_deref());
    let md = std::fs::symlink_metadata(path).map_err(err)?;
    if md.is_dir() {
        std::fs::remove_dir_all(path).map_err(err)
    } else {
        std::fs::remove_file(path).map_err(err)
    }
}

/// Adds a file or folder to a zip file. A link to a folder is left out (it could lead round in a circle);
/// a link to a file only goes in when that file is inside `within`. Fileflop's own folder never goes in.
/// `password`: each file is encrypted with AES-256 (WinZip AE-2).
fn zip_add<W: Write + std::io::Seek>(zw: &mut zip::ZipWriter<W>, path: &Path, name: &str, skip: &Path, within: &Path, password: Option<&str>, hidden: bool) -> Result<(), String> {
    use zip::write::SimpleFileOptions;
    if path == skip {
        return Ok(());
    }
    let plain = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let path = if std::fs::symlink_metadata(path).map_err(err)?.file_type().is_symlink() {
        match crate::share::inside(within, path) {
            Some(real) if real.is_file() => real,
            _ => return Ok(()),
        }
    } else {
        path.to_path_buf()
    };
    let path = path.as_path();
    let md = std::fs::metadata(path).map_err(err)?;
    if md.is_dir() {
        // (A folder holds nothing to hide but its name, which an AES zip shows anyway.)
        zw.add_directory(format!("{name}/"), plain).map_err(err)?;
        let mut items: Vec<_> = std::fs::read_dir(path).map_err(err)?.flatten().collect();
        items.sort_by_key(|i| i.file_name());
        for item in items {
            let own_name = item.file_name().to_string_lossy().to_string();
            if model::is_own(&own_name) || loser(&item.path()) || (!hidden && own_name.starts_with('.')) {
                continue;
            }
            // (A sealed file goes in readable, under its own name.)
            let n = model::shown_name(&item.path());
            zip_add(zw, &item.path(), &format!("{name}/{n}"), skip, within, password, hidden)?;
        }
    } else {
        match password {
            Some(pw) => zw.start_file(name, plain.with_aes_encryption(zip::AesMode::Aes256, pw)),
            None => zw.start_file(name, plain),
        }
        .map_err(err)?;
        let (mut f, _) = crate::sealed::open_any(path).map_err(|e| format!("\"{}\": {}", model::shown_name(path), e.sentence()))?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = f.read(&mut buf).map_err(err)?;
            if n == 0 {
                break;
            }
            zw.write_all(&buf[..n]).map_err(err)?;
        }
    }
    Ok(())
}

/// Packs files and folders into a new zip file at `dest`. `within`: the folder of the place they are in
/// (links are only followed to files inside it).
/// `dest` is where it is on the disk (`sealed::target`): a sealed zip file is written as it is made, without
/// going back in it.
pub fn zip_paths(paths: &[PathBuf], dest: &Path, within: &Path) -> Result<(), String> {
    let done = (|| {
        let mut zw = zip::ZipWriter::new_stream(crate::sealed::create(dest, dest)?);
        for p in paths {
            zip_add(&mut zw, p, &model::shown_name(p), dest, within, None, true)?;
        }
        zw.finish().map_err(err)?.into_inner().finish().map_err(err)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    done
}

/// One thing to stream into a zip: its real path, and the folder of the place it is in (links are only
/// followed to files inside that).
#[derive(Clone)]
pub struct ZipItem {
    pub path: PathBuf,
    pub within: PathBuf,
    /// Hidden files and folders (".config") inside go in too. Not through a collection shared with the person.
    pub hidden: bool,
}

/// Writes a zip of these things to `out` as it goes: nothing is kept on disk or in memory, and `out` need
/// not be able to go back (each entry's sizes follow its data). Things with the same name are told apart
/// ("Report (2).pdf"). `password`: each file is encrypted with AES-256.
pub fn zip_stream<W: Write>(items: &[ZipItem], out: W, password: Option<&str>) -> Result<W, String> {
    let mut zw = zip::ZipWriter::new_stream(out);
    let mut names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for item in items {
        let name = Some(model::shown_name(&item.path)).filter(|n| !n.is_empty()).unwrap_or_else(|| "files".into());
        let name = free_name(&name, |n| names.contains(&n.to_lowercase()));
        names.insert(name.to_lowercase());
        zip_add(&mut zw, &item.path, &name, Path::new(""), &item.within, password, item.hidden)?;
    }
    Ok(zw.finish().map_err(err)?.into_inner())
}

/// `name`, or "name (2).ext", "name (3).ext"... the first that `taken` doesn't hold.
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|n| !taken(n)).unwrap_or_default()
}

/// What's inside a zip file: (name, size, is a folder).
pub fn zip_list(path: &Path, cap: usize) -> Result<Vec<(String, u64, bool)>, String> {
    let (file, _) = crate::sealed::open_any(path).map_err(|e| e.sentence().to_string())?;
    let mut za = zip::ZipArchive::new(file).map_err(err)?;
    let mut out = Vec::new();
    for i in 0..za.len().min(cap) {
        if let Ok(f) = za.by_index_raw(i) {
            out.push((f.name().map(|n| n.to_string()).unwrap_or_else(|_| String::from_utf8_lossy(f.name_raw()).to_string()), f.size(), f.is_dir()));
        }
    }
    Ok(out)
}

/// Unpacks a zip file into a new folder next to it; returns that folder.
/// Entries that would land outside the folder are skipped.
#[cfg(test)]
pub fn unzip(path: &Path) -> Result<PathBuf, String> {
    unzip_within(path, None)
}

/// The same, writing at most `most` bytes (the room left in a home with a space limit): past that, or past
/// what any zip may unpack to (`unpack_limit`), the new folder is removed again and the answer says why.
/// Fileflop's own names in it (its notes, files on their way in) are left out.
#[cfg(test)]
pub fn unzip_within(path: &Path, most: Option<u64>) -> Result<PathBuf, String> {
    unzip_protected(path, most, None)
}

/// The same for a zip file that may hold locked files (AES-256, or the old ZipCrypto): `password` opens them.
/// Without one, or with one that opens nothing, the answer is `NEEDS_PASSWORD` or `WRONG_PASSWORD` and nothing is
/// left behind. (The password is only given to the zip library; it is in no text made here.)
pub fn unzip_protected(path: &Path, most: Option<u64>, password: Option<&str>) -> Result<PathBuf, String> {
    let dest = unzip_into_new(path, most, password);
    if let Err((Some(dest), _)) = &dest {
        let _ = std::fs::remove_dir_all(dest);
    }
    dest.map_err(|(_, e)| e)
}

pub const NEEDS_PASSWORD: &str = fileflop_shared::api::ZIP_NEEDS_PASSWORD;
pub const WRONG_PASSWORD: &str = fileflop_shared::api::ZIP_WRONG_PASSWORD;
pub const CANT_READ_ZIP: &str = "This zip file can't be read. It may be damaged, or locked in a way Fileflop can't open.";
pub const TOO_BIG: &str = "It holds more than there is room for.";
/// Files and folders a zip may hold, to be unpacked.
pub const MOST_ENTRIES: usize = 100_000;
/// How many times its own size a zip may unpack to.
pub const MOST_TIMES: u64 = 200;
/// Folders inside folders, at most.
pub(crate) const MOST_DEPTH: usize = 64;
pub const TOO_MANY_ENTRIES: &str = "It holds more than 100,000 files and folders. Nothing was unpacked.";
pub const TOO_DEEP: &str = "It holds folders more than 64 deep. Nothing was unpacked.";
pub const UNPACKS_TOO_MUCH: &str = "It unpacks to more than 200 times its own size, which a normal zip file doesn't. Nothing was unpacked.";
pub const NO_DISK_LEFT: &str = "What it holds doesn't fit on the disk with room to spare. Nothing was unpacked.";

/// The most a zip of `zip_len` bytes may unpack to in `folder`, and what to say past it: `most` (the room in a
/// home), the zip's own size times `MOST_TIMES` (at least 64 MB), and the free space of that disk but a
/// reserve (a twentieth of it, at most 1 GB), whichever is least.
pub(crate) fn unpack_limit(zip_len: u64, folder: &Path, most: Option<u64>) -> (u64, &'static str) {
    let mut limit = (zip_len.saturating_mul(MOST_TIMES).max(64_000_000), UNPACKS_TOO_MUCH);
    if let Some(d) = crate::store::disk_of(folder) {
        let keep = (d.total / 20).min(1 << 30);
        let free = d.free.saturating_sub(keep);
        if free < limit.0 {
            limit = (free, NO_DISK_LEFT);
        }
    }
    if let Some(m) = most {
        if m < limit.0 {
            limit = (m, TOO_BIG);
        }
    }
    limit
}

/// What a zip library's complaint is said as: a marker for the page where a password is needed or wrong.
fn zip_problem(e: zip::result::ZipError, password: bool) -> String {
    use zip::result::ZipError as Z;
    match e {
        Z::InvalidPassword => WRONG_PASSWORD.into(),
        Z::UnsupportedArchive(m) if m == Z::PASSWORD_REQUIRED => if password { WRONG_PASSWORD } else { NEEDS_PASSWORD }.into(),
        Z::UnsupportedArchive(_) | Z::CompressionMethodNotSupported(_) | Z::InvalidArchive(_) => CANT_READ_ZIP.into(),
        other => err(other),
    }
}

fn unzip_into_new(path: &Path, most: Option<u64>, password: Option<&str>) -> Result<PathBuf, (Option<PathBuf>, String)> {
    let (file, zip_len) = crate::sealed::open_any(path).map_err(|e| (None, e.sentence().to_string()))?;
    let mut za = zip::ZipArchive::new(file).map_err(|e| (None, zip_problem(e, password.is_some())))?;
    if za.len() > MOST_ENTRIES {
        return Err((None, TOO_MANY_ENTRIES.into()));
    }
    // Locked files: found before anything is written, and the password tried on the first of them, so a
    // missing or wrong one costs nothing and leaves nothing.
    let first_locked = (0..za.len()).find(|&i| za.by_index_raw(i).map(|f| f.encrypted()).unwrap_or(false));
    if let Some(i) = first_locked {
        let Some(pw) = password else { return Err((None, NEEDS_PASSWORD.into())) };
        za.by_index_decrypt(i, pw.as_bytes()).map(drop).map_err(|e| (None, zip_problem(e, true)))?;
    }
    let shown = model::shown_name(path);
    let stem = Path::new(&shown).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Unzipped".into());
    let parent = path.parent().ok_or((None, "no folder".to_string()))?;
    let (limit, past_it) = unpack_limit(zip_len, parent, most);
    let dest = free_path(parent, &stem);
    std::fs::create_dir_all(&dest).map_err(|e| (None, err(e)))?;
    let fail = |e: String| (Some(dest.clone()), e);
    let mut written = 0u64;
    for i in 0..za.len() {
        let mut f = match password {
            Some(pw) => za.by_index_decrypt(i, pw.as_bytes()),
            None => za.by_index(i),
        }
        .map_err(|e| fail(zip_problem(e, password.is_some())))?;
        let locked = f.encrypted();
        let Some(inner) = f.enclosed_name() else { continue };
        // (Fileflop's own folder and files are never taken from a zip: they could carry its notes, links included.)
        if inner.components().any(|c| model::is_own(&c.as_os_str().to_string_lossy())) {
            continue;
        }
        if inner.components().count() > MOST_DEPTH {
            return Err(fail(TOO_DEEP.into()));
        }
        let out = dest.join(&inner);
        // (No name in it may end in `.ffenc` where sealed files are opened: see `allowed_at`.)
        let mut step = dest.clone();
        for part in inner.components() {
            step.push(part);
            allowed_at(&step).map_err(&fail)?;
        }
        if f.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| fail(err(e)))?;
        } else {
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir).map_err(|e| fail(err(e)))?;
            }
            let out = crate::sealed::target(&out).map_err(&fail)?;
            let mut w = crate::sealed::create(&out, &out).map_err(&fail)?;
            // (What comes out is counted, whatever the zip says its entries hold.)
            let left = limit.saturating_sub(written);
            // (ZipCrypto can't tell a wrong password at the start: what it gives is then garbage, which fails the check of
            // the file's sum or its packing. That is told as the wrong password, and nothing stays.)
            let n = std::io::copy(&mut std::io::Read::take(&mut f, left.saturating_add(1)), &mut w).map_err(|e| {
                use std::io::ErrorKind::{InvalidData, InvalidInput, UnexpectedEof};
                fail(if locked && matches!(e.kind(), InvalidData | InvalidInput | UnexpectedEof) { WRONG_PASSWORD.into() } else { err(e) })
            })?;
            w.finish().map_err(|e| fail(err(e)))?;
            crate::sealed::settle(&out);
            written += n;
            if n > left {
                return Err(fail(past_it.into()));
            }
        }
    }
    Ok(dest)
}
