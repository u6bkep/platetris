//! The window: damascene's own native host, and what it leaves to the app
//! (`docs/design.md` section 8). The file chooser is the desktop's
//! (`rfd`). On Linux two things are asked of the desktop here, each on a
//! thread of its own: files dragged over a Wayland window ([`drops`]) and
//! the colour scheme ([`scheme`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use damascene_core::ColorScheme;
use damascene_core::prelude::*;
use damascene_winit_wgpu::{HostConfig, Wakeup};
use pp_ui::PpApp;
use pp_ui::host::{Hosted, Mailbox};
use pp_ui::search::Threaded;
use winit::event_loop::EventLoop;

#[cfg(target_os = "linux")]
mod drops;
#[cfg(target_os = "linux")]
mod scheme;

/// What the desktop says to the window from outside a frame.
pub enum Said {
    /// Files are dragged over the window, or no longer.
    Hovering(bool),
    /// A file was dropped on it.
    Dropped(PathBuf),
    /// The file chooser closed: with a file, or with none.
    Chosen(Option<PathBuf>),
    /// The desktop's colour scheme, when it has one.
    Scheme(Option<ColorScheme>),
}

/// Where threads leave what they have to say for the next frame, and wake
/// the window for it.
#[derive(Clone, Default)]
pub struct Desk {
    said: Arc<Mutex<Vec<Said>>>,
    /// Given by the window once it is up.
    wakeup: Arc<Mutex<Option<Wakeup>>>,
}

impl Desk {
    pub fn say(&self, said: Said) {
        if let Ok(mut all) = self.said.lock() {
            all.push(said);
        }
        self.wake();
    }

    fn wake(&self) {
        if let Some(wakeup) = self.wakeup.lock().ok().as_deref().and_then(Option::as_ref) {
            wakeup.wake();
        }
    }

    fn take(&self) -> Vec<Said> {
        self.said.lock().map(|mut all| std::mem::take(&mut *all)).unwrap_or_default()
    }
}

/// The app, with what a browser's host would do for it done here.
struct Windowed {
    app: PpApp,
    desk: Desk,
    /// The file chooser is open.
    choosing: bool,
}

impl Windowed {
    /// Where what is exported is saved, and where Browse… starts: beside
    /// the project that is open.
    fn folder(&self) -> PathBuf {
        self.app.open.as_ref().and_then(|open| open.folder.clone()).or_else(|| std::env::current_dir().ok()).unwrap_or_default()
    }

    /// Opens the desktop's file chooser, beside the window: what is chosen
    /// comes back as [`Said::Chosen`]. One at a time.
    fn browse(&mut self) {
        if std::mem::replace(&mut self.choosing, true) {
            return;
        }
        // Made on this thread, which macOS asks for, and waited for on
        // another, as the window goes on drawing.
        let chosen = rfd::AsyncFileDialog::new().set_title("Open a project").add_filter("3MF projects", &["3mf", "3MF"]).set_directory(self.folder()).pick_file();
        let desk = self.desk.clone();
        std::thread::spawn(move || desk.say(Said::Chosen(pollster::block_on(chosen).map(|file| file.path().to_owned()))));
    }

    fn hear(&mut self) {
        for said in self.desk.take() {
            match said {
                Said::Hovering(hovering) => self.app.hovering = hovering,
                Said::Dropped(path) => {
                    self.app.hovering = false;
                    self.app.open_path(&path);
                }
                Said::Chosen(path) => {
                    self.choosing = false;
                    if let Some(path) = path {
                        self.app.open_path(&path);
                    }
                }
                Said::Scheme(scheme) => self.app.color_scheme(scheme),
            }
        }
    }
}

impl App for Windowed {
    fn before_build(&mut self) {
        self.hear();
        if !self.app.take_browses().is_empty() {
            self.browse();
        }
        for (name, bytes) in self.app.take_downloads() {
            let path = self.folder().join(&name);
            self.app.error = std::fs::write(&path, bytes).err().map(|why| format!("{} could not be saved: {why}.", path.display()));
            if self.app.error.is_none() {
                eprintln!("saved {}", path.display());
            }
        }
        self.app.before_build();
    }

    fn build(&self, cx: &BuildCx) -> El {
        self.app.build(cx)
    }

    fn on_event(&mut self, event: UiEvent, cx: &EventCx) {
        self.app.on_event(event, cx);
    }

    fn on_wheel_event(&mut self, event: UiEvent, cx: &EventCx) -> bool {
        self.app.on_wheel_event(event, cx)
    }

    fn hotkeys(&self) -> Vec<(KeyChord, String)> {
        self.app.hotkeys()
    }

    fn selection(&self) -> Selection {
        self.app.selection()
    }

    fn theme(&self) -> Theme {
        self.app.theme()
    }
}

/// Errors that crates only log (the file chooser's, the GPU's) go to
/// stderr.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Error
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{}: {}", record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(log::LevelFilter::Error);
    }
    let desk = Desk::default();
    // The search's thread wakes the window when it has something to show.
    let search = Threaded::new({
        let desk = desk.clone();
        move || desk.wake()
    });
    let mut windowed = Windowed { app: PpApp::new(Box::new(search), Mailbox::new()), desk: desk.clone(), choosing: false };
    if let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) {
        windowed.app.open_path(&path);
    }
    let event_loop = EventLoop::new()?;
    #[cfg(target_os = "linux")]
    {
        windowed.app.color_scheme(scheme::follow(desk.clone()));
        drops::listen(event_loop.owned_display_handle(), desk.clone());
    }
    let config = HostConfig::default()
        .with_app_id("print-packer")
        // While a search runs the time it has taken is shown.
        .with_redraw_interval(Duration::from_millis(500))
        .with_external_wakeup(move |given| {
            if let Ok(mut wakeup) = desk.wakeup.lock() {
                *wakeup = Some(given);
            }
        });
    damascene_winit_wgpu::run_on_event_loop(event_loop, "Print Packer", Rect::new(0.0, 0.0, 1280.0, 800.0), windowed, config)
}
