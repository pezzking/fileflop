//! The names of the settings the server takes from its environment (plan 025), known to the page too:
//! it shows a setting given this way as "set by the environment" and offers no way to change it.
//!
//! Sign-in through an organisation (OpenID Connect) and a directory (LDAP), and e-mail, are one variable
//! per field. Shared sections and mounts are numbered: `FILEFLOP_SECTION_1_NAME`, `FILEFLOP_MOUNT_2_KIND`.
//! A secret is also taken from a file: `FILEFLOP_OIDC_CLIENT_SECRET_FILE=/run/secrets/oidc`.

use serde::{Deserialize, Serialize};

pub const OIDC_ENABLED: &str = "FILEFLOP_OIDC_ENABLED";
pub const OIDC_ISSUER: &str = "FILEFLOP_OIDC_ISSUER";
pub const OIDC_CLIENT_ID: &str = "FILEFLOP_OIDC_CLIENT_ID";
pub const OIDC_CLIENT_SECRET: &str = "FILEFLOP_OIDC_CLIENT_SECRET";
pub const OIDC_CREATE_ACCOUNTS: &str = "FILEFLOP_OIDC_CREATE_ACCOUNTS";
pub const OIDC_ADMIN_GROUP: &str = "FILEFLOP_OIDC_ADMIN_GROUP";
pub const OIDC_MAINTAINER_GROUP: &str = "FILEFLOP_OIDC_MAINTAINER_GROUP";
pub const OIDC_AUDITLOG_GROUP: &str = "FILEFLOP_OIDC_AUDITLOG_GROUP";
pub const LDAP_AUDITLOG_GROUP: &str = "FILEFLOP_LDAP_AUDITLOG_GROUP";
pub const OIDC_GROUPS: &str = "FILEFLOP_OIDC_GROUPS";
pub const OIDC_GROUPS_SCOPE: &str = "FILEFLOP_OIDC_GROUPS_SCOPE";

pub const LDAP_ENABLED: &str = "FILEFLOP_LDAP_ENABLED";
pub const LDAP_ADDRESS: &str = "FILEFLOP_LDAP_ADDRESS";
pub const LDAP_STARTTLS: &str = "FILEFLOP_LDAP_STARTTLS";
pub const LDAP_BIND_DN: &str = "FILEFLOP_LDAP_BIND_DN";
pub const LDAP_BIND_PASSWORD: &str = "FILEFLOP_LDAP_BIND_PASSWORD";
pub const LDAP_BASE: &str = "FILEFLOP_LDAP_BASE";
pub const LDAP_FILTER: &str = "FILEFLOP_LDAP_FILTER";
pub const LDAP_ID_ATTRIBUTE: &str = "FILEFLOP_LDAP_ID_ATTRIBUTE";
pub const LDAP_NAME_ATTRIBUTE: &str = "FILEFLOP_LDAP_NAME_ATTRIBUTE";
pub const LDAP_MEMBER_GROUP: &str = "FILEFLOP_LDAP_MEMBER_GROUP";
pub const LDAP_ADMIN_GROUP: &str = "FILEFLOP_LDAP_ADMIN_GROUP";
pub const LDAP_MAINTAINER_GROUP: &str = "FILEFLOP_LDAP_MAINTAINER_GROUP";
pub const LDAP_JOIN_BY_NAME: &str = "FILEFLOP_LDAP_JOIN_BY_NAME";
pub const LDAP_CREATE_ACCOUNTS: &str = "FILEFLOP_LDAP_CREATE_ACCOUNTS";
pub const LDAP_JOIN_PROVIDER: &str = "FILEFLOP_LDAP_JOIN_PROVIDER";
pub const LDAP_JOIN_CLAIM: &str = "FILEFLOP_LDAP_JOIN_CLAIM";
pub const LDAP_JOIN_ATTRIBUTE: &str = "FILEFLOP_LDAP_JOIN_ATTRIBUTE";
/// What the list of people who may sign in ("Who may sign in" on the Sign-in page) is compared with: a claim
/// of the provider's ID token (not set: preferred_username), and an attribute of the directory (not set: the
/// one the filter compares the typed name with). Only given this way; giving one doesn't switch its way in on.
pub const OIDC_USERNAME_CLAIM: &str = "FILEFLOP_OIDC_USERNAME_CLAIM";
pub const LDAP_USERNAME_CLAIM: &str = "FILEFLOP_LDAP_USERNAME_CLAIM";
/// "Others may ask for access" (plan 058): someone of the provider or the directory who isn't named or in a
/// group gets a waiting account at their first sign-in, for an admin to approve. true or false. Written to the
/// accounts file too, like the groups: taking the line out leaves it as it was.
pub const SIGN_IN_APPROVAL: &str = "FILEFLOP_SIGN_IN_APPROVAL";
/// Not `…_CA_FILE`: a name ending in `_FILE` means "the value is in this file".
pub const OIDC_CA_CERT: &str = "FILEFLOP_OIDC_CA_CERT";
pub const LDAP_CA_CERT: &str = "FILEFLOP_LDAP_CA_CERT";

pub const MAIL_ENABLED: &str = "FILEFLOP_MAIL_ENABLED";
pub const MAIL_HOST: &str = "FILEFLOP_MAIL_HOST";
pub const MAIL_PORT: &str = "FILEFLOP_MAIL_PORT";
pub const MAIL_SECURITY: &str = "FILEFLOP_MAIL_SECURITY";
pub const MAIL_USER: &str = "FILEFLOP_MAIL_USER";
pub const MAIL_PASSWORD: &str = "FILEFLOP_MAIL_PASSWORD";
pub const MAIL_FROM_ADDRESS: &str = "FILEFLOP_MAIL_FROM_ADDRESS";
pub const MAIL_FROM_NAME: &str = "FILEFLOP_MAIL_FROM_NAME";
pub const MAIL_PUBLIC_URL: &str = "FILEFLOP_MAIL_PUBLIC_URL";

/// Search by meaning, through an embedding server of one's own (meaning.rs).
pub const EMBEDDINGS_ENABLED: &str = "FILEFLOP_EMBEDDINGS_ENABLED";
pub const EMBEDDINGS_URL: &str = "FILEFLOP_EMBEDDINGS_URL";
pub const EMBEDDINGS_MODEL: &str = "FILEFLOP_EMBEDDINGS_MODEL";
pub const EMBEDDINGS_KEY: &str = "FILEFLOP_EMBEDDINGS_KEY";
pub const EMBEDDINGS_QUERY_PREFIX: &str = "FILEFLOP_EMBEDDINGS_QUERY_PREFIX";
pub const EMBEDDINGS_TEXT_PREFIX: &str = "FILEFLOP_EMBEDDINGS_TEXT_PREFIX";
pub const EMBEDDINGS_ENCRYPTED: &str = "FILEFLOP_EMBEDDINGS_ENCRYPTED";
pub const EMBEDDINGS_CA_CERT: &str = "FILEFLOP_EMBEDDINGS_CA_CERT";

/// Whether people who are not admins have their own files ("My files"): 1 (the default) or 0.
pub const MY_FILES_FOR_MEMBERS: &str = "FILEFLOP_MY_FILES_FOR_MEMBERS";
/// Where new users' "My files" are made: "<mounted source's name>/users/{name}" ({name}: the sign-in name
/// before the "@"; {login}: the whole sign-in name). Not set: in Fileflop's own storage.
pub const HOME_TEMPLATE: &str = "FILEFLOP_HOME_TEMPLATE";
/// Every how many hours the accounts of the directory's groups are made (as "Sync users now" does), and
/// once at the start; not set or 0: only by the button.
pub const LDAP_SYNC_HOURS: &str = "FILEFLOP_LDAP_SYNC_HOURS";
/// Whether people who are not admins may add external storage of their own (FTP, S3, SMB): 1, or 0 (the default).
pub const MEMBERS_ADD_STORAGE: &str = "FILEFLOP_MEMBERS_ADD_STORAGE";
/// The storage quota, in MB (1 MB = 1,000,000 bytes), of everyone's own files who has no quota of their own or
/// of a group (admins have none); 0: none.
pub const HOME_QUOTA_MB: &str = "FILEFLOP_HOME_QUOTA_MB";

/// How many days a new sharing link works (0: new links don't end; at most 3650). Not set: the control panel's.
pub const LINK_DAYS: &str = "FILEFLOP_LINK_DAYS";

/// The browser-tab icon: orange, dark, white, plain, folder or logo (`meta::TAB_ICONS`). Not set: the control panel's.
pub const TAB_ICON: &str = "FILEFLOP_TAB_ICON";

/// Every folder, file and screen has an address after `#` in the browser (plan 052): 1 (the default) or 0.
/// Not set: the control panel's.
pub const ADDRESSES: &str = "FILEFLOP_ADDRESSES";

/// The languages people can choose, by code ("en,nl,de"), and the default one ("nl") (plan 043).
pub const LANGUAGES: &str = "FILEFLOP_LANGUAGES";
pub const LANGUAGE: &str = "FILEFLOP_LANGUAGE";

/// New files in Fileflop's own storage are encrypted: 1, 0, or read (what was encrypted is still opened).
pub const ENCRYPT_FILES: &str = "FILEFLOP_ENCRYPT_FILES";

pub const OIDC: &[&str] = &[OIDC_ENABLED, OIDC_ISSUER, OIDC_CLIENT_ID, OIDC_CLIENT_SECRET, OIDC_CREATE_ACCOUNTS, OIDC_GROUPS, OIDC_GROUPS_SCOPE, OIDC_CA_CERT];
pub const LDAP: &[&str] = &[LDAP_ENABLED, LDAP_ADDRESS, LDAP_STARTTLS, LDAP_BIND_DN, LDAP_BIND_PASSWORD, LDAP_BASE, LDAP_FILTER, LDAP_ID_ATTRIBUTE, LDAP_NAME_ATTRIBUTE, LDAP_MEMBER_GROUP, LDAP_ADMIN_GROUP, LDAP_MAINTAINER_GROUP, LDAP_JOIN_BY_NAME, LDAP_CREATE_ACCOUNTS, LDAP_JOIN_PROVIDER, LDAP_JOIN_CLAIM, LDAP_JOIN_ATTRIBUTE, LDAP_CA_CERT];
/// The groups that may sign in. The environment's are kept in the accounts file too: when the variable goes,
/// the groups stay as they were and the page can change them (and nobody else gets in).
pub const SIGN_IN_GROUPS: &[&str] = &[OIDC_GROUPS, LDAP_MEMBER_GROUP];
pub const MAIL: &[&str] = &[MAIL_ENABLED, MAIL_HOST, MAIL_PORT, MAIL_SECURITY, MAIL_USER, MAIL_PASSWORD, MAIL_FROM_ADDRESS, MAIL_FROM_NAME, MAIL_PUBLIC_URL];
pub const EMBEDDINGS: &[&str] = &[EMBEDDINGS_ENABLED, EMBEDDINGS_URL, EMBEDDINGS_MODEL, EMBEDDINGS_KEY, EMBEDDINGS_QUERY_PREFIX, EMBEDDINGS_TEXT_PREFIX, EMBEDDINGS_ENCRYPTED, EMBEDDINGS_CA_CERT];

/// The fields of a numbered shared section (`FILEFLOP_SECTION_<n>_<field>`).
pub const SECTION_FIELDS: &[&str] = &["NAME", "FOLDER", "WRITABLE", "EVERYONE", "GROUPS", "ENCRYPT", "QUOTA_MB"];
/// The fields of a numbered mount (`FILEFLOP_MOUNT_<n>_<field>`).
pub const MOUNT_FIELDS: &[&str] = &["NAME", "KIND", "FOLDER", "NFS_SOURCE", "FTP_HOST", "FTP_PORT", "FTP_USER", "FTP_PASSWORD", "FTP_DIR",
    "S3_ENDPOINT", "S3_REGION", "S3_BUCKET", "S3_PREFIX", "S3_ACCESS_KEY", "S3_SECRET_KEY", "S3_PATH_STYLE",
    "SMB_SERVER", "SMB_PORT", "SMB_SHARE", "SMB_DIR", "SMB_DOMAIN", "SMB_USER", "SMB_PASSWORD",
    "WRITABLE", "EVERYONE", "GROUPS", "ENCRYPT"];

/// Secrets: each also taken from a file named by `<name>_FILE`, and never written down or shown.
pub fn is_secret(name: &str) -> bool {
    matches!(name, OIDC_CLIENT_SECRET | LDAP_BIND_PASSWORD | MAIL_PASSWORD | EMBEDDINGS_KEY | "FILEFLOP_ADMIN_PASSWORD") || (name.starts_with("FILEFLOP_MOUNT_") && ["_FTP_PASSWORD", "_S3_SECRET_KEY", "_SMB_PASSWORD"].iter().any(|s| name.ends_with(s)))
}

/// What the environment gives, as an admin's page is told (no values: those are in the settings).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvView {
    /// The variables in use for sign-in, e-mail and search by meaning.
    pub set: Vec<String>,
    /// Fields that stay as they are because a secret beside them is set by the environment (a password
    /// is only sent to the server it was given for): the variables they would have.
    pub held: Vec<String>,
    /// Shared sections and mounts made from the environment: their ids.
    pub places: Vec<String>,
    /// The same, each with the start of its variables ("FILEFLOP_SECTION_2").
    pub place_vars: Vec<(String, String)>,
}

impl EnvView {
    /// Why a field can't be changed on the page, for its hover text (in the page's language); None: it can.
    pub fn lock(&self, name: &str) -> Option<String> {
        if self.set.iter().any(|s| s == name) {
            Some(crate::words::tf("Set by the environment: {name}", &[("name", &name)]))
        } else if self.held.iter().any(|s| s == name) {
            Some(crate::words::t("Kept as it is: the password beside it comes from the environment").into())
        } else {
            None
        }
    }
    pub fn locked(&self, name: &str) -> bool {
        self.lock(name).is_some()
    }
    pub fn any(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.locked(n))
    }
    pub fn all(&self, names: &[&str]) -> bool {
        names.iter().all(|n| self.locked(n))
    }
    pub fn is_place(&self, id: &str) -> bool {
        self.places.iter().any(|p| p == id)
    }
    /// The start of the variables a section or a mount of the environment is made from ("FILEFLOP_MOUNT_1").
    pub fn place_var(&self, id: &str) -> Option<&str> {
        self.place_vars.iter().find(|(p, _)| p == id).map(|(_, v)| v.as_str())
    }
}
