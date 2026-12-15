//! Nothing typed is lost: a form of the control panel keeps what the server has beside what is typed, so a
//! page left and opened again still holds what was typed, and the save bar knows what is not saved yet.

/// A form whose typing is kept apart from what the server has (`Snap`: what is typed, without a secret).
pub trait Draft {
    type Snap: Clone + PartialEq;
    /// What is typed now.
    fn snap(&self) -> Self::Snap;
    /// Puts this in the form's fields.
    fn put(&mut self, s: Self::Snap);
    /// What the server has, once it said.
    fn saved(&self) -> Option<&Self::Snap>;
    fn set_saved(&mut self, s: Self::Snap);
    /// A password or key typed in. It is only ever in this page's memory: never compared with what is saved
    /// (the server doesn't send it back), never shown, and gone once saved or discarded.
    fn secret(&self) -> &str {
        ""
    }
    fn clear_secret(&mut self) {}

    /// Something typed isn't saved yet.
    fn dirty(&self) -> bool {
        self.saved().is_some_and(|s| *s != self.snap()) || !self.secret().is_empty()
    }

    /// What the server has now. What is typed and not saved stays; a form not changed shows the new state.
    fn load(&mut self, server: Self::Snap) {
        if !self.dirty() {
            self.put(server.clone());
        }
        self.set_saved(server);
    }

    /// Back to what is saved.
    fn discard(&mut self) {
        if let Some(s) = self.saved().cloned() {
            self.put(s);
        }
        self.clear_secret();
    }

    /// The server took `sent` (and the secret sent with it): that is what is saved now. What was typed
    /// meanwhile stays unsaved.
    fn sent(&mut self, sent: Self::Snap, secret_sent: &str) {
        self.set_saved(sent);
        if self.secret() == secret_sent {
            self.clear_secret();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A form with a name and a password.
    #[derive(Default)]
    struct Form {
        name: String,
        password: String,
        saved: Option<String>,
    }

    impl Draft for Form {
        type Snap = String;
        fn snap(&self) -> String {
            self.name.clone()
        }
        fn put(&mut self, s: String) {
            self.name = s;
        }
        fn saved(&self) -> Option<&String> {
            self.saved.as_ref()
        }
        fn set_saved(&mut self, s: String) {
            self.saved = Some(s);
        }
        fn secret(&self) -> &str {
            &self.password
        }
        fn clear_secret(&mut self) {
            self.password.clear();
        }
    }

    #[test]
    fn a_change_is_seen_and_undone_by_typing_it_back() {
        let mut f = Form::default();
        assert!(!f.dirty(), "nothing said yet, nothing to save");
        f.load("alice".into());
        assert_eq!(f.name, "alice");
        assert!(!f.dirty());
        f.name = "alice2".into();
        assert!(f.dirty());
        f.name = "alice".into();
        assert!(!f.dirty(), "typed back as it was: nothing to save");
    }

    #[test]
    fn leaving_and_coming_back_keeps_what_was_typed() {
        let mut f = Form::default();
        f.load("alice".into());
        f.name = "typed".into();
        // Opening the page again asks the server again; someone else changed it meanwhile.
        f.load("bob".into());
        assert_eq!(f.name, "typed", "what was typed stays");
        assert_eq!(f.saved(), Some(&"bob".to_string()));
        assert!(f.dirty());
        // A form not changed shows what the server has now.
        let mut g = Form::default();
        g.load("alice".into());
        g.load("bob".into());
        assert_eq!(g.name, "bob");
    }

    #[test]
    fn saving_and_discarding() {
        let mut f = Form::default();
        f.load("alice".into());
        f.name = "carol".into();
        f.sent("carol".into(), "");
        assert!(!f.dirty(), "saved");
        f.name = "dana".into();
        f.discard();
        assert_eq!(f.name, "carol");
        assert!(!f.dirty());
    }

    #[test]
    fn a_save_that_fails_keeps_what_was_typed() {
        let mut f = Form::default();
        f.load("alice".into());
        f.name = "x".into();
        f.password = "secret-typed".into();
        // (Nothing is done to the form when the server says no: `sent` is only called on a yes.)
        assert!(f.dirty());
        assert_eq!(f.name, "x");
        assert_eq!(f.password, "secret-typed");
        // Asked again meanwhile: still kept.
        f.load("alice".into());
        assert_eq!(f.name, "x");
        assert_eq!(f.password, "secret-typed");
    }

    #[test]
    fn a_secret_counts_as_a_change_and_goes_once_saved_or_discarded() {
        let mut f = Form::default();
        f.load("alice".into());
        f.password = "hunter".into();
        assert!(f.dirty(), "a password typed is a change, though the fields are as saved");
        f.load("alice".into());
        assert_eq!(f.password, "hunter", "asking the server again doesn't drop it");
        f.sent("alice".into(), "hunter");
        assert!(f.password.is_empty(), "saved: not kept");
        assert!(!f.dirty());
        f.password = "other".into();
        f.discard();
        assert!(f.password.is_empty(), "discarded: not kept");
        // A secret typed again while the save was on its way stays, to be saved.
        f.password = "first".into();
        let sent = f.password.clone();
        f.password = "second".into();
        f.sent("alice".into(), &sent);
        assert_eq!(f.password, "second");
        assert!(f.dirty());
    }
}
