//! What Fileflop's server and its page both know: files and their kinds, the notes kept about them,
//! 3D models, and the messages between the two.

pub mod api;
pub mod archive;
pub mod collections;
pub mod columns;
pub mod comments;
pub mod encryption;
pub mod endings;
pub mod env;
pub mod fields;
pub mod logo;
pub mod mailfile;
pub mod meta;
pub mod model;
pub mod opening;
pub mod order;
pub mod pad;
// Uploads in pieces that go on where they stopped (plan 051).
pub mod pieces;
// Playable copies of videos and sound the browser can't play (plan 055).
pub mod playable;
pub mod search;
pub mod start;
pub mod stl;
pub mod users;
// The page's languages and its words in them (plan 043).
pub mod words;
