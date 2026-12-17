//! Tests of unzipping zip files with a password (plan 045): AES-256 and the old ZipCrypto, right and wrong
//! password, nothing left behind, and a normal zip file as before.

use crate::ops;
use crate::tests::scratch;
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::unstable::write::FileOptionsExt;
use zip::write::SimpleFileOptions;

const PW: &str = "correct-horse-9";

#[derive(Clone, Copy)]
enum Lock {
    Aes,
    Old,
}

/// A zip file at `path` with `files`; those named in `locked` are locked with `PW` the way `how` says.
fn make(path: &Path, files: &[(&str, &str)], locked: &[&str], how: Lock) {
    let mut zw = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in files {
        let mut o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        if locked.contains(name) {
            o = match how {
                Lock::Aes => o.with_aes_encryption(zip::AesMode::Aes256, PW),
                Lock::Old => o.with_deprecated_encryption(PW.as_bytes()).unwrap(),
            };
        }
        zw.start_file(*name, o).unwrap();
        zw.write_all(text.as_bytes()).unwrap();
    }
    zw.finish().unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    v.sort();
    v
}

#[test]
fn a_locked_zip_needs_its_password_and_leaves_nothing_without_it() {
    for (how, tag) in [(Lock::Aes, "aes"), (Lock::Old, "old")] {
        let home = scratch(&format!("pw-{tag}"));
        let zip = home.join("Secret.zip");
        make(&zip, &[("a.txt", "alpha"), ("sub/b.txt", "beta")], &["a.txt", "sub/b.txt"], how);
        assert_eq!(ops::unzip_protected(&zip, None, None).unwrap_err(), ops::NEEDS_PASSWORD, "{tag}");
        assert_eq!(ops::unzip_protected(&zip, None, Some("not the one")).unwrap_err(), ops::WRONG_PASSWORD, "{tag}");
        assert_eq!(names(&home), ["Secret.zip"], "{tag}: nothing was left behind");
        let out = ops::unzip_protected(&zip, None, Some(PW)).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("a.txt")).unwrap(), "alpha", "{tag}");
        assert_eq!(std::fs::read_to_string(out.join("sub/b.txt")).unwrap(), "beta", "{tag}");
    }
}

#[test]
fn some_files_locked_and_some_not() {
    for how in [Lock::Aes, Lock::Old] {
        let home = scratch("pw-mixed");
        let zip = home.join("Mixed.zip");
        make(&zip, &[("open.txt", "plain words"), ("shut.txt", "hidden words")], &["shut.txt"], how);
        assert_eq!(ops::unzip_protected(&zip, None, None).unwrap_err(), ops::NEEDS_PASSWORD);
        assert_eq!(names(&home), ["Mixed.zip"]);
        let out = ops::unzip_protected(&zip, None, Some(PW)).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("open.txt")).unwrap(), "plain words");
        assert_eq!(std::fs::read_to_string(out.join("shut.txt")).unwrap(), "hidden words");
    }
}

#[test]
fn a_wrong_password_of_the_old_kind_never_leaves_a_half_unpacked_folder() {
    // The old kind can't tell a wrong password from the start in one of 256 tries: then the file comes out as
    // garbage and fails its check, and the folder is taken away again. Many tries meet both paths.
    let home = scratch("pw-old-many");
    let zip = home.join("Old.zip");
    let text = "the quick brown fox jumps over the lazy dog ".repeat(50);
    make(&zip, &[("one.txt", &text), ("two.txt", &text)], &["one.txt", "two.txt"], Lock::Old);
    for i in 0..400 {
        let r = ops::unzip_protected(&zip, None, Some(&format!("wrong-{i}")));
        assert_eq!(r.unwrap_err(), ops::WRONG_PASSWORD, "try {i}");
        assert_eq!(names(&home), ["Old.zip"], "try {i}: nothing left");
    }
}

#[test]
fn a_normal_zip_is_unchanged_and_a_password_given_for_it_is_ignored() {
    let home = scratch("pw-plain");
    let zip = home.join("Plain.zip");
    make(&zip, &[("x.txt", "ex")], &[], Lock::Aes);
    let out = ops::unzip_protected(&zip, None, None).unwrap();
    assert_eq!(std::fs::read_to_string(out.join("x.txt")).unwrap(), "ex");
    let out = ops::unzip_protected(&zip, None, Some("whatever")).unwrap();
    assert_eq!(std::fs::read_to_string(out.join("x.txt")).unwrap(), "ex");
}

#[test]
fn a_locked_zip_keeps_every_check_of_the_present_unzip() {
    let home = scratch("pw-checks");
    let zip = home.join("Checks.zip");
    make(&zip, &[("../../escaped.txt", "no"), ("x/.fileflop/meta.json", "{}"), ("fine.txt", "yes")], &["../../escaped.txt", "x/.fileflop/meta.json", "fine.txt"], Lock::Aes);
    let out = ops::unzip_protected(&zip, None, Some(PW)).unwrap();
    assert!(out.join("fine.txt").is_file());
    assert!(!out.join("x/.fileflop").exists());
    assert!(!home.join("escaped.txt").exists() && !home.parent().unwrap().join("escaped.txt").exists());
    // The room in a home counts what comes out.
    let big = home.join("Big.zip");
    make(&big, &[("big.txt", &"z".repeat(5000))], &["big.txt"], Lock::Aes);
    assert_eq!(ops::unzip_protected(&big, Some(1000), Some(PW)).unwrap_err(), ops::TOO_BIG);
    assert!(!home.join("Big").exists());
}

#[test]
fn the_password_is_in_no_debug_text_and_no_log_line() {
    use fileflop_shared::api::{Op, Secret};
    let op = Op::Unzip { path: PathBuf::from("/Secret.zip"), password: Some(Secret("hunter2-made-up".into())) };
    assert!(!format!("{op:?}").contains("hunter2"));
    // On the wire it is in the body; a request without it still reads.
    let json = serde_json::to_string(&op).unwrap();
    assert!(json.contains("hunter2-made-up"));
    let old: Op = serde_json::from_str(r#"{"Unzip":{"path":"/a.zip"}}"#).unwrap();
    assert!(matches!(old, Op::Unzip { password: None, .. }));
}
