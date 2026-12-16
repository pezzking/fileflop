//! Tests of putting files under a name: a rename that only changes capitals, and names that are taken
//! between choosing them and putting something there. Neither may ever write over another file.

use crate::ops;
use crate::tests::scratch;
use std::path::Path;

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    v.sort();
    v
}

/// "a.txt" to "A.txt": on a disk that ignores capitals it is the same file, and is renamed. On one that
/// doesn't (Linux, where the image runs), "A.txt" is another file, and it is never written over.
#[test]
fn a_rename_that_only_changes_capitals_never_writes_over_another_file() {
    let d = scratch("capitals");
    std::fs::write(d.join("a.txt"), "small a").unwrap();
    let ignores_capitals = d.join("A.txt").exists();
    if ignores_capitals {
        let new = ops::rename(&d.join("a.txt"), "A.txt").unwrap();
        assert_eq!(new, d.join("A.txt"));
        assert_eq!(names(&d), ["A.txt"]);
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "small a");
    } else {
        std::fs::write(d.join("A.txt"), "BIG A").unwrap();
        let e = ops::rename(&d.join("a.txt"), "A.txt").unwrap_err();
        assert!(e.contains("already exists"), "{e}");
        assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "small a");
        assert_eq!(std::fs::read_to_string(d.join("A.txt")).unwrap(), "BIG A");
        // Two names of one file (a hard link) are two names too.
        std::fs::remove_file(d.join("A.txt")).unwrap();
        std::fs::hard_link(d.join("a.txt"), d.join("A.txt")).unwrap();
        assert!(ops::rename(&d.join("a.txt"), "A.txt").is_err());
        assert_eq!(names(&d), ["A.txt", "a.txt"]);
    }
}

/// A file put under a name never replaces one that came there after the name was chosen: the answer is
/// "taken", and the file that came stays as it is. The same on a disk without second names of a file.
#[test]
fn a_name_taken_meanwhile_is_never_written_over() {
    let d = scratch("taken-meanwhile");
    for (how, place) in [("linked", ops::place_new as fn(&Path, &Path) -> Result<bool, String>), ("unlinked", ops::place_new_unlinked)] {
        let tmp = d.join(format!("incoming-{how}"));
        let to = d.join(format!("Report {how}.pdf"));
        std::fs::write(&tmp, "NEW").unwrap();
        std::fs::write(&to, "CAME MEANWHILE").unwrap();
        assert!(!place(&tmp, &to).unwrap(), "{how}: taken");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "CAME MEANWHILE", "{how}");
        assert!(tmp.exists(), "{how}: still there to be put elsewhere");
        let free = d.join(format!("Report {how} (2).pdf"));
        assert!(place(&tmp, &free).unwrap(), "{how}: free");
        assert_eq!(std::fs::read_to_string(&free).unwrap(), "NEW", "{how}");
        assert!(!tmp.exists(), "{how}");
    }
}

/// Many uploads (or pasted pictures, or copies) of the same name into one folder at once: each gets a name
/// of its own, and none is lost.
#[test]
fn files_of_the_same_name_arriving_at_once_all_stay() {
    let d = scratch("at-once");
    let dir = d.join("Inbox");
    std::fs::create_dir_all(&dir).unwrap();
    let src = d.join("Source");
    std::fs::create_dir_all(&src).unwrap();
    const N: usize = 24;
    for round in 0..20 {
        let start = std::sync::Barrier::new(N * 2);
        std::thread::scope(|sc| {
            for i in 0..N {
                let (tmp, start, dir) = (d.join(format!("up-{round}-{i}")), &start, &dir);
                std::fs::write(&tmp, format!("upload {round} {i}")).unwrap();
                sc.spawn(move || {
                    start.wait();
                    ops::place_written(&tmp, dir, &format!("Pasted picture {round}.png")).unwrap();
                });
                let from = src.join(format!("{round}-{i}")).join(format!("Copied {round}.txt"));
                std::fs::create_dir_all(from.parent().unwrap()).unwrap();
                std::fs::write(&from, format!("copy {round} {i}")).unwrap();
                let within = d.clone();
                sc.spawn(move || {
                    start.wait();
                    ops::copy_into(&from, dir, &within).unwrap();
                });
            }
        });
        for (what, kind) in [("upload", "Pasted picture"), ("copy", "Copied")] {
            let mut held: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{kind} {round}"))).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
            held.sort();
            let mut all: Vec<String> = (0..N).map(|i| format!("{what} {round} {i}")).collect();
            all.sort();
            assert_eq!(held, all, "round {round}: every {what} is there once");
        }
    }
}
