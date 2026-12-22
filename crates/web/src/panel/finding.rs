//! "Find a setting" at the top of the control panel's list: which pages hold the words typed, in their title,
//! in a label on them, or as an environment variable they show. Without any drawing, so it can be tested.

use super::Page;
use crate::lang::look;

/// The variables of numbered shared sections and mounts (`env::SECTION_FIELDS`, `env::MOUNT_FIELDS`), as words.
pub const SECTION_ENV: &[&str] = &[
    "FILEFLOP_SECTION_<n>_NAME",
    "FILEFLOP_SECTION_<n>_FOLDER",
    "FILEFLOP_SECTION_<n>_WRITABLE",
    "FILEFLOP_SECTION_<n>_EVERYONE",
    "FILEFLOP_SECTION_<n>_GROUPS",
    "FILEFLOP_SECTION_<n>_ENCRYPT",
    "FILEFLOP_SECTION_<n>_QUOTA_MB",
];
pub const MOUNT_ENV: &[&str] = &[
    "FILEFLOP_MOUNT_<n>_NAME",
    "FILEFLOP_MOUNT_<n>_KIND",
    "FILEFLOP_MOUNT_<n>_FOLDER",
    "FILEFLOP_MOUNT_<n>_NFS_SOURCE",
    "FILEFLOP_MOUNT_<n>_FTP_HOST",
    "FILEFLOP_MOUNT_<n>_FTP_PORT",
    "FILEFLOP_MOUNT_<n>_FTP_USER",
    "FILEFLOP_MOUNT_<n>_FTP_PASSWORD",
    "FILEFLOP_MOUNT_<n>_FTP_DIR",
    "FILEFLOP_MOUNT_<n>_S3_ENDPOINT",
    "FILEFLOP_MOUNT_<n>_S3_REGION",
    "FILEFLOP_MOUNT_<n>_S3_BUCKET",
    "FILEFLOP_MOUNT_<n>_S3_PREFIX",
    "FILEFLOP_MOUNT_<n>_S3_ACCESS_KEY",
    "FILEFLOP_MOUNT_<n>_S3_SECRET_KEY",
    "FILEFLOP_MOUNT_<n>_S3_PATH_STYLE",
    "FILEFLOP_MOUNT_<n>_SMB_SERVER",
    "FILEFLOP_MOUNT_<n>_SMB_PORT",
    "FILEFLOP_MOUNT_<n>_SMB_SHARE",
    "FILEFLOP_MOUNT_<n>_SMB_DIR",
    "FILEFLOP_MOUNT_<n>_SMB_DOMAIN",
    "FILEFLOP_MOUNT_<n>_SMB_USER",
    "FILEFLOP_MOUNT_<n>_SMB_PASSWORD",
    "FILEFLOP_MOUNT_<n>_WRITABLE",
    "FILEFLOP_MOUNT_<n>_EVERYONE",
    "FILEFLOP_MOUNT_<n>_GROUPS",
    "FILEFLOP_MOUNT_<n>_ENCRYPT",
];

/// A page found, and what on it was matched.
pub struct Hit {
    pub page: &'static Page,
    /// The caption of the card that holds the word ("" when none, or when the title matched).
    pub caption: &'static str,
    /// The label or variable matched; None when the title was.
    pub word: Option<String>,
}

/// A number typed in a numbered variable stands for any number: "FILEFLOP_SECTION_2_NAME" finds
/// "FILEFLOP_SECTION_<n>_NAME". (Only a part between underscores that is all digits: "S3" stays.)
fn numbered(q: &str) -> String {
    q.split('_').map(|part| if !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()) { "<n>" } else { part }).collect::<Vec<_>>().join("_")
}

/// Whether `word` holds what was typed (`q`, in lower case): anywhere in it, whatever the capitals; a number
/// in a numbered variable; a secret's variable also as its `_FILE` form.
pub fn matches(word: &str, q: &str) -> bool {
    let w = word.to_lowercase();
    if q.is_empty() {
        return false;
    }
    if w.contains(q) || (w.contains("<n>") && w.contains(&numbered(q))) {
        return true;
    }
    match q.strip_suffix("_file") {
        Some(base) if !base.is_empty() && fileflop_shared::env::is_secret(word) => w.contains(base) || (w.contains("<n>") && w.contains(&numbered(base))),
        _ => false,
    }
}

/// The pages that hold `typed`, in the order given, in English or in the language shown. Empty words: every
/// page, nothing matched.
pub fn find(pages: impl Iterator<Item = &'static Page>, typed: &str) -> Vec<Hit> {
    find_with(pages, typed, &|w| look(w))
}

/// The same, with the words of the language shown given by `shown`.
pub fn find_with(pages: impl Iterator<Item = &'static Page>, typed: &str, shown: &dyn Fn(&'static str) -> &'static str) -> Vec<Hit> {
    let q = typed.trim().to_lowercase();
    pages
        .filter_map(|page| {
            if q.is_empty() || page.title.to_lowercase().contains(&q) || shown(page.title).to_lowercase().contains(&q) {
                return Some(Hit { page, caption: "", word: None });
            }
            // (A card's caption is a label too.)
            let words = page.words.iter().flat_map(|(cap, ws)| std::iter::once(*cap).filter(|c| !c.is_empty()).chain(ws.iter().copied()).map(move |w| (*cap, w)));
            let env = page.env.iter().flat_map(|(cap, ws)| ws.iter().map(move |w| (*cap, *w)));
            // (In the language shown, and in English.)
            words.chain(env).find(|(_, w)| matches(w, &q) || matches(shown(w), &q)).map(|(caption, w)| Hit { page, caption, word: Some(w.to_string()) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::pages;
    use fileflop_shared::env;

    fn ids(typed: &str) -> Vec<&'static str> {
        find(pages(), typed).iter().map(|h| h.page.id).collect()
    }

    #[test]
    fn finding_ignores_capitals_and_finds_inside_words() {
        assert_eq!(ids("bind dn"), ["sign-in"]);
        assert_eq!(ids("BIND DN"), ["sign-in"]);
        assert_eq!(ids("ldap / active"), ["sign-in"]);
        // In the middle of a word: "Storage quota".
        assert!(ids("uota").contains(&"groups"));
        // A page's own title.
        assert_eq!(find(pages(), "branding")[0].word, None);
        // Spaces around are left out.
        assert_eq!(ids("  smtp "), ["mail"]);
    }

    #[test]
    fn previews_and_editors_are_found_on_one_page() {
        // What was on Previews and on Office editors is on "Previews and editors" now, in its own card.
        for (typed, caption) in [("ffmpeg", "Previews"), ("ghostscript", "Previews"), ("wordcraft", "Office editors"), ("pdfcraft", "Office editors"), ("check again", "Office editors")] {
            let h = find(pages(), typed);
            assert_eq!(h[0].page.id, "files", "{typed}");
            assert_eq!(h[0].caption, caption, "{typed}");
        }
        // The page's own name, and the editors' old one.
        assert!(ids("previews and editors").contains(&"files"));
        assert!(ids("office editors").contains(&"files"));
        // The switch for editing is on Features as well as on its own page.
        let editing = ids("editing in the browser");
        assert!(editing.contains(&"files") && editing.contains(&"features"), "{editing:?}");
        assert!(ids("sharing links").contains(&"features"));
    }

    #[test]
    fn finding_nothing_gives_nothing_and_nothing_typed_gives_every_page() {
        assert!(ids("zebra crossing").is_empty());
        assert_eq!(ids("").len(), pages().count());
        assert_eq!(ids("   ").len(), pages().count());
    }

    #[test]
    fn a_word_found_says_which_card_holds_it() {
        let h = find(pages(), "bind dn");
        assert_eq!(h[0].caption, "LDAP / Active Directory");
        assert_eq!(h[0].word.as_deref(), Some("Bind DN"));
        let h = find(pages(), "issuer");
        assert_eq!(h[0].caption, "OpenID Connect (OIDC)");
    }

    /// Every variable of the environment a page of the panel can show, typed in full, finds that page.
    #[test]
    fn every_environment_variable_the_panel_shows_is_found() {
        let mut all: Vec<String> = [env::OIDC, env::LDAP, env::MAIL, env::EMBEDDINGS].concat().iter().map(|s| s.to_string()).collect();
        all.extend([env::MY_FILES_FOR_MEMBERS, env::MEMBERS_ADD_STORAGE, env::HOME_TEMPLATE, env::HOME_QUOTA_MB, env::LDAP_SYNC_HOURS, env::ENCRYPT_FILES, env::LINK_DAYS, env::TAB_ICON, env::ADDRESSES, env::LANGUAGES, env::LANGUAGE, env::SIGN_IN_APPROVAL].map(String::from));
        // Named in the panel's own sentences.
        all.extend(["FILEFLOP_PUBLIC_URL", "FILEFLOP_ENCRYPTION_KEY_FILE", "FILEFLOP_ENCRYPTION_OLD_KEY_FILES"].map(String::from));
        // Numbered places, with a number as an operator types it.
        all.extend(env::SECTION_FIELDS.iter().map(|f| format!("FILEFLOP_SECTION_1_{f}")));
        all.extend(env::MOUNT_FIELDS.iter().map(|f| format!("FILEFLOP_MOUNT_12_{f}")));
        for v in &all {
            assert!(!find(pages(), v).is_empty(), "{v} isn't found");
        }
        // A secret also as the file it is read from.
        for v in ["FILEFLOP_OIDC_CLIENT_SECRET_FILE", "FILEFLOP_MAIL_PASSWORD_FILE", "FILEFLOP_MOUNT_3_S3_SECRET_KEY_FILE"] {
            assert!(!find(pages(), v).is_empty(), "{v} isn't found");
        }
        assert_eq!(ids("FILEFLOP_MAIL_HOST"), ["mail"]);
        assert_eq!(ids("fileflop_section_1_name"), ["sections"]);
        assert_eq!(ids("FILEFLOP_MOUNT_2_KIND"), ["mounts"]);
        // Not a secret: no "_FILE" form.
        assert!(ids("FILEFLOP_MAIL_HOST_FILE").is_empty());
    }

    #[test]
    fn a_setting_is_found_in_the_language_shown_and_in_english() {
        let table = crate::lang::table();
        let dutch = |w: &'static str| -> &'static str {
            // (The table lives as long as the test; the words are copied out for the 'static the pages have.)
            fileflop_shared::words::translate(&table, 1, w).map(|s| &*Box::leak(s.to_string().into_boxed_str())).unwrap_or(w)
        };
        let ids = |typed: &str| find_with(pages(), typed, &dutch).iter().map(|h| h.page.id).collect::<Vec<_>>();
        assert!(ids("talen").contains(&"languages"), "{:?}", ids("talen"));
        assert!(ids("standaardtaal").contains(&"languages"), "a card's caption in Dutch");
        assert!(ids("languages").contains(&"languages"), "and still in English");
        assert!(ids("FILEFLOP_LANGUAGE").contains(&"languages"));
    }

    #[test]
    fn the_numbered_variables_are_all_there() {
        assert_eq!(SECTION_ENV.len(), env::SECTION_FIELDS.len());
        assert_eq!(MOUNT_ENV.len(), env::MOUNT_FIELDS.len());
        for f in env::SECTION_FIELDS {
            assert!(SECTION_ENV.contains(&format!("FILEFLOP_SECTION_<n>_{f}").as_str()), "{f}");
        }
        for f in env::MOUNT_FIELDS {
            assert!(MOUNT_ENV.contains(&format!("FILEFLOP_MOUNT_<n>_{f}").as_str()), "{f}");
        }
    }

    #[test]
    fn numbers_typed_stand_for_any_number_only_in_numbered_variables() {
        assert!(matches("FILEFLOP_SECTION_<n>_NAME", "fileflop_section_7_name"));
        assert!(matches("FILEFLOP_SECTION_<n>_NAME", "section_42"));
        assert!(matches("FILEFLOP_MOUNT_<n>_S3_BUCKET", "fileflop_mount_2_s3_bucket"));
        assert!(!matches("Port", "587"));
        assert!(!matches("Port", ""));
    }
}
