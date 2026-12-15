//! Tests of putting files under a name: a rename that only changes capitals. It may never write over
//! another file.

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
