// Copied from fabric-cutting (crates/fc-ui/src/nav.rs at ba38392), which
// had it from scan-to-cushion's pipeline_ui.

//! The app's history of places, which the browser's history follows
//! (`host::follow`): a list of entries and the one the app is at. A move is
//! either a new place, pushed after the one the app is at (dropping those
//! after it), a replacement of the entry the app is at (a move the app makes
//! for you), or arriving at an entry already there (the browser's Back and
//! Forward, or the page loaded at an entry of an earlier load).
//!
//! The app tells the host each move ([`Location`]): the host follows it with
//! `pushState`, `replaceState` and `history.go`, and the browser's own Back
//! and Forward come in as the entry they reached ([`Navigate::To`]). Back
//! never undoes data: opening a path only shows things.

use crate::route::{self, Route};

/// A move the app made, for the browser's history to follow: the path of
/// the place it is at, the entry of the app's history that is, and whether
/// the move made that entry (a new place after the one it was at) or went
/// to one already there.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub path: String,
    pub entry: usize,
    pub pushed: bool,
}

/// A move asked from outside the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Navigate {
    /// The browser is at `entry` of the app's history, whose address has
    /// `path`: the page loaded there, or the browser's own Back and Forward
    /// reached it.
    To { path: String, entry: usize },
}

/// The app's history.
#[derive(Debug)]
pub struct History {
    /// Each entry's place; `None` for one the app has not been at since it
    /// started (an entry an earlier load of the page made).
    entries: Vec<Option<Route>>,
    /// Each entry's own name, never given to another: what belongs to an
    /// entry and not to its place (its scroll) is kept under it, so a push
    /// starts afresh and Back comes back to it.
    visits: Vec<u64>,
    next_visit: u64,
    at: usize,
    /// Moves not yet told: the entry moved to and whether it was pushed.
    untold: Vec<(usize, bool)>,
}

impl History {
    /// A history of one entry. Its start is not told: the page's own entry
    /// is where the app starts (the host hands in its address with
    /// [`Navigate::To`] before the first frame).
    pub fn new(route: Route) -> Self {
        Self {
            entries: vec![Some(route)],
            visits: vec![0],
            next_visit: 1,
            at: 0,
            untold: Vec::new(),
        }
    }

    /// The place the app is at.
    pub fn route(&self) -> &Route {
        self.entries[self.at]
            .as_ref()
            .expect("the entry the app is at has its place")
    }

    /// The entry the app is at.
    pub fn at(&self) -> usize {
        self.at
    }

    /// The name of the entry the app is at ([`History::visits`]).
    pub fn visit(&self) -> u64 {
        self.visits[self.at]
    }

    /// Whether an entry the history still holds has the name `visit`.
    pub fn holds_visit(&self, visit: u64) -> bool {
        self.visits.contains(&visit)
    }

    fn new_visit(&mut self) -> u64 {
        self.next_visit += 1;
        self.next_visit - 1
    }

    /// A new place after the one the app is at, dropping those after it.
    /// Going to the place the app is at already makes no entry.
    pub fn push(&mut self, route: Route) {
        if *self.route() == route {
            return;
        }
        self.entries.truncate(self.at + 1);
        self.visits.truncate(self.at + 1);
        self.entries.push(Some(route));
        let visit = self.new_visit();
        self.visits.push(visit);
        self.at += 1;
        self.untold.push((self.at, true));
    }

    /// The entry the app is at now stands for `route`: a move the app makes
    /// for you (a bed that the project opened does not have opens its first).
    pub fn replace(&mut self, route: Route) {
        self.entries[self.at] = Some(route);
        self.untold.push((self.at, false));
    }

    /// The app is at `entry`, an entry already there, which stands for
    /// `route`.
    pub fn arrive(&mut self, entry: usize, route: Route) {
        while self.entries.len() <= entry {
            self.entries.push(None);
            let visit = self.new_visit();
            self.visits.push(visit);
        }
        self.entries[entry] = Some(route);
        self.at = entry;
        self.untold.push((entry, false));
    }

    /// The app did not go where the browser went (it asks first): the host
    /// is told again where the app is, and takes the browser back there.
    pub fn tell_again(&mut self) {
        self.untold.push((self.at, false));
    }

    /// The moves not yet told, oldest first, for the host.
    pub fn take_locations(&mut self) -> Vec<Location> {
        std::mem::take(&mut self.untold)
            .into_iter()
            .filter_map(|(entry, pushed)| {
                let r = self.entries.get(entry)?.as_ref()?;
                Some(Location {
                    path: route::path(r),
                    entry,
                    pushed,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(path: &str, entry: usize, pushed: bool) -> Location {
        Location { path: path.into(), entry, pushed }
    }

    #[test]
    fn a_push_after_back_drops_what_forward_led_to() {
        let mut h = History::new(Route::HOME);
        h.push(Route::Bed(0));
        h.push(Route::Bed(1));
        assert_eq!(h.take_locations(), [told("/bed/1", 1, true), told("/bed/2", 2, true)]);
        h.arrive(1, Route::Bed(0));
        let first = h.visit();
        h.push(Route::Bed(3));
        assert_eq!(h.at(), 2);
        assert_ne!(h.visit(), first);
        // Moves are told as their entries stand when told: entry 2 is the
        // fourth bed's now.
        assert_eq!(h.take_locations(), [told("/bed/1", 1, false), told("/bed/4", 2, true)]);
    }

    #[test]
    fn going_where_the_app_is_makes_no_entry() {
        let mut h = History::new(Route::Bed(0));
        h.push(Route::Bed(0));
        assert!(h.take_locations().is_empty());
    }

    #[test]
    fn an_entry_of_an_earlier_load_is_arrived_at() {
        let mut h = History::new(Route::HOME);
        h.arrive(3, Route::Bed(1));
        assert_eq!((h.at(), h.route()), (3, &Route::Bed(1)));
        assert_eq!(h.take_locations(), [told("/bed/2", 3, false)]);
    }
}
