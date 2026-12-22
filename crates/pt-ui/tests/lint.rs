//! Damascene's lint over every screen of the app, in every window of
//! `common::WINDOWS` and both colour schemes: any finding fails.
//! `PT_UI_REVIEW=1 cargo test -p pt-ui --test lint` also writes each
//! screen's bundle (SVG, tree, lint) under `target/pt-ui-review/`.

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
    app.hovering = true;
    lints.screen("bed with a file dragged over", &mut app);
    lints.assert_clean();
}

#[test]
fn a_bed_lints_clean_while_it_is_filled_and_after() {
    use std::time::Duration;

    use pt_ui::screens;

    let Some(mut app) = app_with("oven display mounts.3mf") else { return };
    click(&mut app, "beds:tab:4");
    click(&mut app, screens::FILL);
    let began = std::time::Instant::now();
    while !app.open.as_ref().unwrap().beds[3].gained() {
        assert!(began.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(20));
        frame(&mut app, WINDOWS[0]);
    }
    let mut lints = Lints::default();
    lints.screen("bed being filled", &mut app);
    click(&mut app, screens::STOP);
    lints.screen("bed filled and stopped", &mut app);
    // Another project asked for over what was found.
    if let Some(other) = sample("paper_slicer_v2d_body_bambu.3mf") {
        app.open_project("paper_slicer_v2d_body_bambu.3mf".into(), other);
        lints.screen("the question before work is left", &mut app);
        click(&mut app, screens::STAY);
    }
    click(&mut app, screens::EXPORT);
    lints.screen("bed exported", &mut app);
    lints.assert_clean();
}

#[test]
fn a_bed_that_is_not_filled_lints_clean() {
    let Some(mut app) = app_with("paper_slicer_v2d_body_bambu.3mf") else { return };
    // A spacing that is no distance, and Fill pressed.
    app.open.as_mut().unwrap().spacing = "wide".into();
    click(&mut app, pt_ui::screens::FILL);
    assert!(app.error.is_some() && app.searching().is_none());
    let mut lints = Lints::default();
    lints.screen("bed with a spacing that is no distance", &mut app);
    lints.assert_clean();
}
