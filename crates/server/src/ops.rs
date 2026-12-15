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
    let dest = free_path(dir, &arriving_name(src, dir)?);
    if let Err(e) = copy_tree(src, &dest, Some(within)) {
        // (Nothing half is left: a folder that could only be copied in part goes again.)
        if std::fs::symlink_metadata(&dest).map(|m| m.is_dir()).unwrap_or(false) {
            let _ = std::fs::remove_dir_all(&dest);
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
    let dest = free_path(dir, &arriving_name(src, dir)?);
    move_path(src, &dest)?;
    Ok(dest)
}

/// Puts a file that was written in scratch space the way `stored_as` says (`sealed::create`) into `dir`
/// under the name people will see, `shown` (a free one when that is taken); returns where it is.
pub fn place_written(tmp: &Path, dir: &Path, shown: &str) -> Result<PathBuf, String> {
    let dest = crate::sealed::target(&free_path(dir, shown))?;
    if std::fs::rename(tmp, &dest).is_err() {
        std::fs::copy(tmp, &dest).map_err(|e| {
            let _ = std::fs::remove_file(&dest);
            err(e)
        })?;
        let _ = std::fs::remove_file(tmp);
    }
    Ok(dest)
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
    // (On a disk that ignores capitals, "a.txt" to "A.txt" is the same file: allowed.)
    let same_file = dest.to_string_lossy().to_lowercase() == src.to_string_lossy().to_lowercase();
    if taken(&dest) && !same_file {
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

/// Moves a file or folder to Fileflop's trash (inside the home folder), from where it can be put back.
pub fn trash(home: &Path, meta: &mut Meta, path: &Path) -> Result<(), String> {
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
    move_path(path, &dir.join(&stored))?;
    let from = model::rel(home, path);
    // Sharing links to it stop; stars, tags and notes wait for it to come back. Its comments are put aside
    // with it, so something new of the same name doesn't get them.
    meta.links.retain(|l| !(l.path == from || l.path.starts_with(&format!("{from}/"))));
    crate::comments::moved(home, &from, &crate::comments::parked(&id));
    crate::collections::moved(home, &from, &crate::comments::parked(&id));
    meta.trash.push(TrashItem { id, name, from, deleted: model::now(), is_dir, size });
    Ok(())
}

/// Puts a copy of a file in the trash and leaves the file where it is, so its stars, notes, comments and
/// links stay with it (an editor's save over a file that changed meanwhile, see editors.rs).
pub fn trash_copy(home: &Path, meta: &mut Meta, path: &Path) -> Result<(), String> {
    let stored = path.file_name().ok_or("no name")?.to_string_lossy().to_string();
    let name = model::shown_name(path);
    let id = new_id();
    let dir = trash_dir(home).join(&id);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let size = std::fs::copy(path, dir.join(&stored)).map_err(|e| {
        let _ = std::fs::remove_dir_all(&dir);
        err(e)
    })?;
    meta.trash.push(TrashItem { id, name, from: model::rel(home, path), deleted: model::now(), is_dir: false, size });
    Ok(())
}

/// Puts a trashed item back where it was (under a free name if that place is taken); returns its path.
pub fn restore(home: &Path, meta: &mut Meta, id: &str) -> Result<PathBuf, String> {
    let i = meta.trash.iter().position(|t| t.id == id).ok_or("not in the trash")?;
    let item = meta.trash[i].clone();
    let was = model::abs(home, &item.from);
    let dir = was.parent().unwrap_or(home).to_path_buf();
    std::fs::create_dir_all(&dir).map_err(err)?;
    let kept = trash_path(home, &item);
    let dest = free_path(&dir, &arriving_name(&kept, &dir)?);
    move_path(&kept, &dest)?;
    let _ = std::fs::remove_dir(trash_dir(home).join(&item.id));
    meta.trash.remove(i);
    let now_rel = model::rel(home, &dest);
    if now_rel != item.from {
        meta.moved(&item.from, &now_rel);
    }
    crate::comments::moved(home, &crate::comments::parked(&item.id), &now_rel);
    crate::collections::moved(home, &crate::comments::parked(&item.id), &now_rel);
    Ok(dest)
}

/// Removes a trashed item for good.
pub fn purge(home: &Path, meta: &mut Meta, id: &str) -> Result<(), String> {
    let i = meta.trash.iter().position(|t| t.id == id).ok_or("not in the trash")?;
    let item = meta.trash.remove(i);
    let dir = trash_dir(home).join(&item.id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(err)?;
    }
    meta.removed(&item.from);
    crate::comments::removed(home, &crate::comments::parked(&item.id));
    crate::collections::removed(home, &crate::comments::parked(&item.id));
    Ok(())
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
fn zip_add<W: Write + std::io::Seek>(zw: &mut zip::ZipWriter<W>, path: &Path, name: &str, skip: &Path, within: &Path, password: Option<&str>) -> Result<(), String> {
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
            if model::is_own(&item.file_name().to_string_lossy()) || loser(&item.path()) {
                continue;
            }
            // (A sealed file goes in readable, under its own name.)
            let n = model::shown_name(&item.path());
            zip_add(zw, &item.path(), &format!("{name}/{n}"), skip, within, password)?;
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
            zip_add(&mut zw, p, &model::shown_name(p), dest, within, None)?;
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
        zip_add(&mut zw, &item.path, &name, Path::new(""), &item.within, password)?;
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
pub fn unzip_within(path: &Path, most: Option<u64>) -> Result<PathBuf, String> {
    let dest = unzip_into_new(path, most);
    if let Err((Some(dest), _)) = &dest {
        let _ = std::fs::remove_dir_all(dest);
    }
    dest.map_err(|(_, e)| e)
}

pub const TOO_BIG: &str = "It holds more than there is room for.";
/// Files and folders a zip may hold, to be unpacked.
pub const MOST_ENTRIES: usize = 100_000;
/// How many times its own size a zip may unpack to.
pub const MOST_TIMES: u64 = 200;
/// Folders inside folders, at most.
const MOST_DEPTH: usize = 64;
pub const TOO_MANY_ENTRIES: &str = "It holds more than 100,000 files and folders. Nothing was unpacked.";
pub const TOO_DEEP: &str = "It holds folders more than 64 deep. Nothing was unpacked.";
pub const UNPACKS_TOO_MUCH: &str = "It unpacks to more than 200 times its own size, which a normal zip file doesn't. Nothing was unpacked.";
pub const NO_DISK_LEFT: &str = "What it holds doesn't fit on the disk with room to spare. Nothing was unpacked.";

/// The most a zip of `zip_len` bytes may unpack to in `folder`, and what to say past it: `most` (the room in a
/// home), the zip's own size times `MOST_TIMES` (at least 64 MB), and the free space of that disk but a
/// reserve (a twentieth of it, at most 1 GB), whichever is least.
fn unpack_limit(zip_len: u64, folder: &Path, most: Option<u64>) -> (u64, &'static str) {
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

fn unzip_into_new(path: &Path, most: Option<u64>) -> Result<PathBuf, (Option<PathBuf>, String)> {
    let (file, zip_len) = crate::sealed::open_any(path).map_err(|e| (None, e.sentence().to_string()))?;
    let mut za = zip::ZipArchive::new(file).map_err(|e| (None, err(e)))?;
    if za.len() > MOST_ENTRIES {
        return Err((None, TOO_MANY_ENTRIES.into()));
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
        let mut f = za.by_index(i).map_err(|e| fail(err(e)))?;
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
            let n = std::io::copy(&mut std::io::Read::take(&mut f, left.saturating_add(1)), &mut w).map_err(|e| fail(err(e)))?;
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
