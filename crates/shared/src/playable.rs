//! Playable copies (plan 055): a video or sound file the browser can't play is made into an MP4 (H.264 and AAC,
//! at most 720 lines high; sound alone as AAC) by ffmpeg on the server, kept in the server's own cache, and
//! played from there. `/api/playable` (GET: how it stands; POST: make it) and `/api/playable/file` (the copy)
//! name the original by its place and path, like every other route; the original is never changed.

use serde::{Deserialize, Serialize};

/// How the playable copy of one file stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Making {
    /// There is none, and none is being made.
    #[default]
    Not,
    /// It is being made now.
    Making,
    /// It is there: `/api/playable/file` sends it.
    Ready,
    /// Making it failed (`said` says why); it may be asked again.
    Failed,
}

/// The answer of `/api/playable`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playable {
    /// Whether this server can make one of this file (ffmpeg is there and allowed, the file is a video or sound
    /// file, not encrypted, not too big). When not, `said` says why.
    #[serde(default)]
    pub can: bool,
    #[serde(default)]
    pub state: Making,
    /// How far it is, 0 to 1, while it is being made; None when that isn't known (yet).
    #[serde(default)]
    pub done: Option<f32>,
    /// Why it can't be made, or why making it failed (the server's words).
    #[serde(default)]
    pub said: String,
}

/// The biggest original a playable copy is made of, in bytes.
pub const SOURCE_MOST: u64 = 8 * 1024 * 1024 * 1024;
