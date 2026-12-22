//! A project opened, a bed filled, and the project given back, with the
//! app driven as a host drives it. The samples are in
//! `print-packer/examples/`, beside the repository; a test whose sample is
//! not there is skipped.

mod common;
use std::time::Duration;

use common::*;
use damascene_core::prelude::*;
use pp_nest::Ended;
use pp_ui::app::Search;
use pp_ui::host::Hosted;
use pp_ui::route::Route;
use pp_ui::screens;

#[test]
fn a_project_opens_at_its_first_bed_as_it_lies() {
    let Some(mut app) = app_with("oven display mounts.3mf") else { return };
    assert_eq!(app.route(), &Route::Bed(0));
    assert_eq!(app.title(), "Bed 1 · oven display mounts.3mf · Print Packer");
    let open = app.open.as_ref().unwrap();
    assert_eq!(open.beds.len(), 4);
    assert_eq!((open.spacing.as_str(), open.margin.as_str()), ("2", "0"));
    // Three crosses and a plate, each where it lay.
    assert_eq!(open.scene(0).shadows.len(), 4);
    assert_eq!(open.scene(3).shadows.len(), 3);
    assert!(!app.unsaved());
    let said = words(&frame(&mut app, WINDOWS[0]));
    assert!(said.contains("As it lies, the bed holds one set: 4 parts."), "{said}");
    assert!(said.contains("The wipe tower is switched on."), "{said}");
}

#[test]
fn the_beds_tabs_move_between_beds_and_the_address_follows() {
    let Some(mut app) = app_with("oven display mounts.3mf") else { return };
    app.take_locations();
    click(&mut app, "beds:tab:4");
    assert_eq!(app.route(), &Route::Bed(3));
    let told = app.take_locations();
    assert_eq!(told.iter().map(|l| (l.path.as_str(), l.pushed)).collect::<Vec<_>>(), [("/bed/4", true)]);
    assert!(words(&frame(&mut app, WINDOWS[0])).contains("As it lies, the bed holds one set: 3 parts."));
}

#[test]
fn a_bed_is_filled_and_the_project_given_back() {
    let Some(mut app) = app_with("oven display mounts.3mf") else { return };
    click(&mut app, "beds:tab:4");
    click(&mut app, screens::FILL);
    assert_eq!(app.searching(), Some(3));
    assert!(has(&frame(&mut app, WINDOWS[0]), screens::STOP));

    // More sets are found within a moment; the search is then stopped
    // rather than waited out.
    let began = std::time::Instant::now();
    while app.open.as_ref().unwrap().beds[3].best.as_ref().is_none_or(|(_, layout)| layout.sets < 6) {
        assert!(began.elapsed() < Duration::from_secs(60), "six sets were not found");
        std::thread::sleep(Duration::from_millis(20));
        frame(&mut app, WINDOWS[0]);
    }
    click(&mut app, screens::STOP);
    assert_eq!(app.searching(), None);
    let open = app.open.as_ref().unwrap();
    assert_eq!(open.beds[3].search, Search::Ended(Ended::Stopped));
    let sets = open.beds[3].best.as_ref().unwrap().1.sets;
    assert_eq!(open.scene(3).shadows.len(), 3 * sets);
    assert!(app.unsaved());
    let said = words(&frame(&mut app, WINDOWS[0]));
    assert!(said.contains(&format!("{sets} sets found: {} parts.", 3 * sets)), "{said}");

    // Exported, it is a project with that bed holding what was found.
    click(&mut app, screens::EXPORT);
    let mut saved = app.take_downloads();
    assert_eq!(saved.len(), 1);
    let (name, bytes) = saved.pop().unwrap();
    assert_eq!(name, "oven display mounts packed.3mf");
    let project = pp_3mf::read(&bytes).unwrap();
    assert_eq!(project.set(3, &project.parts()), vec![(0, 3 * sets)]);
    assert_eq!(project.set(0, &project.parts()), vec![(0, 3), (1, 1)]);
    assert!(!app.unsaved());
}

#[test]
fn a_search_runs_to_its_end() {
    let Some(mut app) = app_with("paper_slicer_v2d_body_bambu.3mf") else { return };
    // Four bodies and four covers are half the plate: one set, and no
    // room for another by area.
    click(&mut app, screens::FILL);
    until_ended(&mut app, 0, Duration::from_secs(60));
    let open = app.open.as_ref().unwrap();
    assert_eq!(open.beds[0].search, Search::Ended(Ended::Full));
    assert!(!open.beds[0].gained() && !app.unsaved());
    let said = words(&frame(&mut app, WINDOWS[0]));
    assert!(said.contains("One set is what the bed holds already"), "{said}");
}

#[test]
fn opening_over_unsaved_work_asks_first() {
    let Some(mut app) = app_with("oven display mounts.3mf") else { return };
    let Some(other) = sample("paper_slicer_v2d_body_bambu.3mf") else { return };
    click(&mut app, "beds:tab:4");
    click(&mut app, screens::FILL);
    let began = std::time::Instant::now();
    while !app.unsaved() {
        assert!(began.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(20));
        frame(&mut app, WINDOWS[0]);
    }
    click(&mut app, screens::STOP);

    app.open_project("other.3mf".into(), other.clone());
    assert!(app.leaving.is_some());
    assert!(has(&frame(&mut app, WINDOWS[0]), screens::DISCARD));
    // Kept: the project is still the one that was open, with its layout.
    click(&mut app, screens::STAY);
    assert!(app.leaving.is_none() && app.unsaved());
    assert_eq!(app.open.as_ref().unwrap().name, "oven display mounts.3mf");
    // Discarded: the other is open, at its first bed.
    app.open_project("other.3mf".into(), other);
    click(&mut app, screens::DISCARD);
    assert_eq!(app.open.as_ref().unwrap().name, "other.3mf");
    assert_eq!(app.route(), &Route::Bed(0));
    assert!(!app.unsaved());
}

#[test]
fn what_is_no_project_is_said_and_nothing_opens() {
    let mut app = app_at("/");
    app.open_project("notes.txt".into(), b"not a project".to_vec());
    assert!(app.open.is_none());
    assert_eq!(app.route(), &Route::Start);
    let said = words(&frame(&mut app, WINDOWS[0]));
    assert!(said.contains("notes.txt was not opened."), "{said}");
}

#[test]
fn an_address_for_a_bed_that_is_not_there_opens_what_is() {
    // With nothing open, a bed's address is the start's.
    let app = app_at("/bed/3");
    assert_eq!(app.route(), &Route::Start);
    // With a project open, a bed it lacks is its first.
    let Some(mut app) = app_with("oven display mounts.3mf") else { return };
    use pp_ui::nav::Navigate;
    app.navigate(Navigate::To { path: "/bed/9".into(), entry: 5 });
    assert_eq!(app.route(), &Route::Bed(0));
    app.navigate(Navigate::To { path: "/bed/2".into(), entry: 6 });
    assert_eq!(app.route(), &Route::Bed(1));
}

#[test]
fn the_desktops_scheme_is_drawn_in_the_frame_that_follows_it() {
    let mut app = app_at("/");
    let light = app.theme().palette().background;
    app.color_scheme(Some(damascene_core::ColorScheme::Dark));
    assert_ne!(app.theme().palette().background, light);
    app.color_scheme(None);
    assert_eq!(app.theme().palette().background, light);
}

#[test]
fn a_file_dragged_over_the_window_is_invited_and_opens_when_dropped() {
    let mut app = app_at("/");
    let file = |kind, path: Option<std::path::PathBuf>| {
        let mut event = UiEvent::synthetic_click("");
        (event.kind, event.key, event.path) = (kind, None, path);
        event
    };
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../examples/oven display mounts.3mf");
    let invited = |app: &mut pp_ui::PpApp| words(&frame(app, WINDOWS[0])).contains("Drop to open");
    app.on_event(file(UiEventKind::FileHovered, Some(path.clone())), &EventCx::default());
    assert!(invited(&mut app));
    app.on_event(file(UiEventKind::FileHoverCancelled, None), &EventCx::default());
    assert!(!invited(&mut app));
    if sample("oven display mounts.3mf").is_none() {
        return;
    }
    app.on_event(file(UiEventKind::FileHovered, Some(path.clone())), &EventCx::default());
    app.on_event(file(UiEventKind::FileDropped, Some(path)), &EventCx::default());
    assert!(!invited(&mut app));
    assert_eq!(app.route(), &Route::Bed(0));
}

#[test]
fn the_folder_is_that_of_the_project_open_not_of_one_asked_for() {
    let Some(bytes) = sample("oven display mounts.3mf") else { return };
    let folder = std::env::temp_dir().join(format!("pp-ui-folder-{}", std::process::id()));
    let (one, other) = (folder.join("one"), folder.join("other"));
    for (dir, name, bytes) in [(&one, "a.3mf", &bytes[..]), (&other, "b.3mf", &bytes[..]), (&other, "bad.3mf", b"no project")] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let mut app = app_at("/");
    let at = |app: &pp_ui::PpApp| app.open.as_ref().and_then(|open| open.folder.clone());
    app.open_path(&one.join("a.3mf"));
    assert_eq!(at(&app).as_ref(), Some(&one));
    // One that does not open.
    app.open_path(&other.join("bad.3mf"));
    assert_eq!(at(&app).as_ref(), Some(&one));
    // One turned down for what was found.
    click(&mut app, "beds:tab:4");
    click(&mut app, screens::FILL);
    let began = std::time::Instant::now();
    while !app.unsaved() {
        assert!(began.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(20));
        frame(&mut app, WINDOWS[0]);
    }
    app.open_path(&other.join("b.3mf"));
    click(&mut app, screens::STAY);
    assert_eq!(at(&app).as_ref(), Some(&one));
    // And one taken.
    app.open_path(&other.join("b.3mf"));
    click(&mut app, screens::DISCARD);
    assert_eq!(at(&app).as_ref(), Some(&other));
    std::fs::remove_dir_all(&folder).unwrap();
}
