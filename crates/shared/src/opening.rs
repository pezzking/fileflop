//! How a thing opens (plan 035): one rule for a double-click, Enter and the eye, used by the list, tiles,
//! columns, menus, the details panel, Starred, collections and the viewer.
//!
//! - A folder opens.
//! - Pictures, videos, sound, PDFs, text, code, Markdown, 3D models and zip files are looked at in the page.
//! - Word, Excel and PowerPoint files open in their editor when one is set up (and editing is on).
//! - Programs, installers, disk images and other archives are downloaded at once: the page can't show them,
//!   and a tab of the browser would only ask whether to save them.
//! - A name of no known kind is looked at: the viewer reads its start, and downloads it when it isn't text.

use crate::model::{ext_of, kind_of, Kind};

/// What a double-click on a thing does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Go into the folder.
    Folder,
    /// Look at it in the page.
    Look,
    /// Open it in its editor (a tab of its own).
    Edit,
    /// Download it at once (when the person may).
    Download,
}

/// Disk images: downloaded, never shown.
pub const DISK_IMAGES: &[&str] = &["dmg", "iso", "img"];

/// Endings of no kind of their own that are never text: downloaded at once.
const BINARY: &[&str] = &["bin"];

/// What a double-click on `name` does. `editor`: an editor is set up for it and editing in the browser is on.
pub fn opening(name: &str, is_dir: bool, editor: bool) -> Opening {
    if is_dir {
        return Opening::Folder;
    }
    let ext = ext_of(name);
    if BINARY.contains(&ext.as_str()) {
        return Opening::Download;
    }
    match kind_of(name, false) {
        Kind::Program => Opening::Download,
        // (A zip or tar file's list is shown, with "Unzip here" or "Unpack here"; the others the page can't read.)
        Kind::Archive if !crate::archive::listed(name) => Opening::Download,
        // (Also endings of no kind of their own that an editor takes: xlsm, xlsb, potx, ppsx, pot, pps.)
        Kind::Doc | Kind::Sheet | Kind::Slides | Kind::Other if editor => Opening::Edit,
        _ => Opening::Look,
    }
}

/// Whether "Open in a new tab" is offered: only for what a browser shows itself (pictures, videos, sound,
/// PDFs, text). Anything else would only ask there whether to save it.
pub fn in_tab(name: &str, is_dir: bool) -> bool {
    !is_dir && matches!(kind_of(name, false), Kind::Image | Kind::Video | Kind::Audio | Kind::Pdf | Kind::Text | Kind::Code)
}

/// Whether the first bytes of a file look like something other than text (a zero byte), for a name of no
/// known kind that the viewer read the start of.
pub fn looks_binary(start: &[u8]) -> bool {
    start.contains(&0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_installers_and_disk_images_are_downloaded() {
        for name in [
            "setup.exe", "Setup.EXE", "tool.msi", "lib.dll", "old.com", "saver.scr", "app.apk", "pkg.deb", "pkg.rpm", "Installer.pkg", "Disk.dmg", "linux.iso", "card.img", "Tool.AppImage", "firmware.bin", "app.jar",
            "a.msix", "a.appx", "c.7z", "d.rar", "f.xz", "g.tar.xz",
        ] {
            assert_eq!(opening(name, false, false), Opening::Download, "{name}");
            assert_eq!(opening(name, false, true), Opening::Download, "{name}, with an editor");
            assert!(!in_tab(name, false), "{name}: no new tab");
        }
    }

    /// Zips, tar files and single packed files are looked at: their list, and a button to unpack them.
    #[test]
    fn archives_fileflop_reads_are_looked_at() {
        for name in ["a.zip", "backup.tar", "backup.tar.gz", "b.tgz", "e.bz2", "notes.txt.gz"] {
            assert_eq!(opening(name, false, false), Opening::Look, "{name}");
        }
    }

    #[test]
    fn programs_have_a_kind_of_their_own() {
        for name in ["setup.exe", "tool.msi", "lib.dll", "old.com", "saver.scr", "app.apk", "pkg.deb", "pkg.rpm", "Installer.pkg", "Tool.AppImage", "app.jar"] {
            assert_eq!(kind_of(name, false), Kind::Program, "{name}");
        }
        assert_eq!(Kind::Program.label("setup.exe"), "EXE program");
        assert_eq!(Kind::Archive.label("linux.iso"), "ISO disk image");
        assert_eq!(Kind::Archive.label("b.zip"), "ZIP archive");
        // A batch file stays text, and is looked at.
        assert_eq!(kind_of("run.bat", false), Kind::Code);
        assert_eq!(opening("run.bat", false, false), Opening::Look);
    }

    #[test]
    fn what_the_page_shows_is_looked_at() {
        for name in ["a.png", "a.jpg", "a.heic", "a.svg", "a.mp4", "a.mp3", "a.pdf", "a.txt", "a.md", "a.rs", "a.json", "a.csv", "a.stl", "a.zip"] {
            assert_eq!(opening(name, false, false), Opening::Look, "{name}");
            assert_eq!(opening(name, false, true), Opening::Look, "{name}, with an editor");
        }
        for name in ["a.png", "a.mp4", "a.mp3", "a.pdf", "a.txt", "a.md", "a.rs"] {
            assert!(in_tab(name, false), "{name}");
        }
        for name in ["a.zip", "a.stl", "a.docx", "a.heic", "README", "a.xyz"] {
            assert!(!in_tab(name, false), "{name}");
        }
    }

    #[test]
    fn office_documents_open_in_their_editor_when_there_is_one() {
        for name in ["a.docx", "a.odt", "a.rtf", "a.xlsx", "a.ods", "a.pptx", "a.odp", "a.doc", "a.xls", "a.ppt", "a.xlsm", "a.xlsb", "a.potx", "a.ppsx", "a.pot", "a.pps"] {
            assert_eq!(opening(name, false, true), Opening::Edit, "{name}");
            assert_eq!(opening(name, false, false), Opening::Look, "{name}, without an editor");
        }
    }

    #[test]
    fn folders_open_whatever_their_name() {
        for name in ["Photos", "setup.exe", "a.docx", "a.zip", ""] {
            assert_eq!(opening(name, true, true), Opening::Folder, "{name}");
            assert!(!in_tab(name, true));
        }
    }

    #[test]
    fn names_without_an_ending_or_of_no_known_kind_are_looked_at_first() {
        for name in ["README", "Makefile", "LICENSE", ".gitignore", "notes.", "data.xyz", "photo.tar.unknown"] {
            assert_eq!(opening(name, false, false), Opening::Look, "{name}");
        }
        // (A table of plain text is looked at, also when an editor takes it.)
        assert_eq!(opening("a.csv", false, true), Opening::Look);
        assert!(looks_binary(b"MZ\x90\x00\x03"));
        assert!(!looks_binary(b"all: build\n\tcargo build\n"));
        assert!(!looks_binary(b""));
    }
}
