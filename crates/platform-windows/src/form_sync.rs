//! How a form window follows the workspace while the user works in it.
//!
//! The workspace answers every event with a new form. A fast user is ahead
//! of those answers, so a form may name a value the user has already left.

/// A value that the user changes in a control and the workspace confirms.
pub(crate) struct Echo<T> {
    /// The value in the last form.
    known: T,
    /// What the user chose since, oldest first, still without an answer.
    sent: Vec<T>,
}

/// More unanswered changes than a user can make before the workspace
/// answers. The oldest ones go, so a workspace that never answers costs
/// nothing.
const UNANSWERED: usize = 64;

impl<T: Clone + PartialEq> Echo<T> {
    pub(crate) fn new(known: T) -> Self {
        Self {
            known,
            sent: Vec::new(),
        }
    }

    /// What the control shows.
    pub(crate) fn latest(&self) -> &T {
        self.sent.last().unwrap_or(&self.known)
    }

    /// Whether the workspace has yet to answer the user's last change.
    pub(crate) fn waits(&self) -> bool {
        !self.sent.is_empty()
    }

    /// Record the user's change. False when the control showed it already.
    pub(crate) fn send(&mut self, value: T) -> bool {
        if *self.latest() == value {
            return false;
        }
        if self.sent.len() == UNANSWERED {
            self.sent.remove(0);
        }
        self.sent.push(value);
        true
    }

    /// Take the value of a new form. A value that did not change although the
    /// user changed it means that the workspace refused, and the form wins.
    pub(crate) fn receive(&mut self, value: T) {
        if value == self.known && !self.sent.contains(&value) {
            self.sent.clear();
        }
        self.follow(value);
    }

    /// Like `receive`, for a position that the workspace never refuses: a
    /// selected row or page. An unchanged value then comes from a form older
    /// than the user's change, which stands.
    pub(crate) fn follow(&mut self, value: T) {
        if let Some(at) = self.sent.iter().rposition(|sent| *sent == value) {
            self.sent.drain(..=at);
        } else if value != self.known {
            self.sent.clear();
        }
        self.known = value;
    }
}

/// One change to the items of a list, by position at that moment.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Remove(usize),
    Insert(usize),
}

/// The steps that turn a list of `old` keys into `new`, so the rows that stay
/// keep their place, selection and focus. None when it is simpler to fill the
/// list again: nothing stays, or the order changed.
pub(crate) fn steps(old: &[u32], new: &[u32]) -> Option<Vec<Step>> {
    use std::collections::HashSet;
    let in_old: HashSet<u32> = old.iter().copied().collect();
    let in_new: HashSet<u32> = new.iter().copied().collect();
    let stays = |keys: &[u32], other: &HashSet<u32>| -> Vec<u32> {
        keys.iter()
            .copied()
            .filter(|key| other.contains(key))
            .collect()
    };
    let kept = stays(old, &in_new);
    if kept != stays(new, &in_old) || (kept.is_empty() && !old.is_empty()) {
        return None;
    }
    let removed = (0..old.len())
        .rev()
        .filter(|&at| !in_new.contains(&old[at]))
        .map(Step::Remove);
    let inserted = (0..new.len())
        .filter(|&at| !in_old.contains(&new[at]))
        .map(Step::Insert);
    Some(removed.chain(inserted).collect())
}

/// Settings includes every page. Resolving the default app for each
/// extension on Formats must not recreate controls on General, restart
/// their transitions or take focus from an open combo box.
#[cfg(any(test, feature = "winui"))]
pub(crate) fn same_settings_view(
    old: &arcforge_form::Form,
    new: &arcforge_form::Form,
    query: &str,
) -> bool {
    if old.page != new.page
        || old
            .pages
            .iter()
            .map(|p| &p.title)
            .ne(new.pages.iter().map(|p| &p.title))
    {
        return false;
    }
    if query.trim().is_empty() {
        old.pages.get(old.page) == new.pages.get(new.page)
    } else {
        old.results(query) == new.results(query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding_openers_on_the_formats_page_does_not_restart_the_visible_switches() {
        use arcforge_form::{Control, Form, Page, Row};
        let toggle = Row {
            label: "Show hidden items in Files".into(),
            control: Control::Toggle(true),
            ..Row::heading("Files")
        };
        let old = Form {
            pages: vec![
                Page {
                    title: "General".into(),
                    rows: vec![toggle],
                    ..Page::default()
                },
                Page {
                    title: "Formats".into(),
                    rows: vec![Row {
                        control: Control::Button {
                            title: "Open".into(),
                        },
                        ..Row::heading("Checking ZIP")
                    }],
                    ..Page::default()
                },
            ],
            ..Form::default()
        };
        let mut next = old.clone();
        next.pages[1].rows[0].label = "ZIP opens in ArcForge".into();
        assert!(same_settings_view(&old, &next, ""));
        assert!(same_settings_view(&old, &next, "hidden"));
        assert!(!same_settings_view(&old, &next, "zip"));

        let mut changed = next.clone();
        changed.pages[0].rows[0].control = Control::Toggle(false);
        assert!(!same_settings_view(&next, &changed, ""));
        assert!(!same_settings_view(&next, &changed, "hidden"));
        let mut other = next.clone();
        other.page = 1;
        assert!(!same_settings_view(&next, &other, ""));
        next.pages[1].title = "Archive formats".into();
        assert!(!same_settings_view(&old, &next, ""));
    }

    #[test]
    fn a_form_older_than_the_users_last_move_does_not_take_it_back() {
        let mut row = Echo::new(1);
        assert!(row.send(2) && row.send(3) && row.send(4));
        assert!(!row.send(4), "the list shows row 4 already");
        row.follow(1);
        assert_eq!(*row.latest(), 4, "a form from before all moves");
        row.follow(2);
        assert_eq!(*row.latest(), 4, "a form from between the moves");
        row.follow(4);
        assert!(!row.waits());
        row.follow(7);
        assert_eq!(*row.latest(), 7, "the workspace chose another row");
    }

    #[test]
    fn a_choice_of_the_workspace_replaces_one_it_has_not_answered() {
        let mut row = Echo::new(1);
        row.send(2);
        row.follow(9);
        assert_eq!((*row.latest(), row.waits()), (9, false));
    }

    #[test]
    fn a_refused_change_returns_to_the_value_of_the_form() {
        let mut check = Echo::new(false);
        assert!(check.send(true));
        check.receive(false);
        assert_eq!((*check.latest(), check.waits()), (false, false));
    }

    #[test]
    fn quick_changes_of_one_check_box_end_at_the_last_one() {
        let mut check = Echo::new(false);
        assert!(check.send(true) && check.send(false));
        check.receive(true);
        assert!(!check.latest(), "the answer to the first click");
        check.receive(false);
        assert!(!check.waits());
        // One form may answer several events.
        assert!(check.send(true) && check.send(false) && check.send(true));
        check.receive(true);
        check.receive(false);
        assert!(!check.latest(), "a later change of the workspace counts");
    }

    #[test]
    fn unanswered_changes_do_not_pile_up() {
        let mut row = Echo::new(0);
        for at in 1..=1000 {
            row.send(at);
        }
        assert_eq!((*row.latest(), row.sent.len()), (1000, UNANSWERED));
    }

    /// The keys after the steps, with an inserted row taken from `new`.
    fn applied(old: &[u32], new: &[u32]) -> Option<Vec<u32>> {
        let mut keys = old.to_vec();
        for step in steps(old, new)? {
            match step {
                Step::Remove(at) => {
                    keys.remove(at);
                }
                Step::Insert(at) => keys.insert(at, new[at]),
            }
        }
        Some(keys)
    }

    #[test]
    fn steps_lead_from_the_old_rows_to_the_new_ones() {
        for (old, new) in [
            (vec![], vec![1, 2]),
            (vec![1, 2, 3], vec![1, 2, 3]),
            (vec![1, 2, 3], vec![4, 1, 2, 3]),
            (vec![3, 2, 1], vec![4, 3, 2]),
            (vec![1, 2, 3, 4], vec![2, 9, 4, 8]),
        ] {
            assert_eq!(applied(&old, &new), Some(new.clone()), "{old:?} to {new:?}");
        }
        assert_eq!(steps(&[1, 2, 3], &[1, 2, 3]), Some(Vec::new()));
    }

    #[test]
    fn a_new_order_or_new_rows_fill_the_list_again() {
        assert_eq!(steps(&[1, 2, 3], &[2, 1, 3]), None);
        assert_eq!(steps(&[1, 2], &[3, 4]), None);
        assert_eq!(steps(&[1, 1], &[1]), None, "keys that are not unique");
    }
}
