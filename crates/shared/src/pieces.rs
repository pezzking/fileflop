//! Uploads in pieces (plan 051): a file bigger than `FROM` goes up in pieces of `PIECE` bytes, through
//! `/api/upload/start`, `/piece`, `/finish` and `/drop`, and goes on where it stopped after a dropped connection
//! or a reload. What the server answers, and what the page sends next (`Pieces`), are here so both sides and
//! the tests read the same numbers.

use serde::{Deserialize, Serialize};

/// Files bigger than this go up in pieces; smaller ones in one request, as before.
pub const FROM: u64 = 32_000_000;
/// The size of a piece (the last one is smaller).
pub const PIECE: u64 = 16_000_000;
/// Seconds waited after a piece failed: one after the other, then the last one again and again.
pub const WAITS: [f64; 5] = [1.0, 2.0, 5.0, 10.0, 30.0];

/// What the server holds of an unfinished upload: its id, and how many bytes from the start it has. The answer
/// of `start` and of every `piece`; also of a piece sent at another offset (409), so the page goes on from there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub id: String,
    pub have: u64,
}

/// What the page does next for one file going up in pieces.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    /// Ask `start`: the upload's id and what the server has (at first, and after a failure).
    Start,
    /// Send the bytes from `at` to `to` (not including `to`).
    Piece { at: u64, to: u64 },
    /// All bytes are there: ask the server to put the file in place.
    Finish,
}

/// What happened to a request, as the page sorts it.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// It went through; for `start` and a piece, with what the server holds now.
    Held(Held),
    /// The server holds another amount than the page thought (409): go on from there.
    Behind(u64),
    /// The upload isn't there (any more): removed after days untouched, or cancelled elsewhere. Started anew.
    Gone,
    /// The connection broke, or the server or a proxy couldn't answer now: wait, then go on.
    Cut,
}

/// One file going up in pieces: what the page knows of it. Plain numbers, so it can be tried without a browser.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pieces {
    pub size: u64,
    /// The upload's id, once `start` gave one; None: `start` is asked (again).
    pub id: Option<String>,
    /// Bytes the server has, as last heard.
    pub have: u64,
    /// Failures in a row (they decide how long to wait).
    pub failed: usize,
    /// The last failure was while finishing: finishing is asked again with the same id, never a new upload.
    finishing: bool,
}

impl Pieces {
    pub fn new(size: u64) -> Pieces {
        Pieces { size, ..Default::default() }
    }

    /// What to send now.
    pub fn next(&self) -> Next {
        match &self.id {
            None => Next::Start,
            Some(_) if self.have >= self.size => Next::Finish,
            Some(_) => Next::Piece { at: self.have, to: (self.have + PIECE).min(self.size) },
        }
    }

    /// What was heard from the request `next` said to send.
    pub fn heard(&mut self, heard: Heard) {
        match heard {
            Heard::Held(h) => {
                self.id = Some(h.id);
                self.have = h.have.min(self.size);
                self.failed = 0;
                self.finishing = false;
            }
            Heard::Behind(have) => self.have = have.min(self.size),
            Heard::Gone => {
                // (Counted as a failure: a server that keeps losing it isn't asked again at once.)
                self.id = None;
                self.have = 0;
                self.failed += 1;
                self.finishing = false;
            }
            Heard::Cut => {
                self.finishing = self.id.is_some() && self.have >= self.size;
                if !self.finishing {
                    // What the server has is asked again: a piece cut off may have arrived in part.
                    self.id = None;
                }
                self.failed += 1;
            }
        }
    }

    /// Seconds to wait before the next request: none while all goes well.
    pub fn wait(&self) -> f64 {
        match self.failed {
            0 => 0.0,
            n => WAITS[(n - 1).min(WAITS.len() - 1)],
        }
    }

    /// The share the server has, as a whole percentage ("Going on at 62 %").
    pub fn percent(&self) -> u32 {
        if self.size == 0 {
            return 100;
        }
        (self.have as f64 * 100.0 / self.size as f64).floor() as u32
    }
}

/// Goes up in pieces: a file this big, sent to `/api/upload` (not to external storage, not pasted into a pad).
pub fn in_pieces(size: u64, url: &str) -> bool {
    size > FROM && url.starts_with("/api/upload?") && !url.contains("into=")
}

/// The address that starts (or finds again) the upload in pieces of the file `/api/upload?…` would have sent
/// whole: the same place, folder and name, with its size and when it was last changed on the computer.
pub fn start_url(upload_url: &str, size: u64, changed: u64) -> String {
    let query = upload_url.split_once('?').map(|(_, q)| q).unwrap_or("");
    format!("/api/upload/start?{query}&size={size}&changed={changed}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(id: &str, have: u64) -> Heard {
        Heard::Held(Held { id: id.into(), have })
    }

    #[test]
    fn a_file_goes_piece_by_piece_and_is_finished() {
        let mut p = Pieces::new(40_000_000);
        assert_eq!(p.next(), Next::Start);
        p.heard(held("u1", 0));
        assert_eq!(p.next(), Next::Piece { at: 0, to: PIECE });
        p.heard(held("u1", PIECE));
        assert_eq!(p.next(), Next::Piece { at: PIECE, to: 2 * PIECE });
        p.heard(held("u1", 2 * PIECE));
        assert_eq!(p.next(), Next::Piece { at: 2 * PIECE, to: 40_000_000 }, "the last piece is smaller");
        p.heard(held("u1", 40_000_000));
        assert_eq!((p.next(), p.wait(), p.percent()), (Next::Finish, 0.0, 100));
    }

    #[test]
    fn a_resumed_upload_goes_on_where_the_server_is() {
        let mut p = Pieces::new(100_000_000);
        p.heard(held("u1", 62_000_000));
        assert_eq!(p.next(), Next::Piece { at: 62_000_000, to: 78_000_000 });
        assert_eq!(p.percent(), 62);
        // A piece at the wrong offset: the server says what it has, and the page goes on from there.
        p.heard(Heard::Behind(70_000_000));
        assert_eq!(p.next(), Next::Piece { at: 70_000_000, to: 86_000_000 });
        p.heard(Heard::Behind(500_000_000));
        assert_eq!(p.have, 100_000_000, "never more than the file");
    }

    #[test]
    fn a_cut_piece_waits_longer_each_time_and_asks_start_again() {
        let mut p = Pieces::new(50_000_000);
        p.heard(held("u1", PIECE));
        let mut waits = Vec::new();
        for _ in 0..7 {
            p.heard(Heard::Cut);
            assert_eq!(p.next(), Next::Start, "what the server has is asked again");
            waits.push(p.wait());
        }
        assert_eq!(waits, [1.0, 2.0, 5.0, 10.0, 30.0, 30.0, 30.0]);
        // The connection is back: start finds the same upload with what arrived of the cut piece.
        p.heard(held("u1", PIECE + 3_000_000));
        assert_eq!((p.wait(), p.next()), (0.0, Next::Piece { at: PIECE + 3_000_000, to: 2 * PIECE + 3_000_000 }));
    }

    #[test]
    fn a_cut_finish_is_asked_again_with_the_same_id() {
        let mut p = Pieces::new(40_000_000);
        p.heard(held("u1", 40_000_000));
        p.heard(Heard::Cut);
        assert_eq!((p.next(), p.id.as_deref(), p.wait()), (Next::Finish, Some("u1"), 1.0));
        // Gone (removed meanwhile): started anew, after a wait.
        p.heard(Heard::Gone);
        assert_eq!((p.next(), p.have, p.wait()), (Next::Start, 0, 2.0));
    }

    #[test]
    fn only_big_files_into_places_go_in_pieces() {
        let up = "/api/upload?root=home-u1&dir=%2F&name=film.mov&notes=no";
        assert!(!in_pieces(FROM, up), "32 MB itself goes whole");
        assert!(in_pieces(FROM + 1, up));
        assert!(!in_pieces(FROM + 1, "/api/remote/upload?mount=m1&path=%2F&name=film.mov"));
        assert!(!in_pieces(FROM + 1, "/api/upload?root=home-u1&dir=%2F&into=scratchpad&name=a.png"));
        assert_eq!(start_url(up, 40_000_000, 1_700_000_000_000), "/api/upload/start?root=home-u1&dir=%2F&name=film.mov&notes=no&size=40000000&changed=1700000000000");
    }
}
