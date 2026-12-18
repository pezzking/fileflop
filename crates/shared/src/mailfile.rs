//! A mail file (`.eml`) as the viewer shows it (plan 056): what the server read from it
//! (`GET /api/mail-file`), and what the page asks of one of its attachments.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The head, the text and the attachments of a mail file.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct MailShown {
    pub from: String,
    pub to: String,
    pub cc: String,
    pub date: String,
    pub subject: String,
    /// The text of the mail: its plain part, else its HTML part with the tags taken out (never drawn as HTML).
    pub body: String,
    /// The text came from the HTML part.
    pub from_html: bool,
    /// Only the start of the text, or of the file, was read.
    pub cut: bool,
    pub attachments: Vec<MailAttachment>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct MailAttachment {
    /// Its place among the attachments, to ask for it.
    pub index: usize,
    /// A name that is safe to save under (cleaned on the server).
    pub name: String,
    /// Its size once decoded.
    pub size: u64,
    /// The type the mail says it is (only shown).
    pub kind: String,
}

/// "Save to this folder" for one attachment (`POST /api/mail-file/save`): into the folder the mail is in.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MailAttachmentSave {
    pub root: String,
    pub path: PathBuf,
    pub index: usize,
}
