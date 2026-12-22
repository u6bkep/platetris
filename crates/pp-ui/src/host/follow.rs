// Copied from scan-to-cushion's pipeline_ui (pipeline_app/src/host/follow.rs),
// with its types taken from `crate::nav`.

//! How the browser's history follows the app's ([`Location`], [`Navigate`]):
//! the decisions, apart from the page (`web`'s `history` makes the calls),
//! so tests can drive them with a history of their own ([`Browser`]).
//!
//! Each entry the page makes holds its index in the app's history (its
//! stamp, `{pipelineUiEntry: n}`), stamped on the page's own entry at its
//! start, so a reload, or Back to the page from another site, starts the app
//! at the same index, and `popstate` says which entry it reached. The
//! follower keeps the index the browser is at; a move of the app to another
//! entry than that one is a `history.go` by the difference.
//!
//! **A `history.go` lands later**, with its own `popstate`, and `pushState`
//! and `replaceState` act on the entry the browser is really on. So while one
//! is under way the app's later moves wait, and are followed once it has
//! landed; its `popstate` is the host's own and is not handed to the app. Of
//! the moves that wait, a step to another entry that a later move follows is
//! dropped: only where the moves end matters, and a push goes from the entry
//! before it. So the browser's own moves the app follows in one frame (two
//! Backs in a slow frame) never send the browser back where it was. The
//! title is set once the browser is where the app is, so the entry left
//! keeps its own.
//!
//! **A `go` lands where it was sent, by its stamp, whenever it comes**, and
//! is never made twice. The browser makes its traversals in the order they
//! were asked, each by its delta from where the one before left it:
//! - a `popstate` of another entry while the host's `go` is under way is the
//!   user's own move, asked before the host's (two Backs, the second while
//!   the app was asking about the first). It is the app's, the moves that
//!   waited are stale, and the host's `go` then lands its delta from there;
//! - a `go` not landed after [`LOST_AFTER_MS`] is given up (an entry the
//!   browser no longer has would never land): where the browser is, is read
//!   again from its state, and it is not asked again. It may only be late
//!   (the page's thread busy), so for [`LATE_FOR_MS`] more it is still taken
//!   for the host's own wherever its delta lands it (shifted, as above, by
//!   a user's move that lands first), and the app's moves wait for it, since
//!   a push, a replace or a `go` made meanwhile would act on an entry it then
//!   leaves. Once it lands, the browser is taken where the app is; once it
//!   is past being late, it is forgotten (a landing after that is the
//!   user's), where the browser is, is read again, and the moves go on. A
//!   move of the user's to the entry it was for, within that time, is taken
//!   for its landing. A step the `go` was asked for is dropped with it; a
//!   push it was asked for (to reach the entry before the push) is kept as
//!   a push: made from where the `go` lands, so the entries ahead that the
//!   app's push dropped go from the browser too; or, should it never land,
//!   the move to the push's own entry once the `go` is forgotten (that
//!   entry takes the push's path where the browser is on it), so the
//!   address still follows the app (review of fix2, finding 4).

use std::collections::VecDeque;

use crate::nav::{Location, Navigate};

/// A `history.go` whose `popstate` has not come this long is given up (an
/// entry the browser no longer has would never land), and not asked again;
/// its landing, should it come within [`LATE_FOR_MS`], is still the host's
/// own.
pub const LOST_AFTER_MS: f64 = 3000.0;

/// How long a `go` given up is still taken to be late rather than lost, and
/// the app's moves wait for it: after that it is forgotten, so moves do not
/// wait for ever.
pub const LATE_FOR_MS: f64 = 3000.0;

/// The page's history, as the follower uses it.
pub trait Browser {
    /// The address's path.
    fn path(&self) -> String;
    /// The stamp of the entry the browser is on, when it has one.
    fn stamp(&self) -> Option<usize>;
    /// Milliseconds, for how long a `history.go` has been under way.
    fn now(&self) -> f64;
    /// Stamps the entry the browser is on as `entry`, its address kept.
    fn restamp(&mut self, entry: usize);
    fn push(&mut self, entry: usize, path: &str) -> Result<(), String>;
    fn replace(&mut self, entry: usize, path: &str) -> Result<(), String>;
    fn go(&mut self, delta: i32) -> Result<(), String>;
    fn set_title(&mut self, title: &str);
    fn warn(&mut self, message: &str);
}

/// Where the browser's history stands against the app's.
#[derive(Debug, Default)]
pub struct Follower {
    /// The entry of the app's history the browser is at, as the follower
    /// last made it or heard it.
    at: usize,
    /// A `history.go` under way.
    going: Option<Going>,
    /// A `history.go` given up, still taken to be late (since when it was
    /// given up): the moves wait for it until it lands or [`LATE_FOR_MS`]
    /// has passed. Never with one under way.
    late: Option<Going>,
    /// The app's moves not yet followed, oldest first.
    waiting: VecDeque<Location>,
    /// The app's latest move: where the browser is taken when a late `go`
    /// lands somewhere else.
    app: Option<Location>,
    /// The page's title, once the browser is where the app is.
    title: Option<String>,
}

/// A `history.go` under way: the entry it lands on, the delta it was asked
/// with, when it was asked (or, late, given up), and whether the move it was
/// asked for is still the first that waits (not once a user's move made
/// what waited stale).
#[derive(Clone, Copy, Debug)]
struct Going {
    to: usize,
    delta: i32,
    since: f64,
    for_first: bool,
}

impl Follower {
    /// The page's start: the browser is at `entry`.
    pub fn new(entry: usize) -> Self {
        Self {
            at: entry,
            ..Self::default()
        }
    }

    /// A `popstate`: the path it reached, and the entry its state names
    /// (none for an entry the page did not make, such as a `#` typed in
    /// the address, which is the one after where the browser was, and is
    /// stamped as that). The landing of the host's own `history.go`, late
    /// or not, is not for the app: the moves that waited on it are
    /// followed. Any other is the user's own move, for the app (the
    /// module's comment).
    pub fn popped(
        &mut self,
        browser: &mut dyn Browser,
        path: String,
        entry: Option<usize>,
    ) -> Option<Navigate> {
        let entry = entry.unwrap_or_else(|| {
            let entry = self.at + 1;
            browser.restamp(entry);
            entry
        });
        self.at = entry;
        if self.going.is_some_and(|g| g.to == entry) {
            self.going = None;
            self.follow(browser);
            return None;
        }
        if self.late.is_some_and(|g| g.to == entry) {
            // The late `go`'s landing: the browser is taken where the app is.
            self.late = None;
            if self.waiting.is_empty()
                && let Some(app) = self.app.clone().filter(|a| a.entry != entry)
            {
                self.waiting.push_back(Location {
                    pushed: false,
                    ..app
                });
            }
            self.follow(browser);
            return None;
        }
        // The user's own move, asked before the host's `go`: the app hears
        // where the browser is, what waited is stale, and the `go`, under
        // way or late, lands its delta from here.
        if self.going.is_some() || self.late.is_some() {
            self.waiting.clear();
        }
        for slot in [&mut self.going, &mut self.late] {
            if let Some(g) = slot.as_mut() {
                g.for_first = false;
                match entry.checked_add_signed(g.delta as isize) {
                    Some(to) => g.to = to,
                    None => *slot = None,
                }
            }
        }
        Some(Navigate::To { path, entry })
    }

    /// A move of the app, followed with the rest of the frame's moves
    /// ([`Follower::follow`], from [`Follower::title`] or after the frame),
    /// so a step that a later move of the same frame supersedes is never
    /// made.
    pub fn show(&mut self, location: Location) {
        self.app = Some(location.clone());
        self.waiting.push_back(location);
    }

    /// The page's title for the place the app is at: set once the browser
    /// is there.
    pub fn title(&mut self, browser: &mut dyn Browser, title: &str) {
        self.title = Some(title.to_string());
        self.follow(browser);
    }

    /// Follows the moves that wait while no `history.go` is under way: a new
    /// entry is pushed with its path, from the entry before it; the entry
    /// the browser is at takes its path when that differs; another entry is
    /// gone to, and the rest wait for its `popstate`. Then the title. Also
    /// after each frame, so a `go` given up lets the moves go on.
    pub fn follow(&mut self, browser: &mut dyn Browser) {
        let now = browser.now();
        if let Some(g) = self.going
            && now - g.since > LOST_AFTER_MS
        {
            // Given up, and not asked again, nor the move it was for: it is
            // late for a while yet, and its landing then the host's own.
            let at = browser.stamp().unwrap_or(self.at);
            browser.warn(&format!(
                "fc-ui: the browser's history has not landed on entry {} after {} s; it is at entry {at}, and the app's moves wait {} s more for it",
                g.to,
                LOST_AFTER_MS / 1000.0,
                LATE_FOR_MS / 1000.0
            ));
            self.going = None;
            self.late = Some(Going { since: now, ..g });
            self.at = at;
            // A step is dropped with its `go`; a push waits for it still.
            if g.for_first && self.waiting.front().is_some_and(|m| !m.pushed) {
                self.waiting.pop_front();
            }
        }
        if let Some(g) = self.late
            && now - g.since > LATE_FOR_MS
        {
            // Lost: forgotten, and the moves go on from where the browser is.
            // A push it was for can no longer be made from the entry before
            // it: it is the move to its own entry.
            self.late = None;
            self.at = browser.stamp().unwrap_or(self.at);
            if g.for_first
                && let Some(push) = self
                    .waiting
                    .front_mut()
                    .filter(|m| m.pushed && m.entry != self.at + 1)
            {
                push.pushed = false;
            }
        }
        while self.going.is_none() && self.late.is_none() {
            let Some(next) = self.waiting.front().cloned() else {
                break;
            };
            let more = self.waiting.len() > 1;
            let done = if next.pushed {
                let from = next.entry.saturating_sub(1);
                if self.at != from {
                    self.go(browser, from);
                    continue;
                }
                browser
                    .push(next.entry, &next.path)
                    .map(|()| self.at = next.entry)
            } else if next.entry == self.at {
                if browser.path() == next.path {
                    Ok(())
                } else {
                    browser.replace(next.entry, &next.path)
                }
            } else if more {
                // A later move says where the browser ends up.
                Ok(())
            } else {
                // It waits, so its path is checked once the browser is there.
                self.go(browser, next.entry);
                continue;
            };
            if let Err(e) = done {
                browser.warn(&format!(
                    "fc-ui: the browser's history did not follow the move to {}: {e}",
                    next.path
                ));
            }
            self.waiting.pop_front();
        }
        if self.going.is_none()
            && self.late.is_none()
            && let Some(title) = self.title.take()
        {
            browser.set_title(&title);
        }
    }

    /// `history.go` from where the browser is to `to`, under way until its
    /// `popstate`.
    fn go(&mut self, browser: &mut dyn Browser, to: usize) {
        let delta = to as i32 - self.at as i32;
        match browser.go(delta) {
            Ok(()) => {
                self.going = Some(Going {
                    to,
                    delta,
                    since: browser.now(),
                    for_first: true,
                })
            }
            Err(e) => {
                browser.warn(&format!(
                    "fc-ui: the browser's history did not go to entry {to}: {e}"
                ));
                self.waiting.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A browser's session history of the test's own: its entries (stamp
    /// and path), the one it is on, `history.go`s queued until the test
    /// lands them, each landing giving the `popstate` a page would hear,
    /// and a clock the test moves.
    #[derive(Default)]
    struct Fake {
        entries: Vec<(Option<usize>, String)>,
        on: usize,
        queued: VecDeque<i32>,
        now: f64,
        calls: Vec<String>,
        title: Option<String>,
    }

    impl Fake {
        /// Entries stamped 0, 1, ... with these paths, on the last.
        fn with(paths: &[&str]) -> Self {
            Self {
                entries: paths
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (Some(i), p.to_string()))
                    .collect(),
                on: paths.len() - 1,
                ..Self::default()
            }
        }

        /// The user's Back or Forward: the `popstate` it brings.
        fn user(&mut self, delta: i32) -> (String, Option<usize>) {
            self.on = (self.on as i32 + delta) as usize;
            let (stamp, path) = self.entries[self.on].clone();
            (path, stamp)
        }

        /// The oldest queued `history.go` lands, when its entry is there:
        /// the `popstate` it brings.
        fn land(&mut self) -> Option<(String, Option<usize>)> {
            let delta = self.queued.pop_front()?;
            let to = self.on as i32 + delta;
            if to < 0 || to as usize >= self.entries.len() {
                return None;
            }
            self.on = to as usize;
            let (stamp, path) = self.entries[self.on].clone();
            Some((path, stamp))
        }

        fn gos(&self) -> usize {
            self.calls.iter().filter(|c| c.starts_with("go")).count()
        }
    }

    impl Browser for Fake {
        fn path(&self) -> String {
            self.entries[self.on].1.clone()
        }
        fn stamp(&self) -> Option<usize> {
            self.entries[self.on].0
        }
        fn now(&self) -> f64 {
            self.now
        }
        fn restamp(&mut self, entry: usize) {
            self.entries[self.on].0 = Some(entry);
        }
        fn push(&mut self, entry: usize, path: &str) -> Result<(), String> {
            self.calls.push(format!("push {entry} {path}"));
            self.entries.truncate(self.on + 1);
            self.entries.push((Some(entry), path.to_string()));
            self.on += 1;
            Ok(())
        }
        fn replace(&mut self, entry: usize, path: &str) -> Result<(), String> {
            self.calls.push(format!("replace {entry} {path}"));
            self.entries[self.on] = (Some(entry), path.to_string());
            Ok(())
        }
        fn go(&mut self, delta: i32) -> Result<(), String> {
            self.calls.push(format!("go {delta}"));
            self.queued.push_back(delta);
            Ok(())
        }
        fn set_title(&mut self, title: &str) {
            self.title = Some(title.to_string());
        }
        fn warn(&mut self, message: &str) {
            self.calls.push(format!("warn {message}"));
        }
    }

    fn at(path: &str, entry: usize, pushed: bool) -> Location {
        Location {
            path: path.into(),
            entry,
            pushed,
        }
    }

    /// A frame of the app's: its moves, its title, then the follow after
    /// the frame.
    fn frame(f: &mut Follower, b: &mut Fake, moves: &[Location], title: &str) {
        for m in moves {
            f.show(m.clone());
        }
        f.title(b, title);
        f.follow(b);
    }

    /// The app holds a Back (it asks first) and takes the browser back to
    /// its entry with a `history.go` that lands 3.5 s later (the page busy,
    /// say): that landing is the host's own, whenever it comes. The `go` is
    /// made once, and the browser ends where the app is, with nothing
    /// handed to the app but the user's Back (review of the integration,
    /// finding 5).
    #[test]
    fn a_history_go_that_lands_late_is_the_hosts_own_and_is_made_once() {
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        b.on = 1;
        let mut f = Follower::new(1);
        let (path, stamp) = b.user(-1);
        assert_eq!(
            f.popped(&mut b, path, stamp),
            Some(Navigate::To {
                path: "/".into(),
                entry: 0
            })
        );
        // The app holds: it tells where it still is.
        frame(&mut f, &mut b, &[at("/cases/6753", 1, false)], "6753");
        assert_eq!(b.gos(), 1);
        // Frames go by while the go is under way, for 3.5 s.
        for _ in 0..35 {
            b.now += 100.0;
            f.follow(&mut b);
        }
        let (path, stamp) = b.land().expect("the go lands");
        assert_eq!(
            f.popped(&mut b, path, stamp),
            None,
            "the host's own landing"
        );
        while let Some((path, stamp)) = b.land() {
            assert_eq!(
                f.popped(&mut b, path.clone(), stamp),
                None,
                "a landing at {path} was handed to the app"
            );
        }
        assert_eq!(b.gos(), 1, "made once: {:?}", b.calls);
        assert_eq!((b.on, b.path()), (1, "/cases/6753".to_string()));
    }

    /// A `go` given up, then landing after the app moved on: its landing
    /// is the host's own, a `go` asked since lands its delta after it, and
    /// the browser ends where the app is.
    #[test]
    fn a_late_go_that_lands_after_the_app_moved_on_is_the_hosts_own() {
        // The app answered the question (Don't Save): it went where the
        // user's Back went, before the late `go` landed.
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        b.on = 1;
        let mut f = Follower::new(1);
        let (path, stamp) = b.user(-1);
        assert!(f.popped(&mut b, path, stamp).is_some());
        frame(&mut f, &mut b, &[at("/cases/6753", 1, false)], "6753");
        b.now += 3500.0;
        f.follow(&mut b);
        frame(&mut f, &mut b, &[at("/", 0, false)], "Cases");
        while let Some((path, stamp)) = b.land() {
            assert_eq!(
                f.popped(&mut b, path.clone(), stamp),
                None,
                "a landing at {path} was handed to the app"
            );
        }
        assert_eq!((b.on, b.path()), (0, "/".to_string()), "{:?}", b.calls);

        // The app moved on to an entry ahead: the `go` asked for it lands
        // its delta after the late one.
        let mut b = Fake::with(&[
            "/",
            "/cases/6753",
            "/cases/6753/runs/x/1",
            "/cases/6753/runs/x/1/project",
        ]);
        b.on = 1;
        let mut f = Follower::new(1);
        let (path, stamp) = b.user(-1);
        assert!(f.popped(&mut b, path, stamp).is_some());
        frame(&mut f, &mut b, &[at("/cases/6753", 1, false)], "6753");
        b.now += 3500.0;
        f.follow(&mut b);
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        while let Some((path, stamp)) = b.land() {
            assert_eq!(
                f.popped(&mut b, path.clone(), stamp),
                None,
                "a landing at {path} was handed to the app"
            );
        }
        assert_eq!(
            (b.on, b.path()),
            (2, "/cases/6753/runs/x/1".to_string()),
            "{:?}",
            b.calls
        );
        assert_eq!(b.title.as_deref(), Some("run"));
    }

    /// The user's second Back, asked before the host's `go` (while the app
    /// asked about the first): it is the app's, and the host's `go`, which
    /// lands its delta after it, is the host's own.
    #[test]
    fn the_users_move_asked_before_the_hosts_go_is_the_apps_and_the_go_still_the_hosts() {
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        let mut f = Follower::new(2);
        let (path, stamp) = b.user(-1);
        assert!(f.popped(&mut b, path, stamp).is_some());
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        assert_eq!(b.calls, ["go 1"]);
        // The user's Back was asked first.
        b.queued.push_front(-1);
        let (path, stamp) = b.land().unwrap();
        assert_eq!(
            f.popped(&mut b, path, stamp),
            Some(Navigate::To {
                path: "/".into(),
                entry: 0
            })
        );
        let (path, stamp) = b.land().unwrap();
        assert_eq!(
            f.popped(&mut b, path, stamp),
            None,
            "the host's go is its own"
        );
        // The app asks on about the later Back, and holds again.
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        while let Some((path, stamp)) = b.land() {
            assert_eq!(f.popped(&mut b, path, stamp), None);
        }
        assert_eq!(b.on, 2, "{:?}", b.calls);
    }

    /// A `go` given up after a user's move came before it: the move the
    /// app made since was never tried, and is followed, not dropped, once
    /// the `go` is past being late (it waits for it until then).
    #[test]
    fn a_go_given_up_after_the_users_move_keeps_the_apps_later_move() {
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        let mut f = Follower::new(2);
        let (path, stamp) = b.user(-1);
        assert!(f.popped(&mut b, path, stamp).is_some());
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        b.queued.push_front(-1);
        let (path, stamp) = b.land().unwrap();
        assert_eq!(
            f.popped(&mut b, path, stamp),
            Some(Navigate::To {
                path: "/".into(),
                entry: 0
            })
        );
        // The host's go is lost; the app asks on, and holds again.
        b.queued.clear();
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        b.now += 3500.0;
        f.follow(&mut b);
        assert_eq!(
            b.gos(),
            1,
            "the move waits while the go is late: {:?}",
            b.calls
        );
        b.now += LATE_FOR_MS + 100.0;
        f.follow(&mut b);
        assert_eq!(
            b.calls
                .iter()
                .filter(|c| c.starts_with("go"))
                .last()
                .map(String::as_str),
            Some("go 2"),
            "{:?}",
            b.calls
        );
        let (path, stamp) = b.land().unwrap();
        assert_eq!(f.popped(&mut b, path, stamp), None);
        assert_eq!(b.on, 2);
    }

    /// The user's Back and Forward are the app's; a `go` of the host's
    /// lands where it was sent, is not handed in, and the moves that waited
    /// on it are followed after it; the title is set once the browser is
    /// there.
    #[test]
    fn the_hosts_go_is_its_own_and_the_moves_after_it_wait() {
        let mut b = Fake::with(&["/", "/cases/6753"]);
        let mut f = Follower::new(1);
        // The editor's Leave: a step back to the run, then (the same
        // frame) a push from it.
        frame(
            &mut f,
            &mut b,
            &[at("/", 0, false), at("/cases/new", 1, true)],
            "New case",
        );
        assert_eq!(b.calls, ["go -1"], "the push waits for the step");
        assert_eq!(b.title, None, "nor is the title set");
        let (path, stamp) = b.land().unwrap();
        assert_eq!(f.popped(&mut b, path, stamp), None);
        assert_eq!(b.calls, ["go -1", "push 1 /cases/new"]);
        assert_eq!(b.title.as_deref(), Some("New case"));
        let (path, stamp) = b.user(-1);
        assert_eq!(
            f.popped(&mut b, path, stamp),
            Some(Navigate::To {
                path: "/".into(),
                entry: 0
            })
        );
    }

    /// The user's second Back was asked before the host's `go`, and the
    /// browser's traversals stall past [`LOST_AFTER_MS`]: the `go` is given
    /// up, the user's Back lands at 0, and the late `go` lands its delta
    /// (+1) after it, at 1. That landing is the host's own, not handed to
    /// the app (review of fix-shared, finding 3a).
    #[test]
    fn a_late_go_shifted_by_the_users_move_is_the_hosts_own() {
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        let mut f = Follower::new(2);
        let (path, stamp) = b.user(-1);
        assert!(f.popped(&mut b, path, stamp).is_some());
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        assert_eq!(b.calls, ["go 1"]);
        // The user's second Back, asked before the host's go; both stall.
        b.queued.push_front(-1);
        b.now += 3500.0;
        f.follow(&mut b);
        // The user's Back lands: the app's.
        let (path, stamp) = b.land().unwrap();
        assert_eq!(
            f.popped(&mut b, path, stamp),
            Some(Navigate::To {
                path: "/".into(),
                entry: 0
            })
        );
        // The app holds again (asks about the later Back).
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        // The host's late go(+1) lands, at 1.
        let (path, stamp) = b.land().unwrap();
        assert_eq!(
            f.popped(&mut b, path, stamp),
            None,
            "the host's own late go was handed to the app as the user's move"
        );
        while let Some((path, stamp)) = b.land() {
            assert_eq!(
                f.popped(&mut b, path.clone(), stamp),
                None,
                "a landing at {path} was handed to the app"
            );
        }
        assert_eq!(
            (b.on, b.path()),
            (2, "/cases/6753/runs/x/1".to_string()),
            "the browser ends where the app is: {:?}",
            b.calls
        );
    }

    /// A `go` given up that never lands is forgotten once it is past being
    /// late ([`LATE_FOR_MS`]): the user's own later Forward to the entry it
    /// was for is then the user's (review of fix-shared, finding 3b).
    #[test]
    fn a_late_go_that_never_lands_is_forgotten() {
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        let mut f = Follower::new(2);
        let (path, stamp) = b.user(-1);
        assert!(f.popped(&mut b, path, stamp).is_some());
        // The app holds; its go is lost.
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753/runs/x/1", 2, false)],
            "run",
        );
        b.queued.clear();
        b.now += 3500.0;
        f.follow(&mut b);
        // The user answers Don't Save: the app goes where the Back went.
        frame(&mut f, &mut b, &[at("/cases/6753", 1, false)], "6753");
        b.now += LATE_FOR_MS + 100.0;
        f.follow(&mut b);
        // Later, the user's own Forward.
        let (path, stamp) = b.user(1);
        assert_eq!(
            f.popped(&mut b, path, stamp),
            Some(Navigate::To {
                path: "/cases/6753/runs/x/1".into(),
                entry: 2
            }),
            "the user's Forward was swallowed: {:?}",
            b.calls
        );
        assert_eq!(b.gos(), 1, "{:?}", b.calls);
    }

    /// A `go` given up, then a push the app makes from the entry that `go`
    /// was for (Cancel, then New case): the `go` is not asked again, and
    /// the push waits for it (review of fix-shared, finding 3c).
    #[test]
    fn a_push_after_a_give_up_does_not_ask_the_same_go_again() {
        let mut b = Fake::with(&["/", "/cases/A", "/cases/A/runs/x"]);
        b.on = 1;
        let mut f = Follower::new(1);
        let (path, stamp) = b.user(-1);
        assert!(f.popped(&mut b, path, stamp).is_some());
        frame(&mut f, &mut b, &[at("/cases/A", 1, false)], "A");
        b.now += 3500.0;
        f.follow(&mut b);
        // The user stays (Cancel), then New case: a push from entry 1.
        frame(&mut f, &mut b, &[at("/cases/new", 2, true)], "New case");
        assert_eq!(b.gos(), 1, "the go was asked twice: {:?}", b.calls);
        // The stalled traversal lands.
        while let Some((path, stamp)) = b.land() {
            assert_eq!(
                f.popped(&mut b, path.clone(), stamp),
                None,
                "a landing at {path} was handed to the app"
            );
        }
        assert_eq!(
            (b.on, b.path()),
            (2, "/cases/new".to_string()),
            "{:?}",
            b.calls
        );
        assert_eq!(
            b.entries.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            [Some(0), Some(1), Some(2)],
            "one entry per stamp"
        );
        assert_eq!(b.title.as_deref(), Some("New case"));
    }

    /// Two of the user's Backs in one frame, followed by the app in that
    /// frame: no history call at all, as the browser is where the app is.
    #[test]
    fn the_users_own_moves_followed_in_one_frame_make_no_call() {
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        let mut f = Follower::new(2);
        for _ in 0..2 {
            let (path, stamp) = b.user(-1);
            assert!(f.popped(&mut b, path, stamp).is_some());
        }
        frame(
            &mut f,
            &mut b,
            &[at("/cases/6753", 1, false), at("/", 0, false)],
            "Cases",
        );
        assert!(b.calls.is_empty(), "{:?}", b.calls);
        assert_eq!(b.title.as_deref(), Some("Cases"));
    }

    /// The history calls made, without the warnings.
    fn made(b: &Fake) -> Vec<&str> {
        b.calls
            .iter()
            .map(String::as_str)
            .filter(|c| !c.starts_with("warn"))
            .collect()
    }

    /// A frame's moves are a step back and then a push from there (the
    /// editor's Leave, then New case): the `go` asked for the push is given
    /// up, then lands late. The push is still a push, made from where the
    /// `go` landed, so the entry ahead that the app's push dropped goes from
    /// the browser too (review of fix2, finding 4).
    #[test]
    fn a_push_whose_go_was_given_up_is_pushed_once_it_lands() {
        let mut b = Fake::with(&["/", "/cases/6753", "/cases/6753/runs/x/1"]);
        b.on = 1;
        let mut f = Follower::new(1);
        frame(
            &mut f,
            &mut b,
            &[at("/", 0, false), at("/cases/new", 1, true)],
            "New case",
        );
        assert_eq!(made(&b), ["go -1"]);
        b.now += LOST_AFTER_MS + 100.0;
        f.follow(&mut b);
        while let Some((path, stamp)) = b.land() {
            assert_eq!(
                f.popped(&mut b, path.clone(), stamp),
                None,
                "a landing at {path} was handed to the app"
            );
        }
        assert_eq!(made(&b), ["go -1", "push 1 /cases/new"]);
        assert_eq!(
            b.entries,
            [
                (Some(0), "/".to_string()),
                (Some(1), "/cases/new".to_string())
            ],
            "the entry ahead is dropped, as the app dropped it"
        );
        assert_eq!((b.on, b.title.as_deref()), (1, Some("New case")));
    }

    /// The same, and the `go` never lands: once it is past being late, the
    /// address still follows the app's place (the entry the browser is on,
    /// the push's own, takes its path), with no `go` asked again.
    #[test]
    fn a_push_whose_go_never_lands_still_takes_the_address() {
        let mut b = Fake::with(&["/", "/cases/6753"]);
        let mut f = Follower::new(1);
        frame(
            &mut f,
            &mut b,
            &[at("/", 0, false), at("/cases/new", 1, true)],
            "New case",
        );
        b.queued.clear();
        b.now += LOST_AFTER_MS + 100.0;
        f.follow(&mut b);
        b.now += LATE_FOR_MS + 100.0;
        f.follow(&mut b);
        assert_eq!(
            (b.stamp(), b.path()),
            (Some(1), "/cases/new".to_string()),
            "{:?}",
            b.calls
        );
        assert_eq!(made(&b), ["go -1", "replace 1 /cases/new"]);
        assert_eq!(b.title.as_deref(), Some("New case"));
    }
}
