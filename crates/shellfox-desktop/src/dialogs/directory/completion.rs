use super::paths;

/// Why folders are listed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Query {
    /// The text changed; waits for a pause in typing.
    Typed,
    /// Tab had nothing to insert yet: take the first match when it arrives.
    Tab,
    /// A folder was inserted: show what is inside it.
    Inside,
}

/// A match to put into the input.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub value: String,
    /// The folder is settled, so its subfolders are listed next. False while
    /// Tab still steps through several matches.
    pub enter: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mark {
    /// Nothing is highlighted, so Enter opens the folder typed so far.
    #[default]
    None,
    /// The first match, highlighted before the user chose any.
    First,
    /// Highlighted with the arrow keys.
    Picked(usize),
    /// Already in the input.
    Accepted(usize),
}

#[derive(Default)]
pub(crate) struct Completion {
    matches: Vec<String>,
    mark: Mark,
    pub(crate) dismissed: bool,
    pub(crate) ticket: u64,
}

impl Completion {
    pub(crate) fn cancel(&mut self) {
        self.ticket = self.ticket.wrapping_add(1);
    }

    pub(crate) fn reset(&mut self) {
        self.cancel();
        self.matches.clear();
        self.mark = Mark::None;
        self.dismissed = false;
    }

    pub(crate) fn dismiss(&mut self) {
        self.reset();
        self.dismissed = true;
    }

    pub(crate) fn reopen(&mut self) -> bool {
        if !self.dismissed && !matches!(self.mark, Mark::Accepted(_)) {
            return false;
        }
        self.cancel();
        self.dismissed = false;
        self.mark = Mark::None;
        true
    }

    pub(crate) fn arrive(&mut self, matches: Vec<String>, query: Query) {
        self.matches = matches;
        self.mark = if query == Query::Inside {
            Mark::None
        } else {
            Mark::First
        };
    }

    pub(crate) fn visible(&self, input: &str) -> &[String] {
        if self.dismissed || matches!(self.matches.as_slice(), [only] if exact(input, only)) {
            &[]
        } else {
            &self.matches
        }
    }

    pub(crate) fn active(&self) -> Option<usize> {
        match self.mark {
            Mark::None => None,
            Mark::First => Some(0),
            Mark::Picked(index) | Mark::Accepted(index) => Some(index),
        }
    }

    pub(crate) fn move_active(&mut self, input: &str, up: bool) -> bool {
        let len = self.visible(input).len();
        if len == 0 {
            return false;
        }
        self.mark = Mark::Picked(match (self.active(), up) {
            (None, false) => 0,
            (None, true) => len - 1,
            (Some(index), false) => (index + 1) % len,
            (Some(index), true) => (index + len - 1) % len,
        });
        true
    }

    /// Enter (no index) or a click. None when nothing is highlighted: Enter
    /// then opens the folder in the input.
    pub(crate) fn choose(&mut self, input: &str, index: Option<usize>) -> Option<Accepted> {
        let index = index.or(self.active())?;
        self.visible(input).get(index)?;
        self.accept(index, true)
    }

    pub(crate) fn tab(&mut self, input: &str) -> Option<Accepted> {
        let first = self.matches.first()?;
        let len = self.matches.len();
        match self.mark {
            // Its full name was typed, or nothing else fits.
            Mark::None | Mark::First => self.accept(0, len == 1 || exact(input, first)),
            Mark::Picked(index) => self.accept(index, true),
            Mark::Accepted(index) => self.accept((index + 1) % len, false),
        }
    }

    fn accept(&mut self, index: usize, enter: bool) -> Option<Accepted> {
        let value = self.matches.get(index)?.clone();
        self.cancel();
        self.mark = Mark::Accepted(index);
        if enter {
            // These are its siblings; the folders inside it replace them.
            self.matches.clear();
        }
        Some(Accepted { value, enter })
    }
}

fn exact(input: &str, only: &str) -> bool {
    let separator = |ch| ch == '/' || only.ends_with('\\') && ch == '\\';
    paths::unquote(input).trim_end_matches(separator) == only.trim_end_matches(separator)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(matches: &[&str]) -> Completion {
        let mut list = Completion::default();
        arrive(&mut list, matches, Query::Typed);
        list
    }
    fn arrive(list: &mut Completion, matches: &[&str], query: Query) {
        list.arrive(matches.iter().map(|m| (*m).to_owned()).collect(), query);
    }
    fn stepped(value: &str) -> Option<Accepted> {
        Some(Accepted {
            value: value.into(),
            enter: false,
        })
    }
    fn entered(value: &str) -> Option<Accepted> {
        Some(Accepted {
            value: value.into(),
            enter: true,
        })
    }

    #[test]
    fn tab_steps_through_several_matches() {
        let mut list = list(&["work/", "workshop/"]);
        assert_eq!(list.tab("wo"), stepped("work/"));
        assert_eq!(list.visible("work/").len(), 2, "the choices stay");
        assert_eq!(list.tab("work/"), stepped("workshop/"));
        assert_eq!(list.tab("workshop/"), stepped("work/"));
        assert_eq!(list.choose("work/", None), entered("work/"));
        assert_eq!(list.choose("work/", None), None, "Enter opens it");
        list.dismiss();
        assert!(list.visible("work").is_empty());
    }

    #[test]
    fn an_inserted_folder_shows_what_is_inside_it() {
        // The only match, one whose full name was typed, and one picked with the arrows.
        assert_eq!(list(&["work/"]).tab("wo"), entered("work/"));
        assert_eq!(list(&["work/", "workshop/"]).tab("work"), entered("work/"));
        let mut picked = list(&["work/", "workshop/"]);
        assert!(picked.move_active("wo", true));
        assert_eq!(picked.tab("wo"), entered("workshop/"));

        let mut list = list(&["work/", "workshop/"]);
        assert_eq!(list.choose("wo", None), entered("work/"));
        assert!(list.visible("work/").is_empty(), "its siblings go");
        arrive(&mut list, &["work/a/", "work/b/"], Query::Inside);
        assert_eq!(list.visible("work/").len(), 2);
        // Nothing is highlighted, so Enter opens work/ itself.
        assert_eq!(list.active(), None);
        assert_eq!(list.choose("work/", None), None);
        assert_eq!(list.tab("work/"), stepped("work/a/"));
    }

    #[test]
    fn arrows_enter_the_list_from_either_end_and_wrap() {
        let mut list = Completion::default();
        arrive(&mut list, &["a/x/", "a/y/", "a/z/"], Query::Inside);
        assert!(list.move_active("a/", false));
        assert_eq!(list.active(), Some(0));
        assert!(list.move_active("a/", true));
        assert_eq!(list.active(), Some(2));
        assert!(list.move_active("a/", false));
        assert_eq!(list.choose("a/", None), entered("a/x/"));
        arrive(&mut list, &["a/x/1/", "a/x/2/"], Query::Inside);
        assert!(list.move_active("a/x/", true));
        assert_eq!(list.active(), Some(1));
    }

    #[test]
    fn dismiss_before_results_invalidates_the_pending_request() {
        let mut list = Completion::default();
        list.cancel();
        let request = list.ticket;
        assert!(list.visible("wor").is_empty());

        list.dismiss();
        assert_ne!(list.ticket, request);
        assert!(list.dismissed);
        assert!(list.tab("wor").is_none());
    }

    #[test]
    fn sole_exact_match_is_hidden_but_tab_can_complete_it_and_then_query_children() {
        let mut list = list(&["a/"]);
        assert!(list.visible("'a'").is_empty());
        assert_eq!(list.tab("'a'"), entered("a/"));
        assert_eq!(list.tab("a/"), None, "until the folders inside arrive");
        assert!(!exact("test", "test\\/"));
        assert!(exact(r"'C:\Users\'", r"C:\Users\"));
    }
}
