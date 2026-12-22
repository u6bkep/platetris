//! Damascene's lint over every screen of the app, in every window of
//! `common::WINDOWS` and both colour schemes: any finding fails.
//! `PP_UI_REVIEW=1 cargo test -p pp-ui --test lint` also writes each
//! screen's bundle (SVG, tree, lint) under `target/pp-ui-review/`.

mod common;
use common::*;

#[test]
fn the_start_lints_clean() {
    let mut lints = Lints::default();
    lints.screen("start", &mut app_at("/"));
    let mut app = app_at("/");
    app.error = Some("notes.txt was not opened. The file is not a 3MF: invalid Zip archive.".into());
    lints.screen("start with an error", &mut app);
    lints.assert_clean();
}

#[test]
fn a_bed_lints_clean_as_it_lies() {
    let Some(mut app) = app_with("oven display mounts.3mf") else { return };
    let mut lints = Lints::default();
    lints.screen("bed as it lies", &mut app);
    lints.assert_clean();
}
