// Copied from fabric-cutting (crates/fc-ui/src/host/history.rs at ba38392),
// which adapted it from scan-to-cushion's pipeline_ui. Changed: a place is
// in the address's fragment, not its path.

//! The browser's history and address bar, following the app's
//! ([`Location`], [`Navigate`]): the decisions are [`super::follow`]'s
//! (each entry stamped with its index in the app's history, a `history.go`
//! that lands where it was sent whenever it comes, the moves after it
//! waiting); this makes the page's calls, and hears its `popstate`s.

use std::cell::RefCell;
use std::collections::VecDeque;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::follow::{Browser, Follower};
use super::{Hosted, WebHandle};
use crate::nav::{Location, Navigate};

const KEY: &str = "ppUiEntry";

/// No browser keeps more entries than this for a tab (Chrome keeps 50): a
/// stamp past it is not the page's, and is read as none.
const MOST: usize = 1000;

thread_local! {
    static FOLLOWER: RefCell<Follower> = RefCell::new(Follower::new(0));
    /// `popstate`s not yet taken: the path, and the entry its state names
    /// (none for an entry the page did not make, such as a `#` typed in the
    /// address).
    static POPPED: RefCell<VecDeque<(String, Option<usize>)>> = const { RefCell::new(VecDeque::new()) };
}

fn entry_of(state: &JsValue) -> Option<usize> {
    let n = js_sys::Reflect::get(state, &KEY.into()).ok()?.as_f64()?;
    (n >= 0.0 && n.fract() == 0.0 && n < MOST as f64).then_some(n as usize)
}

fn state(entry: usize) -> JsValue {
    let state = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&state, &KEY.into(), &(entry as f64).into());
    state.into()
}

/// The place the address names: its fragment, `#/bed/2`, read as the path
/// `/bed/2`. The page is served as static files, and a server of files
/// answers only for the files it has (`docs/design.md` section 3).
fn path() -> String {
    let hash = web_sys::window().and_then(|w| w.location().hash().ok()).unwrap_or_default();
    match hash.trim_start_matches('#') {
        "" => "/".into(),
        path => path.to_owned(),
    }
}

/// A place's path as the address has it.
fn address(path: &str) -> String {
    format!("#{path}")
}

fn browser_history() -> Option<web_sys::History> {
    web_sys::window()?.history().ok()
}

/// The page's history, as the follower uses it.
struct Page(web_sys::History);

impl Browser for Page {
    fn path(&self) -> String {
        path()
    }
    fn stamp(&self) -> Option<usize> {
        self.0.state().ok().and_then(|s| entry_of(&s))
    }
    fn now(&self) -> f64 {
        js_sys::Date::now()
    }
    fn restamp(&mut self, entry: usize) {
        let _ = self.0.replace_state(&state(entry), "");
    }
    fn push(&mut self, entry: usize, path: &str) -> Result<(), String> {
        self.0
            .push_state_with_url(&state(entry), "", Some(&address(path)))
            .map_err(|e| format!("{e:?}"))
    }
    fn replace(&mut self, entry: usize, path: &str) -> Result<(), String> {
        self.0
            .replace_state_with_url(&state(entry), "", Some(&address(path)))
            .map_err(|e| format!("{e:?}"))
    }
    fn go(&mut self, delta: i32) -> Result<(), String> {
        self.0.go_with_delta(delta).map_err(|e| format!("{e:?}"))
    }
    fn set_title(&mut self, title: &str) {
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_title(title);
        }
    }
    fn warn(&mut self, message: &str) {
        web_sys::console::warn_1(&message.into());
    }
}

/// Runs `f` on the follower with the page's history.
fn with(f: impl FnOnce(&mut Follower, &mut Page)) {
    let Some(history) = browser_history() else {
        return;
    };
    FOLLOWER.with(|follower| f(&mut follower.borrow_mut(), &mut Page(history)));
}

/// The page's start, before the first frame: stamps the page's entry (its
/// index from its state, when it has one, else 0), listens for `popstate`,
/// and hands the app the page's path.
pub(super) fn start(app: &mut impl Hosted, handle: WebHandle) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(history) = window.history() else {
        return;
    };
    let entry = history.state().ok().and_then(|s| entry_of(&s)).unwrap_or(0);
    FOLLOWER.with(|f| *f.borrow_mut() = Follower::new(entry));
    let _ = history.replace_state(&state(entry), "");
    let popped =
        Closure::<dyn FnMut(web_sys::PopStateEvent)>::new(move |e: web_sys::PopStateEvent| {
            POPPED.with(|p| p.borrow_mut().push_back((path(), entry_of(&e.state()))));
            handle.request_redraw();
        });
    let _ = window.add_event_listener_with_callback("popstate", popped.as_ref().unchecked_ref());
    // The page's listeners live as long as the page.
    popped.forget();
    app.navigate(Navigate::To {
        path: path(),
        entry,
    });
}

/// The next `popstate` for the app: the landings of the host's own
/// `history.go`s are not (the moves that waited on them are followed).
pub(super) fn take() -> Option<Navigate> {
    loop {
        let (path, entry) = POPPED.with(|p| p.borrow_mut().pop_front())?;
        let mut to = None;
        with(|f, page| to = f.popped(page, path, entry));
        if to.is_some() {
            return to;
        }
    }
}

/// A move of the app, followed with the rest of the frame's moves.
pub(super) fn show(location: &Location) {
    FOLLOWER.with(|f| f.borrow_mut().show(location.clone()));
}

/// The page's title for the place the app is at: set once the browser is
/// there.
pub(super) fn title(title: &str) {
    with(|f, page| f.title(page, title));
}

/// Follows the moves that wait; also after each frame, so a `go` given up
/// lets the moves go on.
pub(super) fn follow() {
    with(|f, page| f.follow(page));
}
