//! The app (`docs/design.md` section 8): the project that is open, where
//! the user is in it ([`History`]), and the search. `build` lays out the
//! place the app is at (`screens`); `on_event` routes each event by its
//! key.
//!
//! **Leaving loses no work silently.** A layout found and not exported is
//! unsaved work. Opening another project over it asks first; closing or
//! reloading the page gets the browser's own question
//! (`Hosted::unsaved`).

use std::path::{Path, PathBuf};

use damascene_core::prelude::*;
use pp_3mf::Rewrite;
use pp_model::Project;
use pp_nest::{Ended, Job, Layout, Refused, Request, Turns};
use pp_shadow::Options;
use web_time::Instant;

use crate::canvas::{self, CanvasState, Drawn, Scene};
use crate::files::Picked;
use crate::host::{Hosted, Mailbox};
use crate::nav::{History, Location, Navigate};
use crate::route::{self, Route};
use crate::search::{Searcher, Told};
use crate::{screens, theme};

/// What every text field's key starts with: while the selection is in
/// one, plain keys type into it rather than trigger shortcuts.
pub const FIELD: &str = "field:";

/// How far a part's outline may lie outside its shadow (section 5).
const TOLERANCE_MM: f64 = 0.05;
/// How often a set that will not go in is tried before the search ends
/// (section 6).
const TRIES: usize = 3;

/// What comes to the app from outside a frame: a file's bytes, once read.
pub enum Incoming {
    File { name: String, bytes: Result<Vec<u8>, String> },
}

/// How a bed's search stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Search {
    /// Not started.
    Idle,
    /// Looking, since when.
    Running { since: Instant },
    Ended(Ended),
    /// It could not be made, and why.
    Failed(String),
}

/// A bed of the open project.
pub struct Bed {
    /// Its job with the settings as they were when the project was opened
    /// or the bed last filled, or why it is not nested.
    pub job: Result<Job, Refused>,
    /// For each item of the job's set, which of the project's parts it is:
    /// a part has one colour on every bed.
    pub parts: Vec<usize>,
    /// The bed as it lay when opened.
    pub lies: Layout,
    /// The most sets found, with the job it is a layout of.
    pub best: Option<(Job, Layout)>,
    pub search: Search,
    /// Whether `best` is in a file the user has been given.
    pub exported: bool,
}

impl Bed {
    /// Whether the bed has a layout worth writing: more sets than it
    /// held.
    pub fn gained(&self) -> bool {
        self.best.as_ref().is_some_and(|(_, layout)| layout.sets > 1)
    }
}

/// The project that is open.
pub struct Open {
    pub name: String,
    /// The folder it is in, in full: known to a window of its own, never to
    /// a page.
    pub folder: Option<PathBuf>,
    bytes: Vec<u8>,
    pub project: Project,
    pub beds: Vec<Bed>,
    /// The spacing and margin as typed, and the turns allowed.
    pub spacing: String,
    pub margin: String,
    pub turns: Turns,
}

impl Open {
    fn new(name: String, bytes: Vec<u8>) -> Result<Self, String> {
        let project = pp_3mf::read(&bytes).map_err(|e| e.to_string())?;
        let offer = pp_nest::offered(&project.settings);
        let mut open = Self { name, folder: None, bytes, project, beds: Vec::new(), spacing: number(offer.spacing_mm), margin: number(offer.margin_mm), turns: Turns::Any };
        open.beds = (0..open.project.beds.len())
            .map(|bed| {
                let job = open.job(bed);
                let (parts, lies) = match &job {
                    Ok(job) => (open.parts_of(job), job.lies(&open.project)),
                    Err(_) => (Vec::new(), Layout::default()),
                };
                Bed { job, parts, lies, best: None, search: Search::Idle, exported: false }
            })
            .collect();
        Ok(open)
    }

    /// The spacing and margin in force: what is typed, where it is a
    /// distance.
    pub fn distances(&self) -> Option<(f64, f64)> {
        let distance = |text: &str| text.trim().parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0);
        Some((distance(&self.spacing)?, distance(&self.margin)?))
    }

    fn job(&self, bed: usize) -> Result<Job, Refused> {
        let offer = pp_nest::offered(&self.project.settings);
        let (spacing, margin) = self.distances().unwrap_or((offer.spacing_mm, offer.margin_mm));
        pp_nest::job(&self.project, bed, spacing, margin, self.turns, &Options { tolerance_mm: TOLERANCE_MM })
    }

    fn parts_of(&self, job: &Job) -> Vec<usize> {
        let parts = self.project.parts();
        job.instances.iter().map(|instances| parts.iter().position(|part| part.instances.contains(&instances[0])).unwrap_or(0)).collect()
    }

    /// What the canvas shows of a bed: the most sets found, or the bed as
    /// it lay.
    pub fn scene(&self, bed: usize) -> Scene {
        let on = &self.beds[bed];
        let (job, layout) = match (&on.best, &on.job) {
            (Some((job, layout)), _) => (Some(job), layout),
            (None, Ok(job)) => (Some(job), &on.lies),
            (None, Err(_)) => (None, &on.lies),
        };
        let shadows = job.map_or_else(Vec::new, |job| layout.placed.iter().map(|placed| Drawn { part: on.parts.get(placed.item).copied().unwrap_or(0), outline: job.request.set[placed.item].outline.iter().map(|&p| placed.apply(p)).collect() }).collect());
        Scene { bed: self.project.bed.bounds(), margin_mm: job.map_or(0.0, |job| job.request.margin_mm), shadows }
    }

    /// Whether any bed has a layout the user has not been given.
    pub fn unsaved(&self) -> bool {
        self.beds.iter().any(|bed| bed.gained() && !bed.exported)
    }

    /// The project with every bed that gained holding what was found.
    fn packed(&self) -> Result<Vec<u8>, String> {
        let rewrites: Vec<Rewrite> = self.beds.iter().enumerate().filter(|(_, bed)| bed.gained()).filter_map(|(index, bed)| bed.best.as_ref().map(|(job, layout)| Rewrite { bed: index, replicas: job.replicas(&self.project, layout) })).collect();
        pp_3mf::write(&self.bytes, &self.project, &rewrites).map_err(|e| e.to_string())
    }
}

/// A distance as a field shows it.
fn number(x: f64) -> String {
    format!("{x}")
}

/// The name a packed project is saved under: the project's, marked.
pub fn packed_name(name: &str) -> String {
    let stem = name.strip_suffix(".3mf").or_else(|| name.strip_suffix(".3MF")).unwrap_or(name);
    format!("{stem} packed.3mf")
}

/// A project's file, handed over to be opened.
pub struct Handed {
    pub name: String,
    folder: Option<PathBuf>,
    bytes: Vec<u8>,
}

pub struct PpApp {
    pub open: Option<Open>,
    pub history: History,
    pub canvas: CanvasState,
    search: Box<dyn Searcher>,
    /// The search running: its bed, its number, and its job.
    running: Option<(usize, u64, Job)>,
    runs: u64,
    inbox: Mailbox<Incoming>,
    /// A project the user asked to open while the one open has unsaved
    /// work: the question is open.
    pub leaving: Option<Handed>,
    /// What went wrong last, said until something else is done.
    pub error: Option<String>,
    /// A file is being read.
    pub reading: bool,
    /// A file is being dragged over the window.
    pub hovering: bool,
    pub selection: Selection,
    browses: Vec<String>,
    downloads: Vec<(String, Vec<u8>)>,
    /// Files the host is to read: the browser's number for each, and its
    /// name.
    reads: Vec<Picked>,
    /// Whether the desktop's colour scheme is dark.
    dark: bool,
}

impl PpApp {
    pub fn new(search: Box<dyn Searcher>, inbox: Mailbox<Incoming>) -> Self {
        Self {
            open: None,
            history: History::new(Route::HOME),
            canvas: CanvasState::default(),
            search,
            running: None,
            runs: 0,
            inbox,
            leaving: None,
            error: None,
            reading: false,
            hovering: false,
            selection: Selection::default(),
            browses: Vec::new(),
            downloads: Vec::new(),
            reads: Vec::new(),
            dark: false,
        }
    }

    pub fn route(&self) -> &Route {
        self.history.route()
    }

    /// The bed the app is at, when a project is open.
    pub fn bed(&self) -> Option<usize> {
        match (self.route(), &self.open) {
            (Route::Bed(bed), Some(open)) if *bed < open.beds.len() => Some(*bed),
            _ => None,
        }
    }

    /// The bed being searched.
    pub fn searching(&self) -> Option<usize> {
        self.running.as_ref().map(|(bed, _, _)| *bed)
    }

    /// Whether a text field is being edited.
    pub fn typing(&self) -> bool {
        self.selection.range.as_ref().is_some_and(|r| r.anchor.key.starts_with(FIELD))
    }

    /// Opens a project, asking first if the one open has unsaved work.
    pub fn open_project(&mut self, name: String, bytes: Vec<u8>) {
        self.open_handed(Handed { name, folder: None, bytes });
    }

    fn open_handed(&mut self, handed: Handed) {
        if self.open.as_ref().is_some_and(Open::unsaved) {
            self.leaving = Some(handed);
        } else {
            self.open_now(handed);
        }
    }

    /// Opens the project at a path, as [`Self::open_project`] does: what a
    /// window of its own is handed.
    pub fn open_path(&mut self, path: &Path) {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read(path) {
            Ok(bytes) => self.open_handed(Handed { name, folder: std::path::absolute(path).ok().and_then(|path| path.parent().map(Path::to_owned)), bytes }),
            Err(why) => self.error = Some(format!("{name} could not be read: {why}.")),
        }
    }

    fn open_now(&mut self, Handed { name, folder, bytes }: Handed) {
        self.stop();
        match Open::new(name.clone(), bytes) {
            Ok(open) => {
                self.open = Some(Open { folder, ..open });
                self.error = None;
                self.canvas.reset();
                // A place of the project now open, in place of the one the
                // app was at.
                if *self.route() == Route::Bed(0) {
                    self.history.replace(Route::Bed(0));
                } else {
                    self.history.push(Route::Bed(0));
                }
            }
            Err(why) => self.error = Some(format!("{name} was not opened. {why}")),
        }
    }

    /// Starts filling a bed, in place of whatever search is running.
    pub fn fill(&mut self, bed: usize) {
        self.stop();
        let Some(open) = self.open.as_mut() else { return };
        if open.distances().is_none() {
            self.error = Some("The spacing and the margin are each to be a distance in millimetres.".into());
            return;
        }
        self.error = None;
        let job = open.job(bed);
        open.beds[bed].job = job.clone();
        match job {
            Ok(job) => {
                open.beds[bed].parts = open.parts_of(&job);
                self.runs += 1;
                let request = Request { tries: TRIES, ..job.request.clone() };
                open.beds[bed].search = Search::Running { since: Instant::now() };
                self.search.start(self.runs, request);
                self.running = Some((bed, self.runs, job));
            }
            Err(refused) => open.beds[bed].search = Search::Failed(refused.to_string()),
        }
    }

    /// Stops the search running, if one is: its bed keeps what was found.
    pub fn stop(&mut self) {
        self.search.stop();
        if let (Some((bed, _, _)), Some(open)) = (self.running.take(), self.open.as_mut())
            && let Some(on) = open.beds.get_mut(bed)
        {
            on.search = Search::Ended(Ended::Stopped);
        }
    }

    /// Gives the user the project with what was found.
    pub fn export(&mut self) {
        let Some(open) = self.open.as_mut() else { return };
        match open.packed() {
            Ok(bytes) => {
                self.downloads.push((packed_name(&open.name), bytes));
                for bed in &mut open.beds {
                    bed.exported = bed.gained();
                }
                self.error = None;
            }
            Err(why) => self.error = Some(why),
        }
    }

    /// Takes what the search has said.
    fn hear(&mut self) {
        for told in self.search.take() {
            let Some((bed, run, job)) = self.running.as_ref() else { continue };
            if told.run() != *run {
                continue;
            }
            let Some(on) = self.open.as_mut().and_then(|open| open.beds.get_mut(*bed)) else { continue };
            match told {
                Told::Found { layout, .. } => {
                    on.best = Some((job.clone(), layout));
                    on.exported = false;
                }
                Told::Ended { outcome, .. } => {
                    on.search = match outcome {
                        Ok(ended) => Search::Ended(ended),
                        Err(why) => Search::Failed(why),
                    };
                    self.running = None;
                }
            }
        }
    }

    fn field_event(&mut self, event: &UiEvent) -> bool {
        let Some(open) = self.open.as_mut() else { return false };
        let opts = screens::distance_opts();
        numeric_input::apply_event(&mut open.spacing, &mut self.selection, screens::SPACING, &opts, event) || numeric_input::apply_event(&mut open.margin, &mut self.selection, screens::MARGIN, &opts, event)
    }
}

impl App for PpApp {
    fn before_build(&mut self) {
        for incoming in self.inbox.drain() {
            let Incoming::File { name, bytes } = incoming;
            self.reading = false;
            match bytes {
                Ok(bytes) => self.open_project(name, bytes),
                Err(why) => self.error = Some(format!("{name} could not be read: {why}.")),
            }
        }
        self.hear();
    }

    fn build(&self, cx: &BuildCx) -> El {
        screens::screen(self, cx)
    }

    fn on_event(&mut self, event: UiEvent, _cx: &EventCx) {
        if event.kind == UiEventKind::SelectionChanged {
            if let Some(selection) = event.selection.clone() {
                self.selection = selection;
            }
            return;
        }
        match event.kind {
            UiEventKind::FileHovered => {
                self.hovering = true;
                return;
            }
            UiEventKind::FileHoverCancelled => {
                self.hovering = false;
                return;
            }
            UiEventKind::FileDropped => self.hovering = false,
            _ => {}
        }
        // A project handed over: dropped anywhere, or browsed for.
        if let Some(picked) = Picked::of(&event) {
            self.reading = true;
            self.error = None;
            self.reads.push(picked);
            return;
        }
        if event.kind == UiEventKind::FileDropped
            && let Some(path) = event.path.clone()
        {
            // A window of its own is handed the file's path.
            self.open_path(&path);
            return;
        }
        let Some(key) = event.route().map(str::to_owned) else { return };
        if self.leaving.is_some() {
            if event.is_click_or_activate(screens::DISCARD) {
                if let Some(handed) = self.leaving.take() {
                    self.open_now(handed);
                }
            } else if event.is_click_or_activate(screens::STAY) || event.is_hotkey(screens::STAY) || event.is_click_or_activate(screens::LEAVE_DISMISS) {
                self.leaving = None;
            }
            return;
        }
        if self.field_event(&event) {
            return;
        }
        if let Some(bed) = self.bed()
            && let Some(open) = self.open.as_ref()
        {
            let scene = open.scene(bed);
            if self.canvas.on_event(&event, |p| canvas::hit(&scene, p)) {
                return;
            }
        }
        let click = event.is_click_or_activate(&key) || event.is_hotkey(&key);
        if !click {
            return;
        }
        if let Some(number) = key.strip_prefix(screens::BEDS_TAB) {
            if let Some(route) = number.parse::<usize>().ok().and_then(|number| number.checked_sub(1)).map(Route::Bed)
                && route != *self.route()
            {
                self.canvas.reset();
                self.history.push(route);
            }
        } else if let Some(turns) = key.strip_prefix(screens::TURNS_TAB) {
            if let Some(open) = self.open.as_mut() {
                open.turns = match turns {
                    "quarter" => Turns::Quarter,
                    "none" => Turns::AsPlaced,
                    _ => Turns::Any,
                };
            }
        } else {
            match key.as_str() {
                screens::BROWSE => self.browses.push(screens::BROWSE.into()),
                screens::FILL => {
                    if let Some(bed) = self.bed() {
                        self.fill(bed);
                    }
                }
                screens::STOP => self.stop(),
                screens::EXPORT => self.export(),
                _ => {}
            }
        }
    }

    fn on_wheel_event(&mut self, event: UiEvent, _cx: &EventCx) -> bool {
        self.bed().is_some() && self.leaving.is_none() && self.canvas.on_wheel(&event)
    }

    fn hotkeys(&self) -> Vec<(KeyChord, String)> {
        if self.leaving.is_some() {
            return vec![(KeyChord::named(LogicalKey::Named(NamedKey::Escape)), screens::STAY.into())];
        }
        if self.bed().is_none() || self.typing() {
            return Vec::new();
        }
        canvas::hotkeys()
    }

    fn selection(&self) -> Selection {
        self.selection.clone()
    }

    fn theme(&self) -> Theme {
        theme::theme(self.dark)
    }
}

impl Hosted for PpApp {
    fn color_scheme(&mut self, scheme: Option<ColorScheme>) {
        self.dark = scheme == Some(ColorScheme::Dark);
    }

    fn after_build(&mut self) -> Option<std::time::Duration> {
        // While a search runs, the time it has taken is shown.
        self.running.is_some().then(|| std::time::Duration::from_millis(500))
    }

    fn take_locations(&mut self) -> Vec<Location> {
        self.history.take_locations()
    }

    /// The browser is at an entry: the page loaded there, or its Back and
    /// Forward. A place the app cannot be at (a bed, with no project open
    /// or of a project that has fewer) opens what it can.
    fn navigate(&mut self, to: Navigate) {
        let Navigate::To { path, entry } = to;
        let beds = self.open.as_ref().map_or(0, |open| open.beds.len());
        let route = match route::parse(&path) {
            Some(Route::Bed(bed)) if bed < beds => Route::Bed(bed),
            _ if beds > 0 => Route::Bed(0),
            _ => Route::Start,
        };
        if route != *self.route() {
            self.canvas.reset();
        }
        self.history.arrive(entry, route.clone());
        // The address is made to say where the app is.
        if route::path(&route) != path {
            self.history.replace(route);
        }
    }

    fn stale_layout(&self, ui: &damascene_core::UiState) -> bool {
        self.bed().is_some() && self.canvas.stale(ui.rect_of_key(canvas::CANVAS))
    }

    fn title(&self) -> String {
        match (&self.open, self.bed()) {
            (Some(open), Some(bed)) => format!("Bed {} · {} · Print Packer", bed + 1, open.name),
            _ => "Print Packer".into(),
        }
    }

    fn unsaved(&self) -> bool {
        self.open.as_ref().is_some_and(Open::unsaved)
    }

    fn take_browses(&mut self) -> Vec<String> {
        std::mem::take(&mut self.browses)
    }

    fn take_downloads(&mut self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut self.downloads)
    }

    fn take_reads(&mut self) -> Vec<(u64, Box<dyn FnOnce(Result<Vec<u8>, String>)>)> {
        std::mem::take(&mut self.reads)
            .into_iter()
            .map(|picked| {
                let inbox = self.inbox.clone();
                let read: Box<dyn FnOnce(Result<Vec<u8>, String>)> = Box::new(move |bytes| inbox.push(Incoming::File { name: picked.name, bytes }));
                (picked.id, read)
            })
            .collect()
    }
}

impl PpApp {
    pub fn inbox(&self) -> &Mailbox<Incoming> {
        &self.inbox
    }
}
