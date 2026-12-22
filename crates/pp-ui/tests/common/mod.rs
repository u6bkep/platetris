// In shape from fabric-cutting (crates/fc-ui/tests/common/mod.rs at ba38392).

//! The app driven natively, as a host drives it, with no window: frames
//! built and laid out, events handed in, and every screen linted.
#![allow(dead_code)]

use std::time::Duration;

use damascene_core::prelude::*;
use damascene_core::runtime::{PrepareTimings, RunnerCore};
use damascene_core::{AnimationMode, ColorScheme, Finding, LintReport};
use pp_ui::PpApp;
use pp_ui::app::{Incoming, Search};
use pp_ui::host::{Hosted, Mailbox};
use pp_ui::nav::Navigate;
use pp_ui::search::Threaded;

/// The windows every screen is linted in: a 1080p screen, a browser tab on
/// one (its toolbars take about 120 px), a 1440p monitor, and a narrow
/// window.
pub const WINDOWS: [(f32, f32); 4] = [(1920.0, 1080.0), (1920.0, 960.0), (2560.0, 1440.0), (960.0, 900.0)];

/// A sample project's bytes, from `print-packer/examples/` beside the
/// repository; `None`, said, when it is not there.
pub fn sample(name: &str) -> Option<Vec<u8>> {
    let path = format!("{}/../../../examples/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).ok();
    if bytes.is_none() {
        eprintln!("skipped: no {path}");
    }
    bytes
}

/// The app as it starts, at the address's path `path`, searching on a
/// thread.
pub fn app_at(path: &str) -> PpApp {
    let mut app = PpApp::new(Box::new(Threaded::new(|| {})), Mailbox::new());
    app.navigate(Navigate::To { path: path.into(), entry: 0 });
    app.take_locations();
    app
}

/// The app with a sample project handed to it, as a read file comes in.
pub fn app_with(name: &str) -> Option<PpApp> {
    let bytes = sample(name)?;
    let mut app = app_at("/");
    app.inbox().push(Incoming::File { name: name.into(), bytes: Ok(bytes) });
    frame(&mut app, WINDOWS[0]);
    Some(app)
}

/// One frame of the app, built for a window of the size given.
pub fn frame(app: &mut PpApp, (w, h): (f32, f32)) -> El {
    app.before_build();
    let theme = app.theme();
    let tree = app.build(&BuildCx::new(&theme).with_viewport(w, h));
    app.after_build();
    tree
}

/// A click on the element keyed `key`.
pub fn click(app: &mut PpApp, key: &str) {
    app.on_event(UiEvent::synthetic_click(key), &EventCx::default());
    frame(app, WINDOWS[0]);
}

/// Frames until the search on `bed` is no longer running, for at most
/// `most`.
pub fn until_ended(app: &mut PpApp, bed: usize, most: Duration) {
    let began = std::time::Instant::now();
    loop {
        frame(app, WINDOWS[0]);
        let running = matches!(app.open.as_ref().map(|open| &open.beds[bed].search), Some(Search::Running { .. }));
        if !running {
            return;
        }
        assert!(began.elapsed() < most, "the search on bed {bed} was still running after {most:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether the tree has an element keyed `key`.
pub fn has(el: &El, key: &str) -> bool {
    el.key.as_deref() == Some(key) || el.children.iter().any(|child| has(child, key))
}

/// All the text the tree shows, a line for each piece.
pub fn words(el: &El) -> String {
    let mut out = String::new();
    fn walk(el: &El, out: &mut String) {
        if let Some(text) = &el.text {
            out.push_str(text);
            out.push('\n');
        }
        for child in &el.children {
            walk(child, out);
        }
    }
    walk(el, &mut out);
    out
}

/// A runtime whose animations snap to where they end, so the lint judges a
/// settled tree.
pub fn settled() -> RunnerCore {
    let mut core = RunnerCore::new();
    core.set_animation_mode(AnimationMode::Settled);
    core
}

/// The app's tree laid out in `core` at `size`.
pub fn lay_out(core: &mut RunnerCore, app: &mut PpApp, (w, h): (f32, f32)) -> El {
    app.before_build();
    let theme = app.theme();
    let mut tree = app.build(&BuildCx::new(&theme).with_ui_state(&core.ui_state).with_viewport(w, h));
    app.after_build();
    core.set_theme(theme);
    let mut timings = PrepareTimings::default();
    core.prepare_layout(&mut tree, Rect::new(0.0, 0.0, w, h), 1.0, &mut timings, RunnerCore::no_time_shaders);
    core.snapshot(&tree, &mut timings);
    tree
}

/// What the lint found over a test's screens, in both colour schemes, each
/// finding with the screen and window it was found in.
#[derive(Default)]
pub struct Lints {
    screens: usize,
    found: Vec<String>,
}

impl Lints {
    /// Lints what `app` shows now, in every window: each laid out three
    /// times, as a host does (the first tells the app the scheme and the
    /// canvas its size, the next are drawn for them). With `PP_UI_REVIEW`
    /// set, each window's bundle (an SVG, the tree and the lint) is
    /// written under `target/pp-ui-review/`.
    pub fn screen(&mut self, what: &str, app: &mut PpApp) {
        self.screens += 1;
        for (scheme, size) in [ColorScheme::Light, ColorScheme::Dark].into_iter().flat_map(|s| WINDOWS.map(|w| (s, w))) {
            let mut core = settled();
            let mut prefs = damascene_core::AccessibilityPreferences::default();
            prefs.color_scheme = Some(scheme);
            core.set_accessibility_preferences(prefs);
            lay_out(&mut core, app, size);
            lay_out(&mut core, app, size);
            let mut tree = lay_out(&mut core, app, size);
            let theme = app.theme();
            let report: LintReport = damascene_core::lint(&tree, &core.ui_state, &theme);
            for f in &report.findings {
                self.found.push(format!("[{what}, {scheme:?}, {} × {}] {}", size.0, size.1, line(f)));
            }
            if std::env::var_os("PP_UI_REVIEW").is_some() {
                let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pp-ui-review");
                let bundle = damascene_core::render_bundle_with_theme(&mut tree, &mut core.ui_state, Rect::new(0.0, 0.0, size.0, size.1), &theme);
                let name = format!("{}-{scheme:?}-{}x{}", what.replace([' ', '/', ','], "_"), size.0, size.1);
                damascene_core::write_bundle(&bundle, &dir, &name).expect("write the review bundle");
            }
        }
    }

    /// Fails with every finding.
    pub fn assert_clean(self) {
        assert!(self.screens > 0, "no screen was linted");
        assert!(self.found.is_empty(), "{} lint findings:\n{}", self.found.len(), self.found.join("\n"));
    }
}

/// A finding as one line.
pub fn line(f: &Finding) -> String {
    let source = if f.source.line == 0 { "<no-source>".to_string() } else { format!("{}:{}", f.source.file, f.source.line) };
    format!("{:?} node={} {source} :: {}", f.kind, f.node_id, f.message)
}
