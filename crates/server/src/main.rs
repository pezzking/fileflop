//! Fileflop's server: holds the files, answers the page's questions, serves the page and the sharing links.
//!
//!   fileflop             serve (FILEFLOP_ADDR, default 0.0.0.0:8080)
//!   fileflop --health    ask the server on this machine whether it's well (for the image's health check)
//!   fileflop --version
//!   fileflop --decrypt --key-file <key file> <from> <to>   readable copies of encrypted files, with no
//!                        server running (see `sealed.rs`)
//!   fileflop --screenshot <file.png>   a picture of the page with the sample files, then exit
//!                        (for checking how it looks; not in the image, see `picture.rs`)
//!
//! Settings come from the environment: FILEFLOP_DATA (where everything is kept), FILEFLOP_ADDR,
//! FILEFLOP_WEB (the page's files), FILEFLOP_EDITORS (the editors that come with the image), FILEFLOP_CRAFTS
//! (their command-line programs, for agents), FILEFLOP_PUBLIC_URL (the address people use) and
//! FILEFLOP_ADMIN_PASSWORD (only read while nobody has an account), and sign-in, e-mail, sections and mounts
//! (FILEFLOP_OIDC_…, _LDAP_…, _MAIL_…, _SECTION_<n>_…, _MOUNT_<n>_…; see env.rs).

mod accounts;
mod api;
mod authors;
mod ca;
mod collection_share;
mod collections;
mod comments;
mod control;
mod convert;
mod converted;
mod demo;
mod door;
mod performance;
mod listing;
mod download;
mod env;
mod export;
mod editor_names;
mod editors;
mod fields;
mod ftp;
mod homes;
mod http;
mod keys;
mod live;
mod ldap;
mod log;
mod mail;
// Mail files (.eml) read for the viewer (plan 056).
mod mail_file;
mod mcp;
mod mount_edit;
mod meaning;
mod newer;
mod nfs;
mod oidc;
mod opens;
mod ops;
mod pad_share;
mod pads;
mod parts;
mod remote;
mod room;
#[cfg(feature = "picture")]
mod picture;
mod playable;
/// The stand-in for a craft's program, for the tests: not in the image.
#[cfg(debug_assertions)]
#[path = "../tests/crafts/stand_in.rs"]
mod samplecraft;
mod search;
mod s3;
mod sealed;
mod sessions;
mod share;
mod sharing;
mod smb;
mod starred;
mod stop;
mod store;
mod sync;
// Tar files and single packed files, listed and unpacked (plan 056).
mod tarball;
mod tab_icon;
mod thumbs;
mod tickets;
mod usage;
mod upload_pieces;
mod users;

#[cfg(test)]
mod forgood_tests;
#[cfg(test)]
mod notes_tests;
#[cfg(test)]
mod ops_tests;
#[cfg(test)]
mod sealed_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unzip_password_tests;
#[cfg(test)]
mod room_tests;
#[cfg(test)]
mod upload_pieces_tests;
#[cfg(test)]
mod words_tests;

pub use fileflop_shared::{logo, model, stl};

use std::path::Path;

/// Loads the notes of a place (stars, tags, links, the trash), lets `change` change them, and saves them.
/// One change to the notes of a place at a time, so two requests never overwrite each other's change;
/// the notes of other places don't wait (`store::lock_file`). Nothing slow should be done inside `change`.
/// Refused, without calling `change`, when the notes are there and can't be read: they are never written
/// over. An error too when they couldn't be saved (then what `change` did on the disk isn't noted).
pub fn with_meta<R>(home: &Path, change: impl FnOnce(&mut store::Meta) -> R) -> Result<R, String> {
    let file = store::Meta::file_of(home);
    let _one = store::lock_file(&file);
    let mut meta = store::Meta::load_checked(home).map_err(|e| {
        eprintln!("fileflop: {} {e}; it is left as it is and nothing is written over it", file.display());
        store::unreadable(NOTES)
    })?;
    let out = change(&mut meta);
    meta.save(home).map_err(|e| {
        eprintln!("fileflop: {} couldn't be written: {e}", file.display());
        format!("The notes of this place couldn't be saved: {e}")
    })?;
    Ok(out)
}

/// Whether the notes of a place can be changed now: asked before something is done on the disk that they
/// would have to follow (a rename, a delete).
pub fn notes_readable(home: &Path) -> Result<(), String> {
    store::Meta::load_checked(home).map(|_| ()).map_err(|e| {
        eprintln!("fileflop: {} {e}; it is left as it is and nothing is written over it", store::Meta::file_of(home).display());
        store::unreadable(NOTES)
    })
}

/// The words for what the notes of a place hold.
const NOTES: &str = "The notes of this place (stars, tags, sharing links, the trash)";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fileflop {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--health") {
        std::process::exit(if http::healthy() { 0 } else { 1 });
    }
    #[cfg(debug_assertions)]
    if args.iter().any(|a| a == "--samplecraft") {
        return samplecraft::speak();
    }
    if args.iter().any(|a| a == "--decrypt") {
        std::process::exit(sealed::tool(&args[1..]));
    }
    if let Some(at) = args.iter().position(|a| a == "--screenshot") {
        let Some(file) = args.get(at + 1) else {
            eprintln!("fileflop: --screenshot needs the name of the PNG file to save");
            std::process::exit(2);
        };
        match take_picture(file) {
            Ok(()) => {
                eprintln!("fileflop: picture saved: {file}");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("fileflop: no picture: {e}");
                std::process::exit(2);
            }
        }
    }
    if let Err(e) = stop::catch() {
        eprintln!("fileflop: {e}");
    }
    if let Err(e) = http::serve() {
        eprintln!("fileflop: {e}");
        std::process::exit(1);
    }
}

#[cfg(feature = "picture")]
fn take_picture(file: &str) -> Result<(), String> {
    picture::take(file)
}

#[cfg(not(feature = "picture"))]
fn take_picture(_file: &str) -> Result<(), String> {
    Err("this build can't take pictures (the image is built without the window code). Use a build made with `cargo build`.".into())
}
