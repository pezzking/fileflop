//! The Scratchpad: what the server and the page say to each other about a pad, and how a page keeps its
//! text in step while edits arrive from elsewhere.
//!
//! The method is the one rustpad uses (see THIRD-PARTY.md): every edit is sent with the revision it was
//! made on; the server fits it over the edits that came in meanwhile and tells everyone the result, in
//! order. A page keeps at most one edit on its way (`waiting`) and gathers what is typed after it
//! (`buffer`). Everything is counted in characters, never bytes.

pub use operational_transform::{Operation, OperationSeq};
use serde::{Deserialize, Serialize};

/// A pad's text is at most this big (bytes).
pub const MOST_TEXT: usize = 1024 * 1024;
/// A pad's title is at most this long (characters).
pub const MOST_TITLE: usize = 120;

/// What the server answers when a pad isn't there, and when the page is behind (the page knows them).
/// These three are compared with the server's answer on the page: never translated, never `tl`.
pub const GONE: &str = "That pad isn't there any more.";
pub const BEHIND: &str = "The pad changed meanwhile.";
/// What the server answers someone who may only read a pad and tries to change it.
pub const READ_ONLY: &str = "You can only read this pad.";
/// The folder of the person's own files that pictures pasted and files dropped into a pad go into (a
/// folder's name on disk: never translated).
pub const PAD_FOLDER: &str = "Scratchpad";
/// What only the owner of a pad may do (the server's answer, in English; the page shows it with `look`).
pub const OWNERS_ONLY: &str = crate::words::tl("Only the owner of this pad can do that.");

/// A pad as it shows in the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadInfo {
    pub id: String,
    pub title: String,
    /// When it was last changed (seconds).
    pub changed: u64,
    /// Bytes of text.
    pub size: u64,
    /// The first few lines.
    pub preview: String,
    /// Kept at the top of the list.
    #[serde(default)]
    pub pinned: bool,
    /// Someone else's pad shared with this person: the owner's name as shown ("alice"). Empty: one's own.
    #[serde(default)]
    pub from: String,
    /// Shared with this person to read only: the text can't be changed.
    #[serde(default)]
    pub read_only: bool,
    /// One's own pad: whom it is shared with (empty: nobody).
    #[serde(default)]
    pub shared_with: Vec<PadGrant>,
}

/// The order of the list: pinned pads first, then the one changed last first.
pub fn sort_pads(list: &mut [PadInfo]) {
    list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.changed.cmp(&a.changed)).then(a.id.cmp(&b.id)));
}

/// Whether a pad has `words` in its title or its first lines, whatever the capitals. Nothing typed: every pad.
pub fn pad_matches(pad: &PadInfo, words: &str) -> bool {
    let low = |t: &str| t.to_lowercase();
    let words = low(words.trim());
    words.is_empty() || low(&pad.title).contains(&words) || low(&pad.preview).contains(&words)
}

/// One person or group a pad is shared with. Sent by the owner to set the sharing (`person` or `group`
/// filled in), and shown to the owner (`name` too, made by the server).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadGrant {
    /// A person's sign-in name.
    #[serde(default)]
    pub person: String,
    /// A group's id (`GET /api/groups`).
    #[serde(default)]
    pub group: String,
    /// How it shows: a person's name, or the group's.
    #[serde(default)]
    pub name: String,
    pub writable: bool,
}

/// The whole sharing of one pad, as its owner sets it (`POST /api/pad/share`): who isn't named any more
/// loses it. The answer: the pad as it shows in the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadShareSet {
    pub pad: String,
    pub grants: Vec<PadGrant>,
}

/// A pad, opened: its whole text and where it stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadOpen {
    pub info: PadInfo,
    pub text: String,
    pub revision: usize,
    /// Changes when the server starts counting anew (it was restarted): revisions from before mean nothing.
    pub epoch: String,
}

/// One edit as the server took it: applying it to revision `revision - 1` gives `revision`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PadEdit {
    pub pad: String,
    pub epoch: String,
    pub revision: usize,
    /// The page that made it (its own name for itself) and that page's count of it.
    pub page: String,
    pub counter: u64,
    pub op: OperationSeq,
}

/// An edit on its way to the server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PadSend {
    pub pad: String,
    pub epoch: String,
    /// The revision it was made on.
    pub revision: usize,
    pub counter: u64,
    pub op: OperationSeq,
}

/// What a page that fell behind gets: the edits it missed, or everything anew.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PadSince {
    Edits(Vec<PadEdit>),
    Anew(PadOpen),
}

/// A kept earlier state of a pad.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadVersion {
    /// Its name on the server (made by the server).
    pub id: String,
    /// When it was kept (seconds).
    pub at: u64,
    pub size: u64,
    pub lines: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadNew {
    pub title: String,
    pub text: String,
}

/// Pins a pad to the top of the list, or takes the pin away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadPin {
    pub pad: String,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadRename {
    pub pad: String,
    pub title: String,
}

/// Names one pad, and for some requests one of its versions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadRef {
    pub pad: String,
    #[serde(default)]
    pub version: String,
}

/// A copy of a pad's text into a folder, or a text file's into a new pad.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PadFile {
    #[serde(default)]
    pub pad: String,
    pub root: String,
    /// To a file: the folder it goes into. From a file: the file.
    pub path: String,
    #[serde(default)]
    pub name: String,
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// The edit that turns `old` into `new`: what they share at the start and the end stays, the middle
/// is replaced. None when they are the same.
pub fn diff(old: &str, new: &str) -> Option<OperationSeq> {
    if old == new {
        return None;
    }
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let most = a.len().min(b.len()) - start;
    let end = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
    let mut op = OperationSeq::default();
    op.retain(start as u64);
    op.delete((a.len() - start - end) as u64);
    let inserted: String = b[start..b.len() - end].iter().collect();
    if !inserted.is_empty() {
        op.insert(&inserted);
    }
    op.retain(end as u64);
    Some(op)
}

/// Where a place in the text (a cursor, counted in characters) is after `op`.
pub fn moved(op: &OperationSeq, index: usize) -> usize {
    let (mut old, mut new) = (0usize, 0usize);
    for part in op.ops() {
        match part {
            Operation::Retain(n) => {
                let n = *n as usize;
                if index < old + n {
                    return new + (index - old);
                }
                old += n;
                new += n;
            }
            Operation::Insert(s) => {
                // Text put in before the cursor, or right at it, pushes it along.
                new += chars(s);
            }
            Operation::Delete(n) => {
                let n = *n as usize;
                if index < old + n {
                    return new;
                }
                old += n;
            }
        }
    }
    new + index.saturating_sub(old)
}

/// What became of an edit from the server.
#[derive(Debug, PartialEq)]
pub enum Took {
    /// Someone else's edit: the text changed by this (already fitted to what was typed here).
    Theirs(OperationSeq),
    /// The server took this page's own edit.
    Mine,
    /// Seen before: nothing to do.
    Old,
    /// Edits are missing in between: ask the server for them.
    Gap,
}

/// A page's side of one open pad.
#[derive(Clone, Debug)]
pub struct PadClient {
    pub pad: String,
    pub epoch: String,
    /// This page's own name for itself.
    pub page: String,
    /// The last revision of the server this page has seen.
    pub revision: usize,
    /// The text as it shows here: the server's, with what was typed here and isn't confirmed yet.
    pub text: String,
    waiting: Option<(u64, OperationSeq)>,
    buffer: Option<OperationSeq>,
    counter: u64,
}

impl PadClient {
    pub fn new(open: &PadOpen, page: &str) -> PadClient {
        PadClient { pad: open.info.id.clone(), epoch: open.epoch.clone(), page: page.to_string(), revision: open.revision, text: open.text.clone(), waiting: None, buffer: None, counter: 0 }
    }

    /// Everything typed here is with the server.
    pub fn in_step(&self) -> bool {
        self.waiting.is_none() && self.buffer.is_none()
    }

    /// The text here is now `text` (something was typed, pasted or cut).
    pub fn typed(&mut self, text: &str) {
        let Some(op) = diff(&self.text, text) else { return };
        self.buffer = Some(match self.buffer.take() {
            None => op,
            // (Both were made here, one after the other: they always fit.)
            Some(before) => before.compose(&op).unwrap_or(op),
        });
        self.text = text.to_string();
    }

    /// The next edit to send, when none is on its way.
    pub fn to_send(&mut self) -> Option<PadSend> {
        if self.waiting.is_some() {
            return None;
        }
        let op = self.buffer.take()?;
        self.counter += 1;
        self.waiting = Some((self.counter, op));
        self.again()
    }

    /// The edit that is on its way, to send once more (the server takes it only once).
    pub fn again(&self) -> Option<PadSend> {
        let (counter, op) = self.waiting.as_ref()?;
        Some(PadSend { pad: self.pad.clone(), epoch: self.epoch.clone(), revision: self.revision, counter: *counter, op: op.clone() })
    }

    /// An edit the server took, from the news or from asking what was missed.
    pub fn server(&mut self, edit: &PadEdit) -> Took {
        if edit.pad != self.pad || edit.epoch != self.epoch || edit.revision > self.revision + 1 {
            return Took::Gap;
        }
        if edit.revision <= self.revision {
            return Took::Old;
        }
        if edit.page == self.page && self.waiting.as_ref().map(|(c, _)| *c) == Some(edit.counter) {
            self.waiting = None;
            self.revision = edit.revision;
            return Took::Mine;
        }
        // Fit it past what is on its way and what was typed since, the same way round as the server does.
        let mut theirs = edit.op.clone();
        if let Some((counter, mine)) = self.waiting.take() {
            let Ok((mine, t)) = mine.transform(&theirs) else { return Took::Gap };
            self.waiting = Some((counter, mine));
            theirs = t;
        }
        if let Some(mine) = self.buffer.take() {
            let Ok((mine, t)) = mine.transform(&theirs) else { return Took::Gap };
            self.buffer = Some(mine);
            theirs = t;
        }
        let Ok(text) = theirs.apply(&self.text) else { return Took::Gap };
        self.text = text;
        self.revision = edit.revision;
        Took::Theirs(theirs)
    }

    /// Starts anew from what the server has. `keep_mine`: what was typed here and never confirmed is
    /// typed again on top (after the server was restarted); else it is dropped.
    pub fn anew(&mut self, open: &PadOpen, keep_mine: bool) {
        let mine = (!self.in_step() && keep_mine).then(|| self.text.clone());
        let counter = self.counter;
        *self = PadClient::new(open, &self.page);
        self.counter = counter;
        if let Some(text) = mine {
            self.typed(&text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str) -> PadOpen {
        PadOpen { info: PadInfo { id: "p".into(), ..Default::default() }, text: text.into(), revision: 0, epoch: "e".into() }
    }

    fn pad(id: &str, title: &str, preview: &str, changed: u64, pinned: bool) -> PadInfo {
        PadInfo { id: id.into(), title: title.into(), preview: preview.into(), changed, pinned, ..Default::default() }
    }

    #[test]
    fn pinned_pads_come_first() {
        let mut list = vec![pad("a", "Old", "", 10, false), pad("b", "New", "", 30, false), pad("c", "Pinned, old", "", 5, true), pad("d", "Pinned, new", "", 20, true), pad("e", "Same time", "", 30, false)];
        sort_pads(&mut list);
        let order: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(order, ["d", "c", "b", "e", "a"], "pinned first, each part the newest first, the same time by id");
        // A list kept before there were pins reads as unpinned.
        let old: PadInfo = serde_json::from_str(r#"{"id":"x","title":"T","changed":1,"size":0,"preview":""}"#).unwrap();
        assert!(!old.pinned);
    }

    #[test]
    fn pads_are_filtered_by_title_and_first_lines() {
        let p = pad("a", "Shopping List", "Oat milk\nÉclairs", 1, false);
        for words in ["", "  ", "shopping", "LIST", "oat", "milk\néc", "éclairs", " list "] {
            assert!(pad_matches(&p, words), "{words:?}");
        }
        for words in ["bread", "shoppinglist", "x"] {
            assert!(!pad_matches(&p, words), "{words:?}");
        }
    }

    #[test]
    fn the_edit_between_two_texts() {
        for (a, b) in [("", "x"), ("hello", "help"), ("abc", "abc"), ("aaa", "aa"), ("aa", "aaa"), ("één", "een"), ("line\n", "line\nmore\n"), ("abcabc", "abc"), ("x", "")] {
            match diff(a, b) {
                None => assert_eq!(a, b),
                Some(op) => assert_eq!(op.apply(a).unwrap(), b, "{a:?} -> {b:?}"),
            }
        }
    }

    #[test]
    fn a_cursor_follows_the_text() {
        let op = diff("hello world", "hello big world").unwrap();
        assert_eq!(moved(&op, 2), 2, "before the change: stays");
        assert_eq!(moved(&op, 8), 12, "after it: pushed along");
        let op = diff("hello big world", "hello world").unwrap();
        assert_eq!(moved(&op, 8), 6, "inside what was removed: to where it was");
        assert_eq!(moved(&op, 15), 11);
    }

    /// The server's side, as small as it can be: fits each edit over what came in since its revision.
    struct Server {
        text: String,
        edits: Vec<PadEdit>,
    }

    impl Server {
        fn take(&mut self, page: &str, send: &PadSend) -> PadEdit {
            let mut op = send.op.clone();
            for e in &self.edits[send.revision..] {
                op = op.transform(&e.op).unwrap().0;
            }
            self.text = op.apply(&self.text).unwrap();
            let edit = PadEdit { pad: "p".into(), epoch: "e".into(), revision: self.edits.len() + 1, page: page.into(), counter: send.counter, op };
            self.edits.push(edit.clone());
            edit
        }
    }

    /// A small random-number maker, so the test is the same every time.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % below.max(1)
        }
    }

    fn scribble(text: &str, dice: &mut Dice) -> String {
        let mut c: Vec<char> = text.chars().collect();
        let at = dice.roll(c.len() + 1);
        match dice.roll(3) {
            0 if !c.is_empty() => {
                let n = dice.roll(4).min(c.len() - at.min(c.len() - 1));
                let at = at.min(c.len() - 1);
                c.drain(at..(at + n.max(1)).min(c.len()));
            }
            _ => {
                let word = ["a", "é", "xy", "\n", "日本", " "][dice.roll(6)];
                for (i, ch) in word.chars().enumerate() {
                    c.insert(at + i, ch);
                }
            }
        }
        c.into_iter().collect()
    }

    #[test]
    fn two_pages_typing_at_once_end_with_the_same_text() {
        for seed in 0..60 {
            let mut dice = Dice(seed);
            let start = "The quick brown fox\njumps over\n";
            let mut server = Server { text: start.into(), edits: Vec::new() };
            let mut pages = [PadClient::new(&open(start), "one"), PadClient::new(&open(start), "two")];
            // What each page hasn't been told yet (the news arrives in order, but late).
            let mut unread = [0usize, 0usize];
            for _ in 0..200 {
                let i = dice.roll(2);
                match dice.roll(3) {
                    0 => {
                        let text = scribble(&pages[i].text, &mut dice);
                        pages[i].typed(&text);
                    }
                    1 => {
                        if let Some(send) = pages[i].to_send() {
                            let name = pages[i].page.clone();
                            server.take(&name, &send);
                        }
                    }
                    _ => {
                        if unread[i] < server.edits.len() {
                            let took = pages[i].server(&server.edits[unread[i]]);
                            assert!(matches!(took, Took::Theirs(_) | Took::Mine), "{took:?}");
                            unread[i] += 1;
                        }
                    }
                }
            }
            // Everything is sent and read to the end.
            for _ in 0..3 {
                for i in 0..2 {
                    if let Some(send) = pages[i].to_send() {
                        let name = pages[i].page.clone();
                        server.take(&name, &send);
                    }
                    while unread[i] < server.edits.len() {
                        pages[i].server(&server.edits[unread[i]]);
                        unread[i] += 1;
                    }
                }
            }
            assert!(pages[0].in_step() && pages[1].in_step());
            assert_eq!(pages[0].text, server.text, "seed {seed}");
            assert_eq!(pages[1].text, server.text, "seed {seed}");
        }
    }

    #[test]
    fn news_heard_twice_or_with_a_hole_is_noticed() {
        let mut server = Server { text: "abc".into(), edits: Vec::new() };
        let mut one = PadClient::new(&open("abc"), "one");
        let mut two = PadClient::new(&open("abc"), "two");
        one.typed("abcd");
        let first = server.take("one", &one.to_send().unwrap());
        one.server(&first);
        one.typed("abcde");
        let second = server.take("one", &one.to_send().unwrap());
        assert_eq!(two.server(&second), Took::Gap, "the first is missing");
        assert!(matches!(two.server(&first), Took::Theirs(_)));
        assert_eq!(two.server(&first), Took::Old);
        assert!(matches!(two.server(&second), Took::Theirs(_)));
        assert_eq!(two.text, "abcde");
        // After a restart of the server: what wasn't confirmed is typed again on top.
        two.typed("abcde!");
        let mut after = open("abc");
        after.epoch = "f".into();
        two.anew(&after, true);
        assert_eq!(two.text, "abcde!");
        assert_eq!(two.to_send().unwrap().op.apply("abc").unwrap(), "abcde!");
    }
}
