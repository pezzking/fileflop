//! Tar files (plain, gzip, bzip2, xz) and single files packed with gzip, bzip2 or xz (plan 056): listed for the
//! viewer and unpacked next to themselves with the same care as zips (`ops::unzip_protected`). The tar headers
//! are read here, by hand, so every size is bounded: a long name is at most `MOST_NAME`, extended headers at
//! most `MOST_EXTENDED`, and all that is read passes `Capped` (bytes and time). Names are untrusted: an entry
//! whose name is absolute, holds `..`, a part Fileflop refuses or one of its own is left out, links, devices
//! and pipes are never made, only folders and regular files, inside a new folder.

use crate::ops;
use fileflop_shared::archive::{packed_of, stem, Packed};
use fileflop_shared::model;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A long name (GNU), at most.
const MOST_NAME: u64 = 64 * 1024;
/// An extended (pax) header, at most.
const MOST_EXTENDED: u64 = 1024 * 1024;
/// Listing stops after this long (what was found is shown).
const LIST_TIME: Duration = Duration::from_secs(15);
/// Listing reads at most this much unpacked.
const LIST_BYTES: u64 = 16 << 30;
/// Unpacking stops after this long, and what was made is removed.
const UNPACK_TIME: Duration = Duration::from_secs(600);
pub const TOO_SLOW: &str = "Unpacking it took too long. Nothing was unpacked.";
pub const NOT_TAR: &str = "This archive can't be read. It may be damaged, or not what its name says.";

/// Whether Fileflop lists and unpacks it here (a zip is `ops`'s).
pub fn is_tar_kind(name: &str) -> bool {
    packed_of(name).is_some_and(|p| p != Packed::Zip)
}

/// Reading that stops past a number of bytes or a moment, with an error saying which.
struct Capped<R> {
    inner: R,
    left: u64,
    until: Instant,
    too_much: &'static str,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if Instant::now() > self.until {
            return Err(io::Error::new(io::ErrorKind::TimedOut, TOO_SLOW));
        }
        if self.left == 0 {
            return Err(io::Error::other(self.too_much));
        }
        let most = buf.len().min(self.left.min(usize::MAX as u64) as usize);
        let n = self.inner.read(&mut buf[..most])?;
        self.left -= n as u64;
        Ok(n)
    }
}

/// The bytes a thread unpacks (xz), handed over in pieces.
struct Chan {
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    piece: Vec<u8>,
    at: usize,
    failed: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl Read for Chan {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at >= self.piece.len() {
            match self.rx.recv() {
                Ok(p) => {
                    self.piece = p;
                    self.at = 0;
                }
                Err(_) => {
                    return match self.failed.lock().unwrap().take() {
                        Some(e) => Err(io::Error::new(io::ErrorKind::InvalidData, e)),
                        None => Ok(0),
                    };
                }
            }
        }
        let n = buf.len().min(self.piece.len() - self.at);
        buf[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

struct ChanWriter(std::sync::mpsc::SyncSender<Vec<u8>>);

impl Write for ChanWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.send(buf.to_vec()).map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "stopped"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What a packed file holds, unpacked as it is read. (`file`: the file's bytes, a sealed one opened.)
fn unpacked(file: impl Read + Send + 'static, packed: Packed) -> Box<dyn Read> {
    match packed {
        Packed::Tar | Packed::Zip => Box::new(file),
        Packed::TarGz | Packed::Gz => Box::new(flate2::read::MultiGzDecoder::new(BufReader::new(file))),
        Packed::TarBz2 | Packed::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(BufReader::new(file))),
        Packed::TarXz | Packed::Xz => {
            // (The xz reader writes what it unpacks: a thread of its own, its output read here as it comes.)
            let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(8);
            let failed = std::sync::Arc::new(std::sync::Mutex::new(None));
            let said = failed.clone();
            std::thread::spawn(move || {
                let mut input = BufReader::new(file);
                let mut out = io::BufWriter::with_capacity(256 * 1024, ChanWriter(tx));
                let r = lzma_rs::xz_decompress(&mut input, &mut out).map_err(|e| e.to_string()).and_then(|_| out.flush().map_err(|e| e.to_string()));
                if let Err(e) = r {
                    if !e.contains("stopped") {
                        *said.lock().unwrap() = Some(e);
                    }
                }
            });
            Box::new(Chan { rx, piece: Vec::new(), at: 0, failed })
        }
    }
}

fn open(path: &Path, bytes: u64, time: Duration, too_much: &'static str) -> Result<(Capped<Box<dyn Read>>, u64, Packed), String> {
    let name = model::shown_name(path);
    let packed = packed_of(&name).filter(|p| *p != Packed::Zip).ok_or(NOT_TAR)?;
    let (file, len) = crate::sealed::open_any(path).map_err(|e| e.sentence().to_string())?;
    Ok((Capped { inner: unpacked(file, packed), left: bytes, until: Instant::now() + time, too_much }, len, packed))
}

/// One entry of a tar file, as its header says.
struct Entry {
    name: String,
    size: u64,
    kind: u8,
}

/// Reads tar headers one by one; the data of each is read or skipped before the next.
struct Tar<R> {
    r: R,
    /// Bytes of the current entry's data not read yet, and the padding after it.
    left: u64,
    pad: u64,
    started: bool,
}

fn octal(field: &[u8]) -> Option<u64> {
    // (Base 256, for big sizes: the first byte's high bit.)
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        let mut n: u64 = (field[0] & 0x7f) as u64;
        for &b in &field[1..] {
            n = n.checked_mul(256)?.checked_add(b as u64)?;
        }
        return Some(n);
    }
    let s: String = field.iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
    let s = s.trim();
    if s.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(s, 8).ok()
}

fn text_of(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

impl<R: Read> Tar<R> {
    fn new(r: R) -> Tar<R> {
        Tar { r, left: 0, pad: 0, started: false }
    }

    fn skip(&mut self, n: u64) -> io::Result<()> {
        let got = io::copy(&mut (&mut self.r).take(n), &mut io::sink())?;
        if got < n {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, NOT_TAR));
        }
        Ok(())
    }

    /// The data of the current entry, read whole into memory (only for the small special entries).
    fn small_data(&mut self, most: u64) -> io::Result<Vec<u8>> {
        if self.left > most {
            return Err(io::Error::new(io::ErrorKind::InvalidData, NOT_TAR));
        }
        let mut v = Vec::with_capacity(self.left as usize);
        (&mut self.r).take(self.left).read_to_end(&mut v)?;
        if (v.len() as u64) < self.left {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, NOT_TAR));
        }
        self.left = 0;
        Ok(v)
    }

    /// The next entry (a folder, a file, or another kind), with long names and pax names and sizes taken in.
    fn next(&mut self) -> io::Result<Option<Entry>> {
        let mut long_name: Option<String> = None;
        let mut pax_name: Option<String> = None;
        let mut pax_size: Option<u64> = None;
        loop {
            // What is left of the one before.
            let rest = self.left + self.pad;
            self.skip(rest)?;
            self.left = 0;
            self.pad = 0;
            let mut h = [0u8; 512];
            let mut got = 0;
            while got < 512 {
                let n = self.r.read(&mut h[got..])?;
                if n == 0 {
                    break;
                }
                got += n;
            }
            if got == 0 && self.started {
                return Ok(None);
            }
            if got < 512 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, NOT_TAR));
            }
            if h.iter().all(|&b| b == 0) {
                // (The end: two empty blocks; one is taken as enough.)
                return if self.started { Ok(None) } else { Err(io::Error::new(io::ErrorKind::InvalidData, NOT_TAR)) };
            }
            let sum: u64 = h.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { b' ' as u64 } else { b as u64 }).sum();
            if octal(&h[148..156]) != Some(sum) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, NOT_TAR));
            }
            self.started = true;
            let size = octal(&h[124..136]).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, NOT_TAR))?;
            let kind = h[156];
            self.left = size;
            self.pad = (512 - size % 512) % 512;
            match kind {
                b'L' => long_name = Some(text_of(&self.small_data(MOST_NAME)?)),
                b'x' => {
                    let data = self.small_data(MOST_EXTENDED)?;
                    // Records: "<length> key=value\n".
                    for rec in String::from_utf8_lossy(&data).split('\n') {
                        let Some((_, kv)) = rec.split_once(' ') else { continue };
                        if let Some(v) = kv.strip_prefix("path=") {
                            pax_name = Some(v.to_string());
                        } else if let Some(v) = kv.strip_prefix("size=") {
                            pax_size = v.trim().parse().ok();
                        }
                    }
                }
                // (Global extended headers and long link names: not needed.)
                b'g' | b'K' => self.skip_current()?,
                _ => {
                    let size = pax_size.unwrap_or(size);
                    self.left = size;
                    self.pad = (512 - size % 512) % 512;
                    let name = match (pax_name, long_name) {
                        (Some(n), _) | (None, Some(n)) => n,
                        _ => {
                            let (name, prefix) = (text_of(&h[0..100]), text_of(&h[345..500]));
                            if &h[257..262] == b"ustar" && !prefix.is_empty() {
                                format!("{prefix}/{name}")
                            } else {
                                name
                            }
                        }
                    };
                    return Ok(Some(Entry { name, size, kind }));
                }
            }
        }
    }

    fn skip_current(&mut self) -> io::Result<()> {
        let n = self.left;
        self.left = 0;
        self.skip(n)
    }
}

fn is_dir(e: &Entry) -> bool {
    e.kind == b'5' || (matches!(e.kind, b'0' | 0) && e.name.ends_with('/'))
}

fn is_file(e: &Entry) -> bool {
    matches!(e.kind, b'0' | 0 | b'7') && !e.name.ends_with('/')
}

/// The parts of an entry's name when it may be made inside the new folder: None for an absolute name, `..`, a
/// part Fileflop refuses (`ops::valid_name`: its own names, `/`, `\`, `:`) or a control letter.
fn safe_parts(name: &str) -> Option<Vec<String>> {
    if name.starts_with('/') || name.chars().any(char::is_control) {
        return None;
    }
    let mut parts = Vec::new();
    for p in name.split('/') {
        if p.is_empty() || p == "." {
            continue;
        }
        if ops::valid_name(p).is_err() || p != p.trim() {
            return None;
        }
        parts.push(p.to_string());
    }
    (!parts.is_empty()).then_some(parts)
}

/// What a tar file (or a single packed file) holds: (name, size, is a folder), at most `cap` of them. Names
/// are only shown.
pub fn list(path: &Path, cap: usize) -> Result<Vec<(String, u64, bool)>, String> {
    let (reader, _, packed) = open(path, LIST_BYTES, LIST_TIME, "too big")?;
    if matches!(packed, Packed::Gz | Packed::Bz2 | Packed::Xz) {
        let mut r = reader;
        // (Its size is what comes out, counted while there is time.)
        let n = io::copy(&mut r, &mut io::sink());
        let size = match n {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::TimedOut || e.to_string() == "too big" => LIST_BYTES - r.left,
            Err(e) => return Err(e.to_string()),
        };
        return Ok(vec![(stem(&model::shown_name(path)), size, false)]);
    }
    let mut tar = Tar::new(reader);
    let mut out = Vec::new();
    loop {
        match tar.next() {
            Ok(Some(e)) => {
                if is_dir(&e) || is_file(&e) {
                    out.push((e.name.clone(), if is_dir(&e) { 0 } else { e.size }, is_dir(&e)));
                }
                if out.len() >= cap {
                    break;
                }
            }
            Ok(None) => break,
            // (Out of time or bytes: what was found so far.)
            Err(e) if !out.is_empty() && (e.kind() == io::ErrorKind::TimedOut || e.to_string() == "too big") => break,
            Err(e) if out.is_empty() => return Err(if e.kind() == io::ErrorKind::TimedOut { TOO_SLOW.into() } else { e.to_string() }),
            Err(_) => break,
        }
    }
    Ok(out)
}

/// Unpacks a tar file into a new folder next to it (or a single packed file into a file next to it), writing
/// at most `most` bytes (the room left); past that, or any limit of `ops`, nothing stays. The folder or file made.
pub fn unpack(path: &Path, most: Option<u64>) -> Result<PathBuf, String> {
    let mut made: Option<PathBuf> = None;
    let r = unpack_into(path, most, &mut made);
    if r.is_err() {
        if let Some(m) = made {
            if m.is_dir() {
                let _ = std::fs::remove_dir_all(&m);
            } else {
                let _ = std::fs::remove_file(&m);
            }
        }
    }
    r
}

fn unpack_into(path: &Path, most: Option<u64>, made: &mut Option<PathBuf>) -> Result<PathBuf, String> {
    let parent = path.parent().ok_or("no folder")?.to_path_buf();
    let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let (limit, past_it) = ops::unpack_limit(len, &parent, most);
    // (What is read may be a little more than what is written: the headers.)
    let (reader, _, packed) = open(path, limit.saturating_add(limit / 8).saturating_add(1 << 20), UNPACK_TIME, past_it)?;
    let shown = stem(&model::shown_name(path));
    let said = |e: io::Error| -> String {
        let s = e.to_string();
        if s == past_it || s == TOO_SLOW { s } else if e.kind() == io::ErrorKind::InvalidData || e.kind() == io::ErrorKind::UnexpectedEof { NOT_TAR.to_string() } else { s }
    };
    if matches!(packed, Packed::Gz | Packed::Bz2 | Packed::Xz) {
        // One file: beside the packed one, under a free name.
        let name = if ops::valid_name(&shown).is_ok() { shown } else { "Unpacked".to_string() };
        let dest = crate::sealed::target(&ops::free_path(&parent, &name))?;
        ops::allowed_at(&dest)?;
        *made = Some(dest.clone());
        let mut w = crate::sealed::create(&dest, &dest)?;
        let n = io::copy(&mut reader.take(limit.saturating_add(1)), &mut w).map_err(said)?;
        w.finish().map_err(|e| e.to_string())?;
        crate::sealed::settle(&dest);
        if n > limit {
            return Err(past_it.into());
        }
        return Ok(dest);
    }
    let dest = ops::free_path(&parent, &shown);
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    *made = Some(dest.clone());
    let mut tar = Tar::new(reader);
    let (mut written, mut count) = (0u64, 0usize);
    while let Some(e) = tar.next().map_err(said)? {
        count += 1;
        if count > ops::MOST_ENTRIES {
            return Err(ops::TOO_MANY_ENTRIES.into());
        }
        // (Links, devices and pipes are never made; a name that could leave the folder is left out.)
        if !(is_dir(&e) || is_file(&e)) {
            continue;
        }
        let Some(parts) = safe_parts(&e.name) else { continue };
        if parts.len() > ops::MOST_DEPTH {
            return Err(ops::TOO_DEEP.into());
        }
        let mut out = dest.clone();
        for p in &parts {
            out.push(p);
            ops::allowed_at(&out)?;
        }
        if is_dir(&e) {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // (The same name twice: the later one is left out, as nothing is written over.)
        if std::fs::symlink_metadata(&out).is_ok() {
            continue;
        }
        let out = crate::sealed::target(&out)?;
        let mut w = crate::sealed::create(&out, &out)?;
        let left = limit.saturating_sub(written);
        let take = e.size.min(left.saturating_add(1));
        let n = io::copy(&mut (&mut tar.r).take(take), &mut w).map_err(said)?;
        tar.left = e.size - n.min(e.size);
        w.finish().map_err(|e| e.to_string())?;
        crate::sealed::settle(&out);
        written += n;
        if n > left {
            return Err(past_it.into());
        }
        if n < take {
            return Err(NOT_TAR.into());
        }
    }
    Ok(dest)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tar header and data, made here (no tar program needed).
    fn entry(name: &str, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut h = [0u8; 512];
        h[..name.len().min(100)].copy_from_slice(&name.as_bytes()[..name.len().min(100)]);
        h[100..107].copy_from_slice(b"0000644");
        h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        h[136..147].copy_from_slice(b"00000000000");
        h[156] = kind;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        let mut out = h.to_vec();
        out.extend_from_slice(data);
        out.resize(out.len() + (512 - data.len() % 512) % 512, 0);
        out
    }

    fn tar_of(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut out: Vec<u8> = entries.concat();
        out.extend_from_slice(&[0u8; 1024]);
        out
    }

    fn scratch() -> PathBuf {
        let d = std::env::temp_dir().join(format!("fileflop-tar-{}-{}", std::process::id(), crate::accounts::new_id("t")));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn gz(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn a_tar_lists_and_unpacks_only_what_stays_inside() {
        let d = scratch();
        let long = format!("{}/deep.txt", "long".repeat(40));
        let t = tar_of(&[
            entry("Photos/", b'5', b""),
            entry("Photos/a.txt", b'0', b"alpha"),
            entry("../escape.txt", b'0', b"out"),
            entry("/etc/abs.txt", b'0', b"abs"),
            entry("Photos/link", b'2', b""),
            entry("Photos/.fileflop", b'0', b"notes"),
            entry("././@LongLink", b'L', long.as_bytes()),
            entry("ignored", b'0', b"long name"),
            entry("dev", b'3', b""),
        ]);
        std::fs::write(d.join("Set.tar"), &t).unwrap();
        std::fs::write(d.join("Set.tar.gz"), gz(&t)).unwrap();
        for name in ["Set.tar", "Set.tar.gz"] {
            let listed = list(&d.join(name), 100).unwrap();
            let names: Vec<&str> = listed.iter().map(|x| x.0.as_str()).collect();
            assert!(names.contains(&"Photos/a.txt") && names.contains(&long.as_str()) && !names.contains(&"dev") && !names.contains(&"Photos/link"), "{names:?}");
        }
        let out = unpack(&d.join("Set.tar.gz"), None).unwrap();
        assert_eq!(out, d.join("Set"));
        assert_eq!(std::fs::read(out.join("Photos/a.txt")).unwrap(), b"alpha");
        assert_eq!(std::fs::read(out.join(&long)).unwrap(), b"long name");
        assert!(!d.join("escape.txt").exists() && !out.join("escape.txt").exists() && !out.join("etc").exists());
        assert!(!out.join("Photos/link").exists() && !out.join("Photos/.fileflop").exists() && !out.join("dev").exists());
        // Again: a second folder, never written over.
        assert_eq!(unpack(&d.join("Set.tar"), None).unwrap(), d.join("Set (2)"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn single_packed_files_and_bzip2_and_xz() {
        let d = scratch();
        std::fs::write(d.join("notes.txt.gz"), gz(b"hello")).unwrap();
        assert_eq!(list(&d.join("notes.txt.gz"), 10).unwrap(), [("notes.txt".to_string(), 5, false)]);
        let out = unpack(&d.join("notes.txt.gz"), None).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"hello");
        let t = tar_of(&[entry("x.txt", b'0', b"xx")]);
        let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        bz.write_all(&t).unwrap();
        std::fs::write(d.join("b.tar.bz2"), bz.finish().unwrap()).unwrap();
        assert_eq!(list(&d.join("b.tar.bz2"), 10).unwrap(), [("x.txt".to_string(), 2, false)]);
        let mut xz = Vec::new();
        lzma_rs::xz_compress(&mut io::Cursor::new(&t), &mut xz).unwrap();
        std::fs::write(d.join("c.tar.xz"), &xz).unwrap();
        assert_eq!(list(&d.join("c.tar.xz"), 10).unwrap(), [("x.txt".to_string(), 2, false)]);
        assert_eq!(std::fs::read(unpack(&d.join("c.tar.xz"), None).unwrap().join("x.txt")).unwrap(), b"xx");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn bombs_broken_and_odd_archives_leave_nothing() {
        let d = scratch();
        // A bomb: much more unpacked than the room there is.
        let big = vec![0u8; 3_000_000];
        std::fs::write(d.join("bomb.tar.gz"), gz(&tar_of(&[entry("zeros", b'0', &big)]))).unwrap();
        assert_eq!(unpack(&d.join("bomb.tar.gz"), Some(1_000_000)).unwrap_err(), ops::TOO_BIG);
        assert!(!d.join("bomb").exists());
        std::fs::write(d.join("zeros.gz"), gz(&big)).unwrap();
        assert_eq!(unpack(&d.join("zeros.gz"), Some(1_000_000)).unwrap_err(), ops::TOO_BIG);
        assert!(!d.join("zeros").exists());
        // Broken: not a tar, cut short, a long name too long, garbage after gzip.
        for (name, bytes) in [
            ("junk.tar", b"this is not a tar file at all".repeat(40)),
            ("cut.tar", tar_of(&[entry("a.txt", b'0', &[1u8; 2000])])[..1000].to_vec()),
            ("huge-name.tar", { let mut h = entry("././@LongLink", b'L', b""); h[124..135].copy_from_slice(b"77777777777"); let sum: u32 = { h[148..156].copy_from_slice(b"        "); h[..512].iter().map(|&b| b as u32).sum() }; h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes()); h }),
            ("bad.tar.gz", b"\x1f\x8b\x08\x00garbage".to_vec()),
            ("bad.tar.xz", b"\xfd7zXZ\x00garbage".to_vec()),
            ("empty.tar", Vec::new()),
        ] {
            std::fs::write(d.join(name), &bytes).unwrap();
            assert!(unpack(&d.join(name), None).is_err(), "{name}");
            let _ = list(&d.join(name), 10);
            let stem = stem(name);
            assert!(!d.join(&stem).exists(), "{name} left {stem}");
        }
        // Too many entries.
        // (Pipes: counted, never made, so the test makes no 100,000 folders.)
        let many: Vec<Vec<u8>> = (0..ops::MOST_ENTRIES + 1).map(|i| entry(&format!("p{i}"), b'6', b"")).collect();
        std::fs::write(d.join("many.tar"), tar_of(&many)).unwrap();
        assert_eq!(unpack(&d.join("many.tar"), None).unwrap_err(), ops::TOO_MANY_ENTRIES);
        assert!(!d.join("many").exists());
        assert!(list(&d.join("many.tar"), 50).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_are_checked_part_by_part() {
        assert_eq!(safe_parts("a/./b/"), Some(vec!["a".to_string(), "b".to_string()]));
        for bad in ["/a", "../a", "a/../b", "a/.fileflop/x", "a\\b", "c:d", "a\nb", "", "./"] {
            assert_eq!(safe_parts(bad), None, "{bad}");
        }
    }

    /// Through the whole server: a tar.gz listed by `/api/zip` and unpacked by the operation "Unzip".
    pub(crate) fn tars_hold(port: u16, home: &str, session: &str) {
        use crate::tests::ask;
        use fileflop_shared::api::CHANGE_HEADER;
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
        let t = gz(&tar_of(&[entry("Kept/", b'5', b""), entry("Kept/a.txt", b'0', b"alpha"), entry("../out.txt", b'0', b"out")]));
        let (status, _, b) = ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=Kept.tar.gz"), &admin, &t);
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&b));
        let (status, _, b) = ask(port, "GET", &format!("/api/zip?root={home}&path=/Kept.tar.gz"), &[("Cookie", session)], b"");
        let listed: Vec<(String, u64, bool)> = serde_json::from_slice(&b).unwrap();
        assert!(status == 200 && listed.iter().any(|x| x.0 == "Kept/a.txt" && x.1 == 5), "{listed:?}");
        let (status, _, b) = ask(port, "POST", "/api/op", &admin, format!(r#"{{"root":"{home}","op":{{"Unzip":{{"path":"/Kept.tar.gz"}}}}}}"#).as_bytes());
        assert!(status == 200 && String::from_utf8_lossy(&b).contains("Unpacked into"), "{}", String::from_utf8_lossy(&b));
        let (status, _, b) = ask(port, "GET", &format!("/api/file?root={home}&path=/Kept/Kept/a.txt&mode=raw"), &[("Cookie", session)], b"");
        assert_eq!((status, b.as_slice()), (200, b"alpha".as_slice()));
        assert_eq!(ask(port, "GET", &format!("/api/file?root={home}&path=/out.txt&mode=raw"), &[("Cookie", session)], b"").0, 404);
    }
}
