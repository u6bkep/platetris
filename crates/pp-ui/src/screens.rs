//! What the app shows (`docs/design.md` section 8): with nothing open, a
//! place to hand it a project; with a project open, one of its beds, with
//! what fills it and what gives the result back.

use damascene_core::prelude::*;
use pp_nest::{Ended, Note, Turns};

use crate::app::{Open, PpApp, Search};
use crate::canvas;

pub const BROWSE: &str = "open:browse";
pub const FILL: &str = "bed:fill";
pub const STOP: &str = "bed:stop";
pub const EXPORT: &str = "export";
pub const SPACING: &str = "field:spacing";
pub const MARGIN: &str = "field:margin";
/// The beds' tabs, and what the key of one starts with: the bed's number
/// follows, from 1.
pub const BEDS: &str = "beds";
pub const BEDS_TAB: &str = "beds:tab:";
/// The same of the turns: `any`, `quarter` or `none` follows.
pub const TURNS: &str = "turns";
pub const TURNS_TAB: &str = "turns:tab:";

const LEAVE: &str = "leave";
pub const STAY: &str = "leave:stay";
pub const DISCARD: &str = "leave:discard";
pub const LEAVE_DISMISS: &str = "leave:dismiss";

/// How wide the panel beside the bed is.
const PANEL: f32 = 320.0;

/// How a spacing or a margin is typed: in millimetres, by halves.
pub fn distance_opts() -> NumericInputOpts<'static> {
    NumericInputOpts::new().min(0.0).max(1000.0).step(0.5).suffix("mm")
}

/// The screen for where the app is, under the question before unsaved
/// work is left, when that is open.
pub fn screen(app: &PpApp, cx: &BuildCx) -> El {
    let main = match (app.bed(), &app.open) {
        (Some(bed), Some(open)) => bed_screen(app, open, bed, cx),
        _ => start(app),
    };
    overlays(main, [leaving(app), app.hovering.then(hovering)])
}

/// A file is dragged over the window: it can be let go anywhere.
fn hovering() -> El {
    overlay([card([row([icon(IconName::Upload).color(tokens::PRIMARY), text("Drop to open").semibold()]).gap(tokens::SPACE_2).align(Align::Center).padding(tokens::SPACE_6).width(Size::Hug).height(Size::Hug)]).width(Size::Hug).height(Size::Hug)]).fill(tokens::OVERLAY_SCRIM)
}

/// Nothing open: drop a project, or browse for one.
fn start(app: &PpApp) -> El {
    let mut body = vec![
        h1("Print Packer"),
        paragraph("Fills each bed of a 3D print project with as many sets of its parts as fit, and gives the project back with them.").muted().center_text().wrap_text(),
        paragraph("Drop a project saved by PrusaSlicer, Bambu Studio or OrcaSlicer here (a .3mf file).").center_text().wrap_text(),
        button("Browse…").key(BROWSE).primary(),
    ];
    if app.reading {
        body.push(row([spinner(), text("Reading the project…").muted()]).gap(tokens::SPACE_2).align(Align::Center).width(Size::Hug).height(Size::Hug));
    }
    if let Some(error) = &app.error {
        body.push(problem(error));
    }
    column([column(body).gap(tokens::SPACE_4).align(Align::Center).max_width(560.0).height(Size::Hug)]).align(Align::Center).justify(Justify::Center).padding(tokens::SPACE_6).fill_size()
}

fn problem(what: &str) -> El {
    alert([alert_title("That did not work"), alert_description(what.to_owned())]).destructive()
}

/// A bed of the open project.
fn bed_screen(app: &PpApp, open: &Open, bed: usize, cx: &BuildCx) -> El {
    let on = &open.beds[bed];
    let gained = open.beds.iter().any(|bed| bed.gained());
    let export = button("Export").key(EXPORT).tooltip("Save the project with every bed that gained holding what was found");
    let export = if !gained {
        export.secondary().disabled()
    } else if open.unsaved() {
        export.primary()
    } else {
        export.secondary()
    };
    let header = row([
        text(open.name.clone()).semibold().nowrap_text(),
        tabs_list(BEDS, &(bed + 1), (1..=open.beds.len()).map(|number| (number, format!("Bed {number}")))).width(Size::Hug),
        spacer(),
        button("Open…").key(BROWSE).secondary(),
        export,
    ])
    .gap(tokens::SPACE_4)
    .align(Align::Center)
    .padding(Sides::xy(tokens::SPACE_4, tokens::SPACE_2))
    .fill_width()
    .height(Size::Hug)
    .border_b();

    let turns = match open.turns {
        Turns::Any => "any",
        Turns::Quarter => "quarter",
        Turns::AsPlaced => "none",
    };
    let running = app.searching() == Some(bed);
    let action = if running { button("Stop").key(STOP).secondary() } else { button(if on.best.is_some() { "Fill again" } else { "Fill" }).key(FILL).primary() };
    let mut panel = vec![
        field("Spacing between parts", distance(SPACING, &open.spacing, &app.selection, "Spacing between parts, in millimetres")),
        field("Margin to the bed's edge", distance(MARGIN, &open.margin, &app.selection, "Margin to the bed's edge, in millimetres")),
        field("Turns allowed", tabs_list(TURNS, &turns, [("any", "Any angle"), ("quarter", "Quarter"), ("none", "None")])),
        action.fill_width(),
    ];
    panel.extend(status(app, open, bed).into_iter().map(|line| paragraph(line).wrap_text()));
    if let Ok(job) = &on.job {
        panel.extend(job.notes.iter().map(|note| paragraph(note_text(note)).muted().wrap_text()));
    }
    if let Some(error) = &app.error {
        panel.push(problem(error));
    }
    let panel = scroll([column(panel).gap(tokens::SPACE_4).padding(tokens::SPACE_4).fill_width().height(Size::Hug)]).width(Size::Fixed(PANEL)).fill_height().border_r();

    column([header, row([panel, canvas::canvas(&open.scene(bed), &app.canvas, cx)]).fill_size()]).fill_size()
}

/// A field for a distance, named `label`: damascene's `numeric_input`,
/// with the name on the field inside it, which is what a screen reader
/// reaches (a `field`'s label names only the row around it). As
/// fabric-cutting's `number_field`.
fn distance(key: &str, value: &str, selection: &Selection, label: &str) -> El {
    let mut el = numeric_input(key, value, selection, distance_opts());
    let inner = format!("{key}:field");
    for child in el.children.iter_mut() {
        if child.key.as_deref() == Some(inner.as_str()) {
            *child = std::mem::replace(child, El::new(Kind::Group)).aria_label(label.to_owned());
        }
    }
    el
}

/// What is to be said of a bed: what it holds, and how its search stands.
fn status(app: &PpApp, open: &Open, bed: usize) -> Vec<String> {
    let on = &open.beds[bed];
    let mut lines = Vec::new();
    let job = match &on.job {
        Ok(job) => job,
        Err(refused) => return vec![format!("This bed is not filled: {refused}.")],
    };
    let in_a_set: usize = job.request.set.iter().map(|item| item.count).sum();
    match &on.best {
        None => lines.push(format!("As it lies, the bed holds one set: {in_a_set} {}.", parts(in_a_set))),
        Some((_, layout)) => lines.push(format!("{} sets found: {} {}.", layout.sets, layout.placed.len(), parts(layout.placed.len()))),
    }
    match &on.search {
        Search::Idle => lines.push("Fill puts on as many sets as there is room for.".into()),
        Search::Running { since } => lines.push(format!("Looking for room for another set… {} s. Stop keeps what is found.", since.elapsed().as_secs())),
        Search::Ended(ended) => lines.push(match ended {
            Ended::Full => "There is no room for another set.".into(),
            Ended::NoRoomFound => "Another set did not go in. Fill again tries from other places.".into(),
            Ended::OutOfTime => "The time was up.".into(),
            Ended::Stopped => "Stopped.".into(),
            Ended::TooMany => format!("Another set would make more than {} parts.", pp_nest::MOST_COPIES),
            Ended::Fault(measured) => format!("The next layout measured short and was thrown away, which is a fault in this tool: parts {:.3} mm apart, {:.3} mm from the edge.", measured.between_mm, measured.edge_mm),
        }),
        Search::Failed(why) => lines.push(format!("The bed could not be filled: {why}")),
    }
    if on.gained() {
        lines.push(if on.exported { "This layout has been exported.".into() } else { "Export saves the project with this layout.".to_owned() });
    } else if on.best.is_some() && app.searching() != Some(bed) {
        lines.push("One set is what the bed holds already: it is left as it lies.".into());
    }
    lines
}

fn parts(count: usize) -> &'static str {
    if count == 1 { "part" } else { "parts" }
}

fn note_text(note: &Note) -> String {
    match note {
        Note::WipeTower => "The wipe tower is switched on. If the print uses more than one material, each bed needs room for a tower, and none is left for it.".into(),
        Note::KeptAreas => "The printer keeps part of its bed for itself, and parts may be put there.".into(),
        Note::InPieces { pieces, .. } => format!("A part is in {pieces} pieces seen from above. It is nested as the shape stretched round them all, which wastes the room between."),
    }
}

/// The question before unsaved work is left, while one is open.
fn leaving(app: &PpApp) -> Option<El> {
    let name = &app.leaving.as_ref()?.name;
    Some(dialog(
        LEAVE,
        [
            dialog_header([dialog_title("Discard what was found?"), dialog_description(format!("Layouts found for the project that is open have not been exported. Opening {name} discards them."))]),
            dialog_footer([button("Keep the project open").key(STAY).secondary(), button("Discard and open").key(DISCARD).destructive()]),
        ],
    ))
}
