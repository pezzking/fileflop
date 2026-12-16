//! A value that counts its changes, so what is worked out from it once (the selected things in the list's
//! order, the side list's numbers, the rows of the folder tree) is worked out again only when it changed.
//! Every way to change it goes through `DerefMut`, which counts, so no place that changes it can forget to.

use std::ops::{Deref, DerefMut};

#[derive(Default, Debug)]
pub struct Tracked<T> {
    value: T,
    changes: u64,
}

impl<T> Tracked<T> {
    /// Differs from what it was whenever the value may have changed meanwhile.
    pub fn version(&self) -> u64 {
        self.changes
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changes += 1;
        &mut self.value
    }
}

#[cfg(test)]
mod tests {
    use super::Tracked;
    use std::collections::BTreeSet;

    #[test]
    fn every_change_counts_and_reading_does_not() {
        let mut set: Tracked<BTreeSet<u32>> = Tracked::default();
        let v = set.version();
        assert!(set.is_empty() && !set.contains(&1) && set.version() == v);
        set.insert(1);
        let v1 = set.version();
        assert_ne!(v1, v);
        set.retain(|_| true);
        assert_ne!(set.version(), v1);
        let v2 = set.version();
        *set = BTreeSet::new();
        assert_ne!(set.version(), v2);
    }
}
