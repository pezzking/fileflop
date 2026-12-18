//! Comments on files and folders: the messages between page and server, the limits, and how a
//! comment's time is said. The server keeps them (`crates/server/src/comments.rs`).

use serde::{Deserialize, Serialize};

/// A comment holds at most this many characters (after spaces at the ends are taken off).
pub const MOST_CHARS: usize = 4000;
/// One file or folder has at most this many comments.
pub const MOST_PER_ITEM: usize = 500;

/// One comment as the page shows it to the person who asked. Whose it is, is told by name and by
/// `mine`; the writer's account id is not sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommentView {
    pub id: String,
    /// The writer's name as it was shown when the comment was written.
    pub name: String,
    /// Seconds since 1970.
    pub at: u64,
    pub text: String,
    /// When it was last changed; None: never.
    #[serde(default)]
    pub edited: Option<u64>,
    /// The person who asked wrote it (and so may change it).
    pub mine: bool,
    /// The person who asked may remove it.
    pub may_remove: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum CommentOp {
    Add { text: String },
    /// Only the writer changes a comment.
    Change { id: String, text: String },
    /// The writer, an admin, or (in a home folder) its owner.
    Remove { id: String },
}

/// `POST /api/comment`: a change to the comments of one file or folder (`path` inside `root`, "/" for
/// the folder itself). The answer is that item's comments as they are now.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommentRequest {
    pub root: String,
    pub path: String,
    pub op: CommentOp,
}

/// The text as it is kept: without spaces at the ends, and not empty or too long.
pub fn clean_text(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(crate::words::t("Write something first.").into());
    }
    if t.chars().count() > MOST_CHARS {
        return Err(crate::words::tf("A comment can have at most {n} characters.", &[("n", &MOST_CHARS)]));
    }
    Ok(t.to_string())
}

/// When a comment was written, in plain words: "Just now", "5 minutes ago", "2 hours ago", then the day.
pub fn said_when(at: u64, now: u64) -> String {
    let ago = now.saturating_sub(at);
    match ago {
        _ if at > now + 60 => crate::model::human_time(at),
        0..=59 => crate::words::t("Just now").into(),
        60..=119 => crate::words::t("A minute ago").into(),
        120..=3599 => crate::words::tf("{n} minutes ago", &[("n", &(ago / 60))]),
        3600..=7199 => crate::words::t("An hour ago").into(),
        7200..=43199 => crate::words::tf("{n} hours ago", &[("n", &(ago / 3600))]),
        _ => crate::model::human_time(at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_and_kept_short() {
        assert_eq!(clean_text("  hello \n").unwrap(), "hello");
        assert!(clean_text(" \n\t ").is_err());
        assert!(clean_text(&"é".repeat(MOST_CHARS)).is_ok(), "characters are counted, not bytes");
        assert!(clean_text(&"x".repeat(MOST_CHARS + 1)).is_err());
        assert!(clean_text(&format!("  {}  ", "x".repeat(MOST_CHARS))).is_ok());
    }

    #[test]
    fn times_in_plain_words() {
        let now = 1_800_000_000;
        assert_eq!(said_when(now - 5, now), "Just now");
        assert_eq!(said_when(now - 90, now), "A minute ago");
        assert_eq!(said_when(now - 600, now), "10 minutes ago");
        assert_eq!(said_when(now - 3700, now), "An hour ago");
        assert_eq!(said_when(now - 5 * 3600, now), "5 hours ago");
        assert_eq!(said_when(now - 3 * 86400, now), crate::model::human_time(now - 3 * 86400));
        assert_eq!(said_when(now + 10, now), "Just now", "a clock a little ahead");
    }
}
