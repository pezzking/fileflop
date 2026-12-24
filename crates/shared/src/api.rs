//! The messages between the page and the server (JSON over HTTP).
//!
//! Paths in messages are inside the folder being shown, written as "/" for the folder itself and
//! "/Projects/plan.txt" below it. The server turns them into real paths and checks each one.

use crate::meta::{Link, Meta, Prefs, ServerSettings};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Every request that changes something carries this header. A browser can't add it to a request
/// another site makes without asking the server first (which it refuses), so it stops forged requests.
pub const CHANGE_HEADER: &str = "X-Fileflop";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum AccountRole {
    #[default]
    Member,
    Maintainer,
    Admin,
}

impl AccountRole {
    /// Older clients send only the admin flag. A maintainer also has panel access.
    pub fn from_flags(admin: bool, maintainer: bool) -> Self {
        if maintainer { Self::Maintainer } else if admin { Self::Admin } else { Self::Member }
    }
}

/// Who is signed in, as the page sees it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Me {
    #[serde(default)]
    pub maintainer: bool,
    #[serde(default)]
    pub audit_log: bool,
    pub id: String,
    pub name: String,
    pub display: String,
    pub admin: bool,
    pub has_password: bool,
    pub linked: bool,
    /// Signs in through the LDAP directory.
    #[serde(default)]
    pub directory: bool,
}

impl Me {
    pub fn is_admin(&self) -> bool {
        self.admin
    }
    pub fn shown_name(&self) -> &str {
        if self.display.trim().is_empty() {
            &self.name
        } else {
            &self.display
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RootKind {
    Home,
    Section,
    Mount,
    /// A folder of someone else's files, shared with this person.
    Shared,
}

/// A folder the person works in: their own, a shared section, a mounted folder, or one shared with them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RootInfo {
    pub id: String,
    pub name: String,
    pub kind: RootKind,
    pub writable: bool,
    /// Shared: whose folder it is (the name as shown).
    #[serde(default)]
    pub owner: String,
    /// The person's own files, kept on a mounted source that can't be reached now: what to tell them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub away: String,
}

/// Another person of this Fileflop, as anyone may see them when sharing: the name to sign in with, and the
/// full name. Nothing else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    pub display: String,
}

impl Person {
    pub fn shown_name(&self) -> &str {
        if self.display.trim().is_empty() {
            &self.name
        } else {
            &self.display
        }
    }
}

/// Sharing a folder of one's own files with other people (`POST /api/share`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ShareOp {
    /// `path`: a folder inside the person's own files ("/Projects"). `to`: names to sign in with.
    /// `groups`: ids of groups (`GET /api/groups`).
    Give {
        path: String,
        to: Vec<String>,
        writable: bool,
        #[serde(default)]
        groups: Vec<String>,
    },
    End { id: String },
}

/// A folder the person shared with someone (`GET /api/shares`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShareView {
    pub id: String,
    /// Inside the person's own files: "/Projects/2027".
    pub path: String,
    pub to: Person,
    pub writable: bool,
    pub made: u64,
    /// False when the folder isn't there now.
    pub there: bool,
    /// Given to a group: its name (`to` is then empty).
    #[serde(default)]
    pub group: String,
}

/// External storage the server speaks to itself (an FTP server, an S3 bucket, an SMB share) that the
/// person may look into.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteInfo {
    pub id: String,
    pub name: String,
    pub writable: bool,
    #[serde(default = "ftp_kind")]
    pub kind: MountKind,
}

fn ftp_kind() -> MountKind {
    MountKind::Ftp
}

/// A helper program for thumbnails, and whether the server has it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HelperInfo {
    pub key: String,
    pub name: String,
    pub what: String,
    pub found: bool,
}

/// An editor files can be opened in ("Edit in …", plan 002): its folder under `<data>/editors`, its name, the
/// endings it opens, whether its files are there, and from where.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EditorInfo {
    pub folder: String,
    pub name: String,
    pub endings: Vec<String>,
    pub found: bool,
    #[serde(default)]
    pub from: EditorFrom,
}

/// Where an editor's files come from (plan 026): an admin's own build in `<data>/editors/<folder>` wins over
/// the one that comes with the image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EditorFrom {
    #[default]
    Missing,
    Own,
    Image,
}

/// Everything the page needs to start, and to know again after signing in or a change of folders.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub version: String,
    /// For admins: the newest version known (this one when none is newer); absent while it isn't known
    /// or the check is off.
    #[serde(default)]
    pub newest: Option<String>,
    /// Nobody has an account yet: the page asks for the first admin.
    pub first_run: bool,
    pub me: Option<Me>,
    pub roots: Vec<RootInfo>,
    pub remotes: Vec<RemoteInfo>,
    pub prefs: Prefs,
    pub server: ServerSettings,
    pub helpers: Vec<HelperInfo>,
    /// The kinds of files the server can draw thumbnails of now (with the helpers it has and may use).
    pub thumb_kinds: Vec<crate::model::Kind>,
    /// The sign-in provider is offered on the sign-in screen.
    pub provider: bool,
    /// Sign-in with the directory's name and password is on (the sign-in screen says so).
    #[serde(default)]
    pub directory: bool,
    /// Which way in the sign-in screen shows first.
    #[serde(default)]
    pub sign_in_first: SignInFirst,
    /// Where sharing links point: the address people use to reach Fileflop.
    pub public_url: String,
    /// Set when the last sign-in at the provider went wrong.
    pub sign_in_error: Option<String>,
    /// What the signed-in person may do (the server checks it again at every request).
    #[serde(default)]
    pub rights: Rights,
    /// Whether Fileflop sends mail, and whether the person has an address for it (never the address).
    #[serde(default)]
    pub mail: MailInfo,
    /// Name, picture and default theme: given to anyone, signed in or not.
    #[serde(default)]
    pub looks: Looks,
    /// The editors files can be opened in (signed in only).
    #[serde(default)]
    pub editors: Vec<EditorInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FirstRun {
    pub name: String,
    pub password: String,
    pub samples: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignIn {
    pub name: String,
    pub password: String,
}

/// What the server answers (status 422, as the whole text) to an unzip of a zip file with locked files and no password.
pub const ZIP_NEEDS_PASSWORD: &str = "zip-needs-password";
/// The same, when the password given opens none of them.
pub const ZIP_WRONG_PASSWORD: &str = "zip-wrong-password";

/// A text that is never shown by `{:?}`, so a password can't get into a log by accident.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// Something done to files in one folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Op {
    Trash { paths: Vec<PathBuf> },
    Rename { path: PathBuf, name: String },
    Move { paths: Vec<PathBuf>, target: PathBuf },
    Copy { paths: Vec<PathBuf>, target: PathBuf },
    Zip { paths: Vec<PathBuf>, name: String },
    /// `password`: for a zip file whose files are locked; sent in the body, never kept or written anywhere.
    Unzip {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        password: Option<Secret>,
    },
    NewFolder { dir: PathBuf, name: String },
    NewNote { dir: PathBuf, name: String },
    Duplicate { paths: Vec<PathBuf> },
    Restore { id: String },
    Purge { id: String },
    EmptyTrash,
    /// Deletes for good at once, without the trash (as emptying the trash does: the same right).
    Delete { paths: Vec<PathBuf> },
    /// Copy into the top of another of the person's folders (by its id).
    SendTo { paths: Vec<PathBuf>, to: String },
    /// A link for a file or folder (`path` inside the folder, as in `Meta`); days None: it never ends.
    Link { path: String, days: Option<u64> },
    StopLink { token: String },
    /// Stars, tags and notes as the page has them now. (Links and the trash are the server's own.)
    Notes { meta: Meta },
    /// Takes the star off these (paths as the page names them); the other notes stay as they are. For a
    /// place that isn't the one shown, whose notes the page doesn't hold (the Starred page).
    Unstar { paths: Vec<PathBuf> },
    /// Fields of one's own on a file (`path` as the page names it): gives it the set `set`, and changes the
    /// values sent (field id → value; empty takes a value away). The other values stay. `remove`: takes
    /// the set and all its values off the file.
    Fields {
        path: PathBuf,
        set: String,
        #[serde(default)]
        values: std::collections::BTreeMap<String, String>,
        #[serde(default)]
        remove: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpRequest {
    pub root: String,
    pub op: Op,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpResult {
    /// What to say: "Moved 2 items to the trash".
    pub text: String,
    /// Some steps went wrong while others worked.
    pub problems: Vec<String>,
    /// What to select afterwards.
    pub select: Vec<PathBuf>,
    pub meta: Meta,
}

/// One starred thing of the person's places (`GET /api/starred`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StarredItem {
    /// Its place (a root id) and its path there, as the page names them.
    pub root: String,
    pub path: String,
    /// Where it is, in words: "Team / Builds".
    pub place: String,
    /// Its rating there (0: none), for the rating filter and sorting.
    #[serde(default)]
    pub rating: u8,
    /// As a list shows it (its path is `path`).
    pub entry: crate::model::Entry,
}

/// `GET /api/starred`: what is starred in every place the person sees now, each found and checked there.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Starred {
    pub items: Vec<StarredItem>,
    /// The names of places whose stars couldn't be read just now (away, or too slow to answer).
    pub away: Vec<String>,
}

/// What the details panel shows about one file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Detail {
    pub size: Option<(u32, u32)>,
    pub photo: Vec<(String, String)>,
    pub model: Option<(usize, [f32; 3])>,
    /// When it was made here and by whom, and who changed it last (see the server's authors.rs). None: not
    /// known (it was there before Fileflop noted this, or it came or was changed outside Fileflop).
    #[serde(default)]
    pub made: Option<u64>,
    #[serde(default)]
    pub made_by: Option<String>,
    #[serde(default)]
    pub changed_by: Option<String>,
}

/// How much a folder holds (`/api/size`), links not followed. `complete` false: the server stopped
/// counting (time or number), and the numbers are only what it had counted so far.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FolderSize {
    pub files: u64,
    pub bytes: u64,
    pub complete: bool,
}

/// What a zip file holds: name, size, whether it is a folder.
pub type ZipList = Vec<(String, u64, bool)>;

/// One item on external storage the server speaks to (FTP, S3, SMB).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RemoteOp {
    NewFolder { path: String },
    Rename { from: String, to: String },
    Remove { path: String, is_dir: bool },
    /// Fetch a file into the top of the person's own folder.
    ToHome { path: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteRequest {
    pub mount: String,
    pub op: RemoteOp,
}

// ───────────────────────── admin ─────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserView {
    #[serde(default)]
    pub audit_log: bool,
    #[serde(default)]
    pub maintainer: bool,
    pub id: String,
    pub name: String,
    pub display: String,
    pub admin: bool,
    pub has_password: bool,
    pub linked: bool,
    pub disabled: bool,
    pub home: String,
    /// Signs in through the LDAP directory.
    #[serde(default)]
    pub directory: bool,
    /// Only admins get people at all; these come with them.
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub note: String,
    /// Seconds since 1970; 0: not known.
    #[serde(default)]
    pub made: u64,
    /// Seconds since 1970; 0: never.
    #[serde(default)]
    pub last_sign_in: u64,
    /// The last day the account works, "2027-03-31"; empty: no end.
    #[serde(default)]
    pub ends_on: String,
    /// Past that day, by the server's clock: can't sign in.
    #[serde(default)]
    pub ended: bool,
    /// What is switched on for the person themselves (their groups may switch off more).
    #[serde(default)]
    pub rights: Rights,
    /// Signed in through OIDC or LDAP without being named or in a group, and waits for an admin to approve
    /// or refuse them (`AdminOp::Approve`, `AdminOp::Refuse`). They can't sign in and are offered nowhere.
    #[serde(default)]
    pub waiting: bool,
    /// Approved by an admin from that list: comes in though they are in no group that may sign in.
    #[serde(default)]
    pub approved: bool,
}

impl UserView {
    pub fn is_admin(&self) -> bool {
        self.admin
    }
    pub fn shown_name(&self) -> &str {
        if self.display.trim().is_empty() {
            &self.name
        } else {
            &self.display
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SectionView {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub writable: bool,
    /// For everyone (with `writable`), or only for `groups`.
    #[serde(default = "yes")]
    pub everyone: bool,
    #[serde(default)]
    pub groups: Vec<SectionGroup>,
    /// New files here are encrypted by the server; or (`opens_encrypted`) they were, and are still opened.
    #[serde(default)]
    pub encrypt: bool,
    #[serde(default)]
    pub opens_encrypted: bool,
    /// The most the section may hold, in MB (1 MB = 1,000,000 bytes), its trash too; 0: no quota.
    #[serde(default)]
    pub quota_mb: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MountKind {
    Folder,
    Nfs,
    Ftp,
    S3,
    Smb,
}

impl MountKind {
    /// Spoken to by the server itself over the network (FTP, S3, SMB), never a folder on this computer:
    /// looked into through `/api/remote/…`, never one of the person's roots.
    pub fn is_remote(self) -> bool {
        matches!(self, MountKind::Ftp | MountKind::S3 | MountKind::Smb)
    }

    /// The short word for the kind, as the side list and the control panel show it (in the page's language).
    pub fn tag(self) -> &'static str {
        match self {
            MountKind::Folder => crate::words::t("Mounted folder"),
            MountKind::Nfs => "NFS",
            MountKind::Ftp => "FTP",
            MountKind::S3 => "S3",
            MountKind::Smb => "SMB",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MountView {
    pub id: String,
    pub name: String,
    pub kind: MountKind,
    /// Where it is: the folder, "server:/folder", "ftp://host/folder", "s3://bucket/prefix" (with the endpoint
    /// when it isn't AWS) or "smb://server/share/folder". Never a password or a key.
    pub place: String,
    pub writable: bool,
    pub everyone: bool,
    pub owner: String,
    /// Not for everyone and of no one person: for the `groups` (admins are told which; a member gets none).
    #[serde(default)]
    pub for_groups: bool,
    #[serde(default)]
    pub groups: Vec<SectionGroup>,
    /// A network folder Fileflop connects itself, and whether it is connected now.
    pub managed: bool,
    pub connected: bool,
    /// What Fileflop puts there is encrypted first.
    #[serde(default)]
    pub encrypt: bool,
    /// Not encrypting any more, but what was encrypted there is still opened.
    #[serde(default)]
    pub opens_encrypted: bool,
    /// Only to someone who may change it (`AdminOp::EditMount`): what is kept, to fill the form with. Never a
    /// password or a secret key: those fields are empty.
    #[serde(default)]
    pub form: Option<NewMount>,
    /// A password or a secret key is kept for it (an empty field on saving keeps it).
    #[serde(default)]
    pub has_secret: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProviderView {
    pub enabled: bool,
    pub issuer: String,
    pub client_id: String,
    pub has_secret: bool,
    pub create_accounts: bool,
    /// The address to register at the provider.
    pub redirect: String,
    /// The provider is asked for the scope `groups` when groups are wanted.
    #[serde(default = "yes")]
    pub groups_scope: bool,
    /// The CA certificate trusted at the provider, a file in the data folder (empty: the public CAs).
    #[serde(default)]
    pub ca_file: String,
}

/// What the sign-in screen shows when both a provider (OpenID Connect) and a name with a password can be used.
/// It only changes the screen: the server takes both ways in, whichever is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignInFirst {
    /// Both, side by side.
    #[default]
    Both,
    /// The provider in the middle; name and password behind a small button in the corner.
    Provider,
    /// Name and password in the middle; the provider behind the small button.
    Password,
}

/// Who may sign in through the provider and the directory, and what the sign-in screen shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccessView {
    pub first: SignInFirst,
    /// Named one by one; for both ways in.
    pub users: Vec<String>,
    /// Groups of the provider, names with commas.
    pub provider_groups: String,
    /// Groups of the directory: names with commas, or DNs with `;`.
    pub directory_groups: String,
    /// What `users` is compared with: the provider's claim, the directory's attribute (empty: not known).
    pub provider_claim: String,
    pub directory_attribute: String,
    /// "Others may ask for access": someone who isn't named or in a group gets a waiting account at their
    /// first sign-in, for an admin to approve or refuse.
    pub approval: bool,
    /// People an admin refused from that list: they can't ask again until "Let them ask again".
    pub refused: Vec<RefusedView>,
}

/// Someone an admin refused from the list of people waiting for approval.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RefusedView {
    /// The sign-in name their account had, and its full name.
    pub name: String,
    pub display: String,
    /// When, in seconds since 1970.
    pub at: u64,
}

/// People, shared sections, mounts and the sign-in provider, as an admin sees them.
/// (A member gets their own mounts only, and no people.)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdminView {
    pub users: Vec<UserView>,
    pub sections: Vec<SectionView>,
    pub mounts: Vec<MountView>,
    pub provider: ProviderView,
    /// Where new shared sections and mounts are suggested (folders the server can see).
    pub data_dir: String,
    #[serde(default)]
    pub directory: DirectoryView,
    /// Admins only.
    #[serde(default)]
    pub access: AccessView,
    /// Admins only.
    #[serde(default)]
    pub groups: Vec<GroupView>,
    /// Admins only.
    #[serde(default)]
    pub mail: MailView,
    /// Search by meaning.
    #[serde(default)]
    pub meaning: crate::search::MeaningView,
    /// Admins only: what the server's environment sets (shown as "set by the environment", not changeable).
    #[serde(default)]
    pub env: crate::env::EnvView,
    /// Admins only: people who are not admins have no own files ("My files") now.
    #[serde(default)]
    pub no_member_homes: bool,
    /// For everyone (it decides whether a member is offered "New external storage"): people who are not
    /// admins may add an FTP server, an S3 bucket or an SMB share of their own. Off unless an admin says so.
    #[serde(default)]
    pub members_add_storage: bool,
    /// Admins only: the disk the data folder is on.
    #[serde(default)]
    pub disk: Option<Disk>,
    /// Admins only: the storage quota of everyone's own files who has none of their own or of a group, in MB;
    /// 0: none.
    #[serde(default)]
    pub home_quota_mb: u64,
}

/// How much room a disk has, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Disk {
    pub free: u64,
    pub total: u64,
}

impl Disk {
    /// Less than a twentieth is free.
    pub fn almost_full(&self) -> bool {
        self.free < self.total / 20
    }
}

/// The most a storage quota may be, in MB (a million GB).
pub const MOST_QUOTA_MB: u64 = 1_000_000_000;

/// `GET /api/admin/usage` (admins only): what takes the room on the server's own disk, by kind of file, by
/// person and by place. Counted in the background (the server's `usage.rs`), never when asked; only sums, never a
/// file's name or path.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    /// Seconds since the last count ended; None: not counted yet.
    pub ago: Option<u64>,
    /// A count is going on now.
    pub counting: bool,
    /// Some place held more than a count looks at (its time or its number of names ran out): the sums are
    /// "more than".
    pub cut: bool,
    /// By kind of file, each kind at most once (`UsageKind`), biggest first.
    pub kinds: Vec<UsageKindPart>,
    /// By person: their files and their trash, biggest first. `name` is the display name when there is one.
    pub people: Vec<UsagePart>,
    /// Everyone's own files together (without their trash).
    pub homes: u64,
    /// Each shared section (without its trash), biggest first.
    pub sections: Vec<UsagePart>,
    /// The trash of everyone and of every section.
    pub trash: u64,
    /// The disk of the data folder; None: not known.
    pub disk: Option<Disk>,
}

/// One named part of `Usage`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsagePart {
    pub name: String,
    pub bytes: u64,
    pub files: u64,
}

/// One kind of file of `Usage`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageKindPart {
    pub kind: UsageKind,
    pub bytes: u64,
    pub files: u64,
}

/// The kinds of file the overview's chart tells apart (from `model::Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageKind {
    Documents,
    Spreadsheets,
    Slides,
    Pdfs,
    Pictures,
    Video,
    Audio,
    Archives,
    Text,
    Other,
}

impl UsageKind {
    pub const ALL: [UsageKind; 10] = [UsageKind::Documents, UsageKind::Spreadsheets, UsageKind::Slides, UsageKind::Pdfs, UsageKind::Pictures, UsageKind::Video, UsageKind::Audio, UsageKind::Archives, UsageKind::Text, UsageKind::Other];

    /// The kind a file of this name is counted under (a sealed file by its name without `.ffenc`).
    pub fn of_name(name: &str) -> UsageKind {
        use crate::model::Kind;
        let name = name.strip_suffix(crate::model::SEALED_ENDING).unwrap_or(name);
        match crate::model::kind_of(name, false) {
            Kind::Doc => UsageKind::Documents,
            Kind::Sheet => UsageKind::Spreadsheets,
            Kind::Slides => UsageKind::Slides,
            Kind::Pdf => UsageKind::Pdfs,
            Kind::Image | Kind::ImageExtra => UsageKind::Pictures,
            Kind::Video => UsageKind::Video,
            Kind::Audio => UsageKind::Audio,
            Kind::Archive => UsageKind::Archives,
            Kind::Text | Kind::Code => UsageKind::Text,
            Kind::Folder | Kind::Model3d | Kind::Program | Kind::Other => UsageKind::Other,
        }
    }
}

/// `GET /api/room?root=`: how full a place of the person is, and whether new files there are encrypted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    /// The place's quota in bytes (its trash counts); None: it has none.
    pub limit: Option<u64>,
    /// What the place holds now, its trash too, with a quota; None: not counted yet (or no quota).
    pub used: Option<u64>,
    /// Whose quota it is, said when it isn't the person's own ("Alice's files", "Team").
    pub whose: String,
    /// The disk the place is on; None: not known (FTP, S3 and SMB storage, or a disk that didn't answer in time).
    pub disk: Option<Disk>,
    /// New files put here are stored encrypted.
    pub encrypted: bool,
    /// What else is true about encryption here, in one sentence: work going on there now, or files of
    /// before that aren't encrypted yet. Empty: nothing more.
    pub encryption_note: String,
}

impl Room {
    /// How much of the quota is used, from 0 to 1 and more; None: no quota or not counted.
    pub fn share(&self) -> Option<f32> {
        match (self.used, self.limit) {
            (Some(u), Some(l)) if l > 0 => Some(u as f32 / l as f32),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewMount {
    pub name: String,
    pub kind: MountKind,
    pub folder: String,
    pub nfs_source: String,
    pub ftp_host: String,
    pub ftp_port: String,
    pub ftp_user: String,
    pub ftp_password: String,
    pub ftp_dir: String,
    #[serde(default)]
    pub s3: S3Form,
    #[serde(default)]
    pub smb: SmbForm,
    /// Admins, for FTP, S3 and SMB: encrypt what Fileflop puts there (the server needs its key for it).
    #[serde(default)]
    pub encrypt: bool,
    pub writable: bool,
    pub everyone: bool,
    /// Admins: for the `groups` only (not for everyone, and of no one person).
    #[serde(default)]
    pub for_groups: bool,
    #[serde(default)]
    pub groups: Vec<SectionGroup>,
}

/// `POST /api/mount-try`, the "Try it" button of the form of external storage: connects, signs in and lists
/// the top folder with what is typed, changing nothing. `id`: the storage being changed (its kept password or
/// secret key is used when the field is empty); empty for new storage.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MountTry {
    #[serde(default)]
    pub id: String,
    pub mount: NewMount,
}

/// What "Try it" found: it works, with so many things in the top folder; or what went wrong, in a sentence.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MountTried {
    pub works: bool,
    pub things: u64,
    pub problem: String,
}

/// An S3 bucket (AWS or any S3-compatible store), as typed in the form for new external storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct S3Form {
    /// Empty: AWS. Else the address of the store, as https://s3.example.org.
    pub endpoint: String,
    /// Empty: us-east-1.
    pub region: String,
    pub bucket: String,
    /// A folder inside the bucket that is the top of the mount; empty: the whole bucket.
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
    /// The bucket in the path (https://host/bucket/key) instead of the host name (https://bucket.host/key).
    pub path_style: bool,
}

/// A Windows or Samba share (SMB 2 or 3), as typed in the form for new external storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmbForm {
    pub server: String,
    /// Empty: 445.
    pub port: String,
    pub share: String,
    /// A folder inside the share that is the top of the mount; empty: the whole share.
    pub dir: String,
    /// Domain or workgroup; often empty.
    pub domain: String,
    pub user: String,
    pub password: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum AdminOp {
    AddPerson { #[serde(default)] maintainer: bool, name: String, display: String, password: String, admin: bool },
    /// Anyone may set their own; an admin anyone's. `current`: one's own password now, needed to change it
    /// (not for someone who has none yet, nor for an admin setting someone else's).
    SetPassword {
        id: String,
        password: String,
        #[serde(default)]
        current: String,
    },
    SetAuditLog { id: String, group: bool, allow: bool },
    SetRole { #[serde(default)] maintainer: bool, id: String, admin: bool },
    SetDisabled { id: String, disabled: bool },
    RemoveUser { id: String },
    /// `everyone` false: only the `groups` see it.
    AddSection {
        name: String,
        folder: String,
        writable: bool,
        #[serde(default = "yes")]
        everyone: bool,
        #[serde(default)]
        groups: Vec<SectionGroup>,
    },
    AddMount(NewMount),
    /// Changes external storage made in the control panel: the same form as adding; it keeps its id, who sees
    /// it and whether it is encrypted. An empty password or secret key keeps the one there is.
    EditMount { id: String, mount: NewMount },
    RemovePlace { id: String, section: bool },
    /// Another name for a shared section or a mount; its folder, files and who sees it stay as they are.
    RenamePlace { id: String, section: bool, name: String },
    Disconnect { id: String },
    /// `client_secret` None: keep the one there is.
    SaveProvider {
        enabled: bool,
        issuer: String,
        client_id: String,
        client_secret: Option<String>,
        create_accounts: bool,
        /// Ask the provider for the scope `groups` when groups are wanted.
        #[serde(default = "yes")]
        groups_scope: bool,
        #[serde(default)]
        ca_file: String,
    },
    SaveServer(ServerSettings),
    SaveDirectory(DirectorySettings),
    /// Who may sign in through the provider and the directory: people by name (for both), and the groups of
    /// each. Nobody and no group named for a way in: everyone it knows.
    /// `approval`: "Others may ask for access" (None, from a page of before: as it is).
    SaveAccess {
        users: Vec<String>,
        provider_groups: String,
        directory_groups: String,
        #[serde(default)]
        approval: Option<bool>,
    },
    /// Someone waiting for approval may come in from now on, in no group or one; their files' folder is made.
    Approve { id: String },
    /// Someone waiting for approval is removed, and can't ask again until `LetAskAgain`.
    Refuse { id: String },
    /// Everyone refused from the list may ask again.
    LetAskAgain,
    SetSignInFirst(SignInFirst),
    /// Links an account to the person of the directory who signs in with `name`.
    LinkDirectory { id: String, name: String },
    /// Takes a way in away from an account: the directory (`directory`), or else the OpenID Connect provider.
    Unlink { id: String, directory: bool },
    /// What else is kept about a person. `ends_on`: the last day the account works ("2027-03-31"), or empty.
    SetDetails { id: String, display: String, email: String, company: String, note: String, ends_on: String },
    AddGroup { name: String },
    RenameGroup { id: String, name: String },
    /// Also takes it away from sections and shares.
    RemoveGroup { id: String },
    /// `members`: ids of people.
    SetMembers { id: String, members: Vec<String> },
    /// The directory or the sign-in provider sets who is in it, by its name, at every sign-in.
    SetGroupDirectory { id: String, directory: bool },
    /// For a person (`group` false) or a group.
    SetRights { id: String, group: bool, rights: Rights },
    /// Who sees a section: everyone, or only the groups.
    SetSectionAccess { id: String, everyone: bool, groups: Vec<SectionGroup> },
    /// Who sees a mount an admin added: everyone, or only the groups.
    SetMountAccess { id: String, everyone: bool, groups: Vec<SectionGroup> },
    /// The mail server and what Fileflop mails from.
    SaveMail(MailSettings),
    // ── the control panel's own (plan 022) ──
    /// Switches whole features on or off for everyone: sharing links, the Scratchpad, comments, folder uploads.
    SetFeatures(Features),
    /// This Fileflop's name (empty: "Fileflop") and the theme of people who haven't chosen one (empty: like the system).
    SetLooks { name: String, theme: String },
    /// How files are shown to people who haven't chosen it themselves; `everyone`: what people chose for
    /// themselves is forgotten too, so all follow it from now.
    SetStart { start: crate::start::Start, everyone: bool },
    /// A picture of its own: a PNG or JPEG file as it is, at most `MOST_PICTURE` bytes.
    SetPicture { bytes: Vec<u8> },
    /// Back to Fileflop's own logo.
    RemovePicture,
    /// Ends anyone's sharing link, by its id (`LinkInfo::id`), never by its token.
    EndLink { id: String },
    /// How many days new sharing links work (0: they don't end; at most `meta::MOST_LINK_DAYS`). Links
    /// made before keep their own last day.
    SetLinkDays { days: u64 },
    /// The browser-tab icon: one of `meta::TAB_ICONS` ("logo" only while there is a logo).
    SetTabIcon { icon: String },
    /// A set of fields of one's own, new (`id` empty) or changed. Fields left out are kept, taken out.
    SaveFieldSet(crate::fields::FieldSet),
    /// Removes the set, and the values files have of it.
    RemoveFieldSet { id: String },
    /// Searching inside files: on or off (off also removes the index).
    SetSearch { on: bool },
    /// People who are not admins have their own files ("My files"), or not (`on` false). Nothing in their
    /// homes is touched either way.
    SetMemberHomes { on: bool },
    /// People who are not admins may add external storage of their own (FTP, S3, SMB), or not (`on` false).
    /// What they added before stays theirs either way.
    SetMembersAddStorage { on: bool },
    /// The storage quota of everyone's own files who has none of their own or of a group, in MB; 0: none.
    SetHomeQuota { mb: u64 },
    /// A shared section's storage quota, in MB; 0: none.
    SetSectionQuota { id: String, mb: u64 },
    /// The languages people can choose (at least one) and the default among them (plan 043).
    SetLanguages { languages: Vec<String>, default: String },
    /// Reads every file again for searching inside them.
    RebuildSearch,
    /// Search by meaning: the embedding server.
    SaveMeaning(crate::search::MeaningSettings),
    /// Encryption of what is already there (the Encryption page).
    Encryption(crate::encryption::EncOp),
}

/// A folder on the server, offered when choosing one for a shared section or a mount.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderList {
    pub path: String,
    pub parent: Option<String>,
    pub folders: Vec<String>,
}

/// The links of every folder the person has, kept together on the server (counted downloads too).
pub type Links = Vec<Link>;

/// What the server tells an open page by itself (`GET /api/events`), so it can show a change at once.
/// Only names of places and folders, never what is in a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum News {
    /// Something changed in a place the person has. `root` empty: the folder the page is showing.
    /// `dirs`: the folders it happened in ("/", "/Projects"); `all`: anywhere in the place.
    Changed { root: String, dirs: Vec<String>, all: bool },
    /// The person's places changed (a section or a mount came or went), or their account did.
    Places,
    /// An edit in one of the person's pads (the Scratchpad), told to every page of theirs, the one that
    /// made it too: that is how it knows the server took it.
    Pad(crate::pad::PadEdit),
    /// The person's list of pads changed (one was made, named anew or removed).
    Pads,
    /// Someone opened or closed a file in the folder this page shows, or the file it has open itself: the
    /// page asks who has what open (`GET /api/opens`).
    Opens,
    /// The server ends this connection (signed out, switched off, or the page fell behind): the page
    /// asks where it stands and connects again if it may.
    Closed,
    /// Nothing happened: said now and then, so the page can tell a quiet connection from a dead one.
    Here,
}

/// What a page says with `POST /api/open`: the file it has open now (no `path`: none), and whether to change it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenSaid {
    pub root: String,
    pub path: String,
    pub editing: bool,
}

/// Someone else who has a file open now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Opener {
    pub id: String,
    pub name: String,
    pub editing: bool,
}

/// Who else has files open, by the file's name.
pub type Openers = std::collections::BTreeMap<String, Vec<Opener>>;

/// The server says `News::Here` after this many seconds without other news.
pub const NEWS_EVERY: u64 = 20;

// ───────────────────────── sign-in through an LDAP directory ─────────────────────────

/// The LDAP settings as an admin sets them. (`bind_password` None: keep the one there is.)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DirectorySettings {
    pub enabled: bool,
    pub address: String,
    pub starttls: bool,
    pub bind_dn: String,
    pub bind_password: Option<String>,
    pub base: String,
    pub filter: String,
    pub id_attribute: String,
    pub name_attribute: String,
    pub admin_group: String,
    #[serde(default)]
    pub maintainer_group: String,
    pub join_by_name: bool,
    pub create_accounts: bool,
    /// One account for someone who signs in both at the organisation (OpenID Connect) and through the
    /// directory: the organisation's claim `join_claim` is looked up in the directory's attribute
    /// `join_attribute`. (Empty claim or attribute: the usual ones, preferred_username and uid.)
    #[serde(default)]
    pub join_provider: bool,
    #[serde(default)]
    pub join_claim: String,
    #[serde(default)]
    pub join_attribute: String,
    pub ca_file: String,
}

/// The LDAP settings as the page gets them: the service password only as "set" or "not set".
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DirectoryView {
    pub settings: DirectorySettings,
    pub has_password: bool,
}

/// The "Try it" button: the settings as typed (not saved yet), a name and a password.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DirectoryTry {
    pub settings: DirectorySettings,
    pub name: String,
    pub password: String,
}

// ───────────────────────── e-mail ─────────────────────────

/// How the connection to the mail server is made secure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MailSecurity {
    /// TLS from the start (usually port 465).
    #[default]
    Tls,
    /// A plain start, then STARTTLS, which must work (usually port 587).
    StartTls,
    /// No TLS at all: only to a mail server on this computer.
    None,
}

/// The mail settings as an admin sets them. (`password` None: keep the one there is.)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailSettings {
    pub enabled: bool,
    /// The mail server's name or address, without a port.
    pub host: String,
    /// 0: the usual one for the security chosen.
    pub port: u16,
    pub security: MailSecurity,
    /// The name Fileflop signs in with at the mail server; empty: it doesn't sign in.
    pub user: String,
    pub password: Option<String>,
    /// The address mails come from, and the name shown with it.
    pub from_address: String,
    pub from_name: String,
    /// The address links in mails start with; empty: FILEFLOP_PUBLIC_URL.
    pub public_url: String,
}

/// The mail settings as the page gets them: the password only as "set" or "not set".
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MailView {
    pub settings: MailSettings,
    pub has_password: bool,
    /// What links start with when `public_url` is empty (FILEFLOP_PUBLIC_URL).
    pub default_url: String,
}

/// What a signed-in person is told about mail.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailInfo {
    /// An admin switched mail on.
    pub on: bool,
    /// The person's account has an address.
    pub has_address: bool,
}

/// Which mail it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MailKind {
    /// A folder was shared with the person.
    Shared,
    /// Someone commented on something in the person's files.
    Comment,
    /// The person's account ends soon.
    Ending,
    /// "Send a test mail" in the control panel.
    Test,
}

impl MailKind {
    /// Its name as the page shows it (in the page's language).
    pub fn label(self) -> &'static str {
        use crate::words::t;
        match self {
            MailKind::Shared => t("A shared folder"),
            MailKind::Comment => t("A comment"),
            MailKind::Ending => t("Account expires soon"),
            MailKind::Test => t("Test mail"),
        }
    }
}

/// The place a link in a mail leads to, from the page's address after `#`: `open=<place>&path=<folder>`
/// (both percent-encoded). The place's id and the folder inside it; None when it isn't such a link.
pub fn open_link(fragment: &str) -> Option<(String, String)> {
    fn decode(s: &str) -> Option<String> {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).ok()
    }
    let f = fragment.trim_start_matches('#');
    let (mut root, mut path) = (None, String::new());
    for part in f.split('&') {
        match part.split_once('=') {
            Some(("open", v)) => root = Some(decode(v)?),
            Some(("path", v)) => path = decode(v)?,
            _ => {}
        }
    }
    // (A collection is named by its mark and id: `collections::ROOT_MARK`.)
    let id_only = |r: &str| !r.is_empty() && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let root = root.filter(|r| id_only(r.strip_prefix(crate::collections::ROOT_MARK).unwrap_or(r)))?;
    // Only a folder's names: no "." or ".." (the server checks every path anyway).
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.iter().any(|p| *p == "." || *p == ".." || p.contains('\\')) {
        return None;
    }
    Some((root, parts.join("/")))
}

/// Lines of the mail log an admin sees.
pub const MAIL_LOG_SHOWN: usize = 200;

/// One line of the mail log: never the address or the text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MailLogEntry {
    pub at: u64,
    /// The person's sign-in name now (empty when they are gone).
    #[serde(default)]
    pub who: String,
    pub kind: MailKind,
    pub sent: bool,
    /// Why it failed, in a few plain words.
    #[serde(default)]
    pub why: String,
}

// ───────────────────────── the activity log ─────────────────────────

/// What happened, in an event of the activity log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LogKind {
    SignIn,
    SignInFailed,
    /// Too many refused sign-ins from one address: it has to wait.
    SignInSlowed,
    SignOut,
    Upload,
    Download,
    Rename,
    Move,
    Copy,
    Trash,
    Restore,
    /// Deleted for good (out of the trash).
    Purge,
    /// A new folder, text file, zip file, or what an unzip made.
    Made,
    /// An agent described a file: tags, a comment, fields.
    Described,
    LinkMade,
    LinkEnded,
    /// A file downloaded through a sharing link, by whoever had it.
    LinkUsed,
    /// A folder was shared with a person, or how they may use it changed.
    Shared,
    /// Sharing a folder with a person ended.
    ShareEnded,
    /// An account was added, changed or removed.
    People,
    /// Settings of the server, sign-in, shared sections or mounts.
    Settings,
    /// A request came with a key for other programs that is wrong, ended, or whose person can't come in.
    KeyRefused,
}

/// The kinds of the activity log as its filter offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LogGroup {
    SignIns,
    Files,
    Downloads,
    Links,
    Admin,
}

impl LogGroup {
    pub const ALL: [LogGroup; 5] = [LogGroup::SignIns, LogGroup::Files, LogGroup::Downloads, LogGroup::Links, LogGroup::Admin];

    /// Its name in a request (`kind=`).
    pub fn key(self) -> &'static str {
        match self {
            LogGroup::SignIns => "sign-ins",
            LogGroup::Files => "files",
            LogGroup::Downloads => "downloads",
            LogGroup::Links => "links",
            LogGroup::Admin => "admin",
        }
    }

    pub fn from_key(key: &str) -> Option<LogGroup> {
        LogGroup::ALL.into_iter().find(|g| g.key() == key)
    }

    /// Its name as the page shows it (in the page's language); `key` is what a request carries.
    pub fn label(self) -> &'static str {
        use crate::words::t;
        match self {
            LogGroup::SignIns => t("Sign-ins"),
            LogGroup::Files => t("File changes"),
            LogGroup::Downloads => t("Downloads"),
            LogGroup::Links => t("Sharing"),
            LogGroup::Admin => t("Admin changes"),
        }
    }
}

impl LogKind {
    pub fn group(self) -> LogGroup {
        use LogKind::*;
        match self {
            SignIn | SignInFailed | SignInSlowed | SignOut | KeyRefused => LogGroup::SignIns,
            Upload | Rename | Move | Copy | Trash | Restore | Purge | Made | Described => LogGroup::Files,
            Download => LogGroup::Downloads,
            LinkMade | LinkEnded | LinkUsed | Shared | ShareEnded => LogGroup::Links,
            People | Settings => LogGroup::Admin,
        }
    }

    /// What happened, in a few words: in the page's language on the page, English on the server (which
    /// searches the log in these words and writes them nowhere).
    pub fn words(self) -> &'static str {
        use crate::words::t;
        use LogKind::*;
        match self {
            SignIn => t("Signed in"),
            SignInFailed => t("Sign-in refused"),
            SignInSlowed => t("Too many refused sign-ins: this address waits a minute"),
            SignOut => t("Signed out"),
            Upload => t("Uploaded"),
            Download => t("Downloaded"),
            Rename => t("Renamed"),
            Move => t("Moved"),
            Copy => t("Copied"),
            Trash => t("Moved to the trash"),
            Restore => t("Put back from the trash"),
            Purge => t("Deleted for good"),
            Made => t("Made"),
            Described => t("Described a file"),
            LinkMade => t("Made a sharing link"),
            LinkEnded => t("Revoked a sharing link"),
            LinkUsed => t("Downloaded through a sharing link"),
            Shared => t("Shared a folder"),
            ShareEnded => t("Ended sharing a folder"),
            People => t("Changed an account"),
            Settings => t("Changed the settings"),
            KeyRefused => t("A key was refused"),
        }
    }
}

/// One line of the activity log. Never a password, a token, a secret or what is in a file: only who,
/// what, and the names of places, files and people.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogEvent {
    /// Seconds since 1970.
    pub at: u64,
    /// The account's sign-in name; empty when nobody known did it (a sharing link, an unknown name).
    #[serde(default)]
    pub who: String,
    #[serde(default)]
    pub who_id: String,
    pub kind: LogKind,
    /// The place it happened in: "My files" (the person's own), a shared section, a mount.
    #[serde(default)]
    pub place: String,
    /// Inside the place, as "/Projects/plan.txt".
    #[serde(default)]
    pub paths: Vec<String>,
    /// How many more paths there were than are written.
    #[serde(default)]
    pub more: usize,
    /// A new name, the folder something went to, or the person or place an admin changed.
    #[serde(default)]
    pub to: String,
    /// More words about it ("Made admin", "through the directory").
    #[serde(default)]
    pub detail: String,
    /// The address it came from (sign-ins and sharing links).
    #[serde(default)]
    pub from: String,
    /// The person's full name, as the rest of the page shows them; worked out when the log is read, never
    /// written to the log. Empty: they have none, or the account is gone (then `who` is all there is).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub who_name: String,
    /// The same for `to`, where it names an account.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to_name: String,
}

impl LogEvent {
    pub fn new(kind: LogKind) -> LogEvent {
        LogEvent { at: crate::model::now(), who: String::new(), who_id: String::new(), kind, place: String::new(), paths: Vec::new(), more: 0, to: String::new(), detail: String::new(), from: String::new(), who_name: String::new(), to_name: String::new() }
    }

    /// The person: their full name when there is one, else the sign-in name.
    pub fn who_shown(&self) -> &str {
        if self.who_name.is_empty() {
            &self.who
        } else {
            &self.who_name
        }
    }

    /// `to`, as a person is shown when it names one.
    fn to_shown(&self) -> &str {
        if self.to_name.is_empty() {
            &self.to
        } else {
            &self.to_name
        }
    }

    /// What happened, as a short sentence.
    pub fn sentence(&self) -> String {
        match self.kind {
            LogKind::People | LogKind::Settings if !self.detail.is_empty() && !self.to.is_empty() => format!("{}: {}", self.detail, self.to_shown()),
            LogKind::People | LogKind::Settings if !self.detail.is_empty() => self.detail.clone(),
            _ if !self.detail.is_empty() => format!("{} ({})", self.kind.words(), self.detail),
            _ => self.kind.words().to_string(),
        }
    }

    /// What it happened to: the place and the paths, and where to.
    pub fn object(&self) -> String {
        use crate::words::{tf, tnf};
        let mut out = self.paths.join(", ");
        if self.more > 0 {
            out = tnf(self.more, "{paths} and 1 more", "{paths} and {n} more", &[("paths", &out)]);
        }
        if !self.place.is_empty() {
            out = if out.is_empty() { self.place.clone() } else { format!("{}: {out}", self.place) };
        }
        if !self.to.is_empty() && !matches!(self.kind, LogKind::People | LogKind::Settings) {
            let to = match self.kind {
                LogKind::Rename => tf("to \"{name}\"", &[("name", &self.to)]),
                LogKind::Move | LogKind::Copy => tf("to {folder}", &[("folder", &self.to)]),
                LogKind::Shared | LogKind::ShareEnded => tf("with {who}", &[("who", &self.to_shown())]),
                _ => self.to.clone(),
            };
            out = if out.is_empty() { to } else { format!("{out} {to}") };
        }
        out
    }
}

/// A page of the activity log, newest first. `next`: ask with `before=<next>` for older ones.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LogPage {
    pub events: Vec<LogEvent>,
    pub next: Option<String>,
}

/// A day in the computer's own time zone, `days_ago` before today: its name ("Today", "Yesterday",
/// "Mon 7 Dec") and where it starts and ends, in seconds.
pub fn log_day(days_ago: u32) -> (String, u64, u64) {
    use chrono::{Duration, Local, TimeZone};
    let day = Local::now().date_naive() - Duration::days(days_ago as i64);
    let start = |d: chrono::NaiveDate| d.and_hms_opt(0, 0, 0).and_then(|t| Local.from_local_datetime(&t).earliest()).map(|t| t.timestamp().max(0) as u64).unwrap_or(0);
    let name = match days_ago {
        0 => crate::words::t("Today").to_string(),
        1 => crate::words::t("Yesterday").to_string(),
        _ => {
            use chrono::Datelike;
            crate::words::tf("{weekday} {day} {month}", &[("weekday", &crate::words::day_short(day.weekday().num_days_from_monday())), ("day", &day.day()), ("month", &crate::words::month_short(day.month()))])
        }
    };
    (name, start(day), start(day + Duration::days(1)))
}

/// The first lines of a text file (`/api/head`), for its small picture in the list.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Head {
    pub lines: Vec<String>,
}

// ───────────────────────── editing a text file in the page ─────────────────────────

/// A text or code file is opened in the page's own editor only up to this size.
pub const TEXT_EDIT_MOST: u64 = 2_000_000;

/// A text file to edit (`GET /api/text/open`): all of it, exactly as it is, and its stamp (size, time and
/// identity) so a save can tell whether it changed meanwhile.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TextToEdit {
    pub text: String,
    pub stamp: String,
    /// The person may save it here (the place is "Can edit" and they may add files).
    pub may_save: bool,
    /// Why not, when they may not.
    pub why: String,
}

/// Saving a text file (`POST /api/text/save`). `overwrite`: save even when it changed since `stamp`
/// (what was there goes to the trash first).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TextSave {
    pub root: String,
    pub path: String,
    pub text: String,
    pub stamp: String,
    pub overwrite: bool,
}

/// A text file was saved: its new stamp, and a sentence.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TextSaved {
    pub stamp: String,
    pub text: String,
}

/// A save that wasn't done because the file `changed` or is `gone` since it was opened (answered with 409).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SaveConflict {
    pub conflict: String,
    pub text: String,
}

// ───────────────────────── groups and rights ─────────────────────────

fn yes() -> bool {
    true
}

/// What a person may do. All on unless switched off; a right is off when it is off for the person or for
/// any group they are in. Admins have every right and no space limit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rights {
    /// Uploading files, making new folders and text files, saving a pad as a file.
    pub upload: bool,
    /// Downloading files and folders (as zip files). Looking at them stays.
    pub download: bool,
    /// Making sharing links.
    pub links: bool,
    /// Sharing folders with people and groups.
    pub share: bool,
    /// The Scratchpad.
    pub pad: bool,
    /// Emptying the trash, and deleting from it for good.
    pub empty_trash: bool,
    /// The most the person's own files may hold, in MB (1 MB = 1,000,000 bytes); 0: no limit.
    pub space_mb: u64,
}

impl Default for Rights {
    fn default() -> Self {
        Rights { upload: true, download: true, links: true, share: true, pad: true, empty_trash: true, space_mb: 0 }
    }
}

impl Rights {
    /// What someone has who is the person and in all of `groups`: each right only when all have it,
    /// and the smallest space limit that is set.
    pub fn and(&self, other: &Rights) -> Rights {
        let space = match (self.space_mb, other.space_mb) {
            (0, b) => b,
            (a, 0) => a,
            (a, b) => a.min(b),
        };
        Rights {
            upload: self.upload && other.upload,
            download: self.download && other.download,
            links: self.links && other.links,
            share: self.share && other.share,
            pad: self.pad && other.pad,
            empty_trash: self.empty_trash && other.empty_trash,
            space_mb: space,
        }
    }
}

/// A group that may use a section, to look or to change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionGroup {
    pub id: String,
    pub writable: bool,
}

/// A group as an admin sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupView {
    #[serde(default)]
    pub audit_log: bool,
    pub id: String,
    pub name: String,
    /// Ids of people.
    pub members: Vec<String>,
    /// Filled by the directory or the sign-in provider, by its name.
    pub directory: bool,
    pub rights: Rights,
}

/// A group as anyone may see it when sharing (`GET /api/groups`): its id and name, nothing else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupName {
    pub id: String,
    pub name: String,
}

impl ShareView {
    /// Who it was given to, as shown: a person's name, or a group's name with "(group)".
    pub fn receiver(&self) -> String {
        if self.group.is_empty() {
            self.to.shown_name().to_string()
        } else {
            crate::words::tf("{group} (group)", &[("group", &self.group)])
        }
    }
}

/// A key for other programs, as its person and admins see it (`GET /api/keys`, `GET /api/keys/all`):
/// never the key itself, nor its hash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyInfo {
    pub id: String,
    pub name: String,
    /// May change things; false: may only look. A limited key: may change things somewhere (see `limit`).
    pub change: bool,
    /// Seconds since 1970.
    pub made: u64,
    /// 0: never used.
    pub last_used: u64,
    /// The last day it works ("2027-03-31"); empty: no end.
    pub last_day: String,
    /// Its first characters ("ffk_3fa9"), to tell keys apart.
    pub start: String,
    /// Whose it is: the sign-in name.
    pub owner: String,
    /// What it sees; None: everything its person sees.
    #[serde(default)]
    pub limit: Option<KeyLimit>,
}

/// What a limited key sees. Such a key works only for agents (`/mcp`), never on the rest of the API.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyLimit {
    /// The Scratchpad: the person's pads and those shared with them.
    pub pads: bool,
    /// May write pads; None (keys from before each had its own): as the key's `change` says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads_change: Option<bool>,
    pub places: Vec<KeyPlace>,
}

impl KeyLimit {
    /// What each thing the key sees may be used for: true, also written. `change` is the key's own.
    pub fn writes(&self, change: bool) -> Vec<bool> {
        self.pads.then(|| self.pads_change.unwrap_or(change)).into_iter().chain(self.places.iter().map(|p| p.change.unwrap_or(change))).collect()
    }
    /// Some may be written and some only read.
    pub fn mixed(&self, change: bool) -> bool {
        let w = self.writes(change);
        w.contains(&true) && w.contains(&false)
    }
}

/// One place a limited key sees, or one folder (or file) in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyPlace {
    /// The place's id.
    pub root: String,
    /// Its name when the key was made (the server fills it in).
    #[serde(default)]
    pub name: String,
    /// "/" is all of it.
    pub path: String,
    /// May write here; None (keys from before each had its own): as the key's `change` says. Of a place and a
    /// folder in it, both named, the folder's own counts in the folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<bool>,
}

/// A change to keys (`POST /api/keys`, only signed in on the page, never with a key).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum KeyOp {
    /// `last_day`: "2027-03-31", or empty for no end.
    /// `limit`: what it sees; None: everything the person sees. `change` counts for what doesn't say it itself.
    Make {
        name: String,
        change: bool,
        last_day: String,
        #[serde(default)]
        limit: Option<KeyLimit>,
    },
    /// One's own; an admin's, anyone's.
    End { id: String },
}

/// The answer to a change to keys: the person's keys now, and a new key once, right after it was made.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct KeyAnswer {
    pub made: Option<String>,
    pub keys: Vec<KeyInfo>,
}

// ───────────────────────── the control panel's own (plan 022) ─────────────────────────

/// The biggest picture an admin may give this Fileflop, in bytes.
pub const MOST_PICTURE: usize = 512 * 1024;

/// Whole features, switched on or off for everyone (`AdminOp::SetFeatures`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Features {
    pub sharing: bool,
    pub pads: bool,
    pub comments: bool,
    pub folder_uploads: bool,
    /// "Edit in …" (plan 026); on when a request doesn't name it.
    #[serde(default = "on")]
    pub editing: bool,
    /// Looking for a newer version once a day; on when a request doesn't name it.
    #[serde(default = "on")]
    pub updates: bool,
    /// Addresses for files and folders (plan 052); on when a request doesn't name it.
    #[serde(default = "on")]
    pub addresses: bool,
    /// Agents work inside documents (plan 061); on when a request doesn't name it.
    #[serde(default = "on")]
    pub agent_documents: bool,
}

fn on() -> bool {
    true
}

impl Features {
    pub fn of(s: &ServerSettings) -> Features {
        Features { sharing: s.sharing, pads: s.pads, comments: s.comments, folder_uploads: s.folder_uploads, editing: s.editing, updates: s.updates, addresses: s.addresses, agent_documents: s.agent_documents }
    }
}

/// What anyone may know of this Fileflop before signing in, and nothing else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    /// The name shown ("Fileflop" when none was given).
    pub name: String,
    /// 0: Fileflop's own logo. Else the picture is at `PICTURE_ROUTE`; this number changes with it.
    pub picture: u64,
    /// The theme of people who haven't chosen one; empty: like the system.
    pub theme: String,
    /// What "like the system" is here on a light and on a dark system (`FILEFLOP_THEME_LIGHT`,
    /// `FILEFLOP_THEME_DARK`); empty: Fileflop's own, Sand and Ember.
    pub auto_light: String,
    pub auto_dark: String,
    /// What is behind the sign-in screen (`FILEFLOP_SIGN_IN_BACKGROUND`): empty is the theme's plain colour,
    /// "scenic" a painted sky over hills in the theme's colours.
    #[serde(default)]
    pub sign_in_background: String,
    /// The languages people can choose (codes, in the order of `words::LANGS`; never empty) and the default
    /// one, for people who haven't chosen and for the sign-in screen (plan 043).
    pub languages: Vec<String>,
    pub language: String,
    /// The browser-tab icon handed out now (one of `meta::TAB_ICONS`, never "logo" without a logo; plan 050).
    #[serde(default)]
    pub tab_icon: String,
}

impl Default for Looks {
    fn default() -> Self {
        let (languages, language) = crate::words::settle(&[], "");
        Looks { name: crate::meta::DEFAULT_NAME.into(), picture: 0, theme: String::new(), auto_light: String::new(), auto_dark: String::new(), sign_in_background: String::new(), languages, language, tab_icon: crate::meta::TAB_ICONS[0].into() }
    }
}

impl Looks {
    pub fn of(s: &ServerSettings) -> Looks {
        Looks { name: s.shown_name().to_string(), picture: s.picture, theme: s.theme.clone(), tab_icon: crate::meta::tab_icon_shown(&s.tab_icon, s.picture > 0).into(), ..Looks::default() }
    }

    /// What the page puts after the tab icon's address (`/favicon.svg?v=…`), so a new choice, or a new logo
    /// chosen as the icon, is fetched at once.
    pub fn tab_icon_mark(&self) -> String {
        if self.tab_icon == "logo" {
            format!("logo-{}", self.picture)
        } else {
            self.tab_icon.clone()
        }
    }
}

/// Where this Fileflop's own picture is served (a PNG), to anyone.
pub const PICTURE_ROUTE: &str = "/api/looks/picture";

/// One sharing link of anyone, as an admin sees it in the control panel (`GET /api/links/all`): never the
/// whole token, only its first characters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkInfo {
    /// Stands for the link when ending it; made from the token, but the token can't be found from it.
    pub id: String,
    /// The token's first characters, to tell links apart.
    pub start: String,
    /// Who made it (the sign-in name); empty: not known (made before this was kept, in a shared section or mount).
    pub by: String,
    /// The place it is in: "alice's files", a shared section, a mount.
    pub place: String,
    /// Inside the place: "/Projects/plan.txt".
    pub path: String,
    pub made: u64,
    /// Seconds since 1970; None: never ends.
    pub ends: Option<u64>,
    pub ended: bool,
    /// Files downloaded through it.
    pub downloads: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_mails_name_a_place_and_a_folder() {
        assert_eq!(open_link("#open=p1abc"), Some(("p1abc".into(), String::new())));
        assert_eq!(open_link("#open=home-u1&path=/Projects/Plan%202027"), Some(("home-u1".into(), "Projects/Plan 2027".into())));
        assert_eq!(open_link("open=home-u1&path=/a%26b%23c"), Some(("home-u1".into(), "a&b#c".into())));
        assert_eq!(open_link(""), None);
        assert_eq!(open_link("#something-else"), None);
        assert_eq!(open_link("#open=home-u1&path=/../x"), None);
        assert_eq!(open_link("#open=a%2Fb"), None, "a place id is letters, digits and dashes");
        assert_eq!(open_link("#open=home-u1&path=%zz"), None);
        assert_eq!(open_link("#open=collection%3Ak12ab"), Some(("collection:k12ab".into(), String::new())), "a collection shared with the person");
        assert_eq!(open_link("#open=collection%3A"), None);
        assert_eq!(open_link("#open=collection%3Ak1%2F..%2Fx"), None);
    }
}

// ───────────────────────── encrypted downloads ─────────────────────────

/// A default password for encrypted downloads has at least this many characters.
pub const ZIP_PASSWORD_MIN: usize = 8;
/// And at most this many.
pub const ZIP_PASSWORD_MAX: usize = 200;

/// The password of an encrypted download.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ZipPassword {
    /// The person's default password, kept by the server.
    Mine,
    /// One typed for this download.
    Typed(String),
    /// The server makes one, and says it once.
    Generate,
}

/// `POST /api/download`: get a download ready. The server checks the things like any download, and
/// answers with a ticket that `GET /api/ticket/<ticket>` turns into the download, once, within a minute,
/// in this session only. (So no password is ever in an address.)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadAsk {
    pub root: String,
    pub paths: Vec<String>,
    /// Encrypted or not; None: as the person's settings say (`Prefs::encrypt`).
    pub encrypt: Option<bool>,
    pub password: ZipPassword,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadReady {
    pub ticket: String,
    /// The file's name as it will be saved ("Photos.zip").
    pub name: String,
    pub encrypted: bool,
    /// Only a password the server made: shown once, never again.
    pub password: Option<String>,
}

/// `POST /api/prefs/zip-password`: set the default password (None: remove it). Answered with the
/// person's `Prefs`, which say only whether one is set.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZipPasswordSet {
    pub password: Option<String>,
}
