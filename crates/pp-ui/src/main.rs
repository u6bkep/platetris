//! Print Packer in a window of its own: `print-packer-ui [project.3mf]`.
//! A project is opened by naming it here or dropping it on the window, and
//! what Export gives is saved beside it.

#[cfg(not(target_arch = "wasm32"))]
mod window {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use damascene_core::prelude::*;
    use damascene_winit_wgpu::{HostConfig, Wakeup};
    use pp_ui::PpApp;
    use pp_ui::host::{Hosted, Mailbox};
    use pp_ui::search::Threaded;

    /// The app, with what a browser's host would do for it done here.
    struct Windowed {
        app: PpApp,
        /// Where what is exported is saved: beside the project last
        /// opened by its path.
        folder: PathBuf,
    }

    impl App for Windowed {
        fn before_build(&mut self) {
            if !self.app.take_browses().is_empty() {
                self.app.error = Some("Drop a project on the window, or name it when starting print-packer-ui.".into());
            }
            for (name, bytes) in self.app.take_downloads() {
                let path = self.folder.join(&name);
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
            // A project dropped on the window: what it gives is saved
            // beside it.
            if event.kind == UiEventKind::FileDropped
                && let Some(folder) = event.path.as_ref().and_then(|path| path.parent())
            {
                self.folder = folder.to_owned();
            }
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

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        // The search's thread wakes the window when it has something to
        // show: the window gives the means once it is up.
        let wakeup: Arc<Mutex<Option<Wakeup>>> = Arc::default();
        let search = Threaded::new({
            let wakeup = wakeup.clone();
            move || {
                if let Some(wakeup) = wakeup.lock().ok().as_deref().and_then(Option::as_ref) {
                    wakeup.wake();
                }
            }
        });
        let mut windowed = Windowed { app: PpApp::new(Box::new(search), Mailbox::new()), folder: std::env::current_dir().unwrap_or_default() };
        if let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            match std::fs::read(&path) {
                Ok(bytes) => {
                    windowed.app.open_project(name, bytes);
                    if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
                        windowed.folder = folder.to_owned();
                    }
                }
                Err(why) => windowed.app.error = Some(format!("{} could not be read: {why}.", path.display())),
            }
        }
        let config = HostConfig::default()
            .with_app_id("print-packer")
            // While a search runs the time it has taken is shown.
            .with_redraw_interval(Duration::from_millis(500))
            .with_external_wakeup(move |given| {
                if let Ok(mut wakeup) = wakeup.lock() {
                    *wakeup = Some(given);
                }
            });
        damascene_winit_wgpu::run_with_config("Print Packer", Rect::new(0.0, 0.0, 1280.0, 800.0), windowed, config)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    window::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
