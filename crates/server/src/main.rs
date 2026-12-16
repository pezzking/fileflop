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
//! FILEFLOP_WEB (the page's files), FILEFLOP_EDITORS (the editors that come with the image),
//! FILEFLOP_PUBLIC_URL (the address people use) and
//! FILEFLOP_ADMIN_PASSWORD (only read while nobody has an account), and sign-in, e-mail, sections and mounts
//! (FILEFLOP_OIDC_…, _LDAP_…, _MAIL_…, _SECTION_<n>_…, _MOUNT_<n>_…; see env.rs).

mod accounts;
mod api;
mod collections;
mod comments;
mod control;
mod convert;
mod demo;
mod door;
mod download;
mod env;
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
mod mcp;
mod meaning;
mod newer;
mod nfs;
mod oidc;
mod ops;
mod pad_share;
mod pads;
mod remote;
#[cfg(feature = "picture")]
mod picture;
mod search;
mod s3;
mod sealed;
mod sessions;
mod share;
mod sharing;
mod smb;
mod starred;
mod store;
mod sync;
mod thumbs;
mod users;

#[cfg(test)]
mod forgood_tests;
#[cfg(test)]
mod sealed_tests;
#[cfg(test)]
mod tests;

pub use fileflop_shared::{logo, model, stl};

use std::path::Path;
use std::sync::Mutex;

/// One change to a folder's notes at a time (stars, tags, links, the trash), so two requests never
/// overwrite each other's change.
static META_LOCK: Mutex<()> = Mutex::new(());

/// Loads the notes of a folder, lets `change` change them, and saves them.
pub fn with_meta<R>(home: &Path, change: impl FnOnce(&mut store::Meta) -> R) -> R {
    let _guard = META_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut meta = store::Meta::load(home);
    let out = change(&mut meta);
    meta.save(home);
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fileflop {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--health") {
        std::process::exit(if http::healthy() { 0 } else { 1 });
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
