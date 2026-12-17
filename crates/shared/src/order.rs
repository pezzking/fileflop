//! The order each person puts the rows of their side list in, kept with their choices (`Prefs::side_order`)
//! as one list of ids: places (their ids), external storage (theirs), collections (theirs) and the fixed
//! rows (`PHOTOS` …). The list holds every group; a group is arranged by where its ids stand in it.
//!
//! - A row whose id isn't in the list (a place that came later) goes after those that are, in its usual order.
//! - An id whose row isn't there (a place taken away, or away for now) is passed over, and kept: should the
//!   row come back, it finds its place again (or one near it).
//! - The list is kept short: no id twice, none too long, at most `MOST_IDS` (the newest kept).

/// The fixed rows' ids (never an id of a place or a collection: those hold no colon).
pub const PHOTOS: &str = "view:photos";
pub const RECENT: &str = "view:recent";
pub const STARRED: &str = "view:starred";
pub const SHARED: &str = "view:shared";
pub const TRASH: &str = "view:trash";

/// The parts of the side list under the rows, as ids: they are put in order by their headings.
pub const PART_SHARED: &str = "part:shared";
pub const PART_COLLECTIONS: &str = "part:collections";
pub const PART_FOLDERS: &str = "part:folders";
/// In the order once the person moved a place or a fixed row since they are one list. Without it (an order from
/// before) the places come first and the fixed rows after them, each in its own order.
pub const ONE_LIST: &str = "list:one";

/// Ids kept at most, and the longest id kept.
pub const MOST_IDS: usize = 400;
pub const MOST_ID_LEN: usize = 120;

/// The rows of one group (`ids`, in their usual order), as the person put them: the positions in `ids`,
/// first those the order names, as it has them, then the others as they came.
pub fn arranged(ids: &[&str], order: &[String]) -> Vec<usize> {
    let at = |id: &str| order.iter().position(|o| o == id);
    let mut named: Vec<(usize, usize)> = ids.iter().enumerate().filter_map(|(i, id)| at(id).map(|p| (p, i))).collect();
    named.sort();
    let mut out: Vec<usize> = named.into_iter().map(|(_, i)| i).collect();
    out.extend((0..ids.len()).filter(|i| at(ids[*i]).is_none()));
    out
}

/// The places and the fixed rows (`ids`: first the places, `places` of them, in their usual order) as one list, as the
/// person put them. A row the order doesn't name goes under the one it usually follows, so that a new section stands
/// by the other sections and not under Trash.
pub fn arranged_together(ids: &[&str], places: usize, order: &[String]) -> Vec<usize> {
    let places = places.min(ids.len());
    if !order.iter().any(|o| o == ONE_LIST) {
        let mut out = arranged(&ids[..places], order);
        out.extend(arranged(&ids[places..], order).into_iter().map(|i| i + places));
        return out;
    }
    let named = |i: &usize| order.iter().any(|o| o == ids[*i]);
    let mut out: Vec<usize> = arranged(ids, order).into_iter().filter(named).collect();
    for i in (0..ids.len()).filter(|i| !named(i)) {
        // (Those before it are all there by now.)
        let at = i.checked_sub(1).and_then(|before| out.iter().position(|o| *o == before)).map(|p| p + 1).unwrap_or(0);
        out.insert(at, i);
    }
    out
}

/// One group's ids as shown (`shown`) with the row at `from` put before the row at `to` (`to` may be
/// `shown.len()`: at the end). None when nothing moves.
pub fn moved(shown: &[String], from: usize, to: usize) -> Option<Vec<String>> {
    if from >= shown.len() || to > shown.len() || to == from || to == from + 1 {
        return None;
    }
    let mut v = shown.to_vec();
    let id = v.remove(from);
    v.insert(if to > from { to - 1 } else { to }, id);
    Some(v)
}

/// The whole order with one group put as `group` says (every id of it, in the new order).
pub fn with_group(order: &[String], group: &[String]) -> Vec<String> {
    let mut v: Vec<String> = order.iter().filter(|id| !group.contains(id)).cloned().collect();
    v.extend(group.iter().cloned());
    cleaned(&v)
}

/// `group` (a group's ids as shown, in their new order) with the ids of `hidden` that `old` names put back where they
/// stood: after the row they followed, so a hidden row that is shown again finds its place, and moving the rows that
/// are shown doesn't throw it to the front.
pub fn keeping_hidden(old: &[String], group: &[String], hidden: &[String]) -> Vec<String> {
    let mut out = group.to_vec();
    for (at, h) in old.iter().enumerate().filter(|(_, id)| hidden.contains(id) && !group.contains(id)) {
        let after = old[..at].iter().rev().find_map(|id| out.iter().position(|o| o == id)).map(|p| p + 1).unwrap_or(0);
        out.insert(after, h.clone());
    }
    out
}

/// The whole order with one group back in its usual order (its ids no longer named).
pub fn without_group(order: &[String], group: &[String]) -> Vec<String> {
    order.iter().filter(|id| !group.contains(id)).cloned().collect()
}

/// An order as it is kept: no empty, too long or repeated id (the last of two counts), at most `MOST_IDS`.
pub fn cleaned(order: &[String]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for id in order.iter().rev() {
        if !id.is_empty() && id.len() <= MOST_ID_LEN && !id.chars().any(char::is_control) && !v.contains(id) {
            v.push(id.clone());
        }
    }
    v.truncate(MOST_IDS);
    v.reverse();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn named_rows_come_first_in_their_order_and_new_ones_after() {
        let ids = ["home-1", "s-team", "m-disk", "s-new"];
        assert_eq!(arranged(&ids, &[]), vec![0, 1, 2, 3], "nothing named: as usual");
        let order = s(&["view:trash", "m-disk", "gone", "home-1", "s-team"]);
        assert_eq!(arranged(&ids, &order), vec![2, 0, 1, 3], "the new section goes to the end; a gone id is passed over");
    }

    #[test]
    fn places_and_fixed_rows_are_one_list_once_moved() {
        let ids = ["home", "s-team", "s-new", PHOTOS, STARRED, TRASH];
        assert_eq!(arranged_together(&ids, 3, &[]), vec![0, 1, 2, 3, 4, 5]);
        // An order from before: each group keeps its own, and the places stay first.
        assert_eq!(arranged_together(&ids, 3, &s(&[STARRED, "s-team"])), vec![1, 0, 2, 4, 3, 5]);
        // Starred above My files; the section that came later stands under the other section, not at the end.
        let order = s(&[STARRED, "home", "s-team", PHOTOS, TRASH, ONE_LIST]);
        assert_eq!(arranged_together(&ids, 3, &order), vec![4, 0, 1, 2, 3, 5]);
        // The first row not named: at the top.
        assert_eq!(arranged_together(&ids, 3, &s(&["s-team", ONE_LIST]))[0], 0);
        assert_eq!(arranged_together(&ids[..2], 2, &order), vec![0, 1], "without the fixed rows");
    }

    #[test]
    fn a_hidden_row_keeps_its_place_when_the_others_move() {
        let old = s(&[PHOTOS, "home", STARRED, TRASH, ONE_LIST]);
        // Starred is hidden; the rows shown (without it) are put as Trash, Photos, home.
        let next = keeping_hidden(&old, &s(&[TRASH, PHOTOS, "home"]), &s(&[STARRED]));
        assert_eq!(next, s(&[TRASH, PHOTOS, "home", STARRED]), "it stood after home, the last row before it that is still shown");
        // It stood first: it stays first.
        let next = keeping_hidden(&s(&[STARRED, "home"]), &s(&["home", PHOTOS]), &s(&[STARRED]));
        assert_eq!(next, s(&[STARRED, "home", PHOTOS]));
        // Shown again, it stands where it stood: after the row it followed.
        let ids = ["home", PHOTOS, STARRED, TRASH];
        let kept = with_group(&old, &keeping_hidden(&old, &s(&["home", TRASH, PHOTOS]), &s(&[STARRED])));
        assert_eq!(arranged_together(&ids, 1, &kept).into_iter().map(|i| ids[i]).collect::<Vec<_>>(), ["home", STARRED, TRASH, PHOTOS], "after home, as before");
        // Rows hidden at the start (nothing named) take no place at all.
        assert_eq!(arranged_together(&["home", PHOTOS, TRASH], 1, &[]), vec![0, 1, 2]);
    }

    #[test]
    fn a_row_moves_before_another_or_to_the_end() {
        let shown = s(&["a", "b", "c", "d"]);
        assert_eq!(moved(&shown, 0, 2).unwrap(), s(&["b", "a", "c", "d"]));
        assert_eq!(moved(&shown, 3, 0).unwrap(), s(&["d", "a", "b", "c"]));
        assert_eq!(moved(&shown, 1, 4).unwrap(), s(&["a", "c", "d", "b"]));
        assert!(moved(&shown, 1, 1).is_none() && moved(&shown, 1, 2).is_none(), "onto itself: nothing");
        assert!(moved(&shown, 4, 0).is_none() && moved(&shown, 0, 5).is_none());
    }

    #[test]
    fn a_group_is_put_and_reset_without_touching_the_others() {
        let order = s(&["view:trash", "view:photos", "home-1", "s-team"]);
        let next = with_group(&order, &s(&["s-team", "home-1"]));
        assert_eq!(next, s(&["view:trash", "view:photos", "s-team", "home-1"]));
        assert_eq!(arranged(&["view:photos", "view:trash"], &next), vec![1, 0], "the other group stays as it was");
        assert_eq!(without_group(&next, &s(&["s-team", "home-1"])), s(&["view:trash", "view:photos"]));
        // A place away for now (My files switched off) keeps its place when it comes back.
        let away = with_group(&s(&["s-team", "home-1", "m-disk"]), &s(&["m-disk", "s-team"]));
        assert_eq!(arranged(&["home-1", "s-team", "m-disk"], &away), vec![0, 2, 1]);
    }

    #[test]
    fn what_is_kept_stays_small() {
        let many: Vec<String> = (0..1000).map(|i| format!("k-{i}")).collect();
        let kept = cleaned(&many);
        assert_eq!(kept.len(), MOST_IDS);
        assert_eq!(kept.last().unwrap(), "k-999", "the newest are kept");
        assert_eq!(cleaned(&s(&["a", "", "b", "a", &"x".repeat(MOST_ID_LEN + 1), "c\n"])), s(&["b", "a"]));
    }
}
