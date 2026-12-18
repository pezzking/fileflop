//! The archives Fileflop lists and unpacks itself (plan 056): zips, tar files (plain, gzip, bzip2, xz) and a
//! single file packed with gzip, bzip2 or xz. Known by the whole name, since `a.tar.gz` ends in `gz`.

/// How an archive is packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packed {
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    /// One file packed with gzip, bzip2 or xz.
    Gz,
    Bz2,
    Xz,
}

/// How a file of this name is packed, when Fileflop can read it.
pub fn packed_of(name: &str) -> Option<Packed> {
    let n = name.to_lowercase();
    let ends = |e: &str| n.len() > e.len() && n.ends_with(e);
    Some(if ends(".zip") {
        Packed::Zip
    } else if ends(".tar") {
        Packed::Tar
    } else if ends(".tar.gz") || ends(".tgz") {
        Packed::TarGz
    } else if ends(".tar.bz2") {
        Packed::TarBz2
    } else if ends(".tar.xz") {
        Packed::TarXz
    } else if ends(".gz") {
        Packed::Gz
    } else if ends(".bz2") {
        Packed::Bz2
    } else if ends(".xz") {
        Packed::Xz
    } else {
        return None;
    })
}

/// Whether the viewer lists what it holds (and it can be unpacked).
pub fn listed(name: &str) -> bool {
    packed_of(name).is_some()
}

/// The name of what an archive unpacks to: the folder of a zip or tar file, the file of a single packed one
/// (`Photos.tar.gz` gives `Photos`, `notes.txt.gz` gives `notes.txt`).
pub fn stem(name: &str) -> String {
    let n = name.to_lowercase();
    let cut = [".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".tar", ".zip", ".gz", ".bz2", ".xz"].iter().find(|e| n.len() > e.len() && n.ends_with(*e)).map(|e| e.len()).unwrap_or(0);
    // (The ending is ASCII, so the cut is on a letter's edge.)
    let keep = name.len().saturating_sub(cut);
    let s = name.get(..keep).unwrap_or(name).trim();
    if s.is_empty() || s == "." || s == ".." {
        "Unpacked".to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_known_by_their_whole_name() {
        assert_eq!(packed_of("a.ZIP"), Some(Packed::Zip));
        assert_eq!(packed_of("Photos.tar.gz"), Some(Packed::TarGz));
        assert_eq!(packed_of("x.tgz"), Some(Packed::TarGz));
        assert_eq!(packed_of("x.tar.bz2"), Some(Packed::TarBz2));
        assert_eq!(packed_of("x.tar.xz"), Some(Packed::TarXz));
        assert_eq!(packed_of("notes.txt.gz"), Some(Packed::Gz));
        assert_eq!(packed_of("a.bz2"), Some(Packed::Bz2));
        assert_eq!(packed_of("a.7z"), None);
        assert_eq!(packed_of(".gz"), None);
        assert_eq!(stem("Photos.tar.gz"), "Photos");
        assert_eq!(stem("notes.txt.gz"), "notes.txt");
        assert_eq!(stem("Ünïcode.TGZ"), "Ünïcode");
        assert_eq!(stem("..tar"), "Unpacked");
    }
}
