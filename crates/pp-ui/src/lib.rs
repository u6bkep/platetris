//! Print Packer's window (`docs/design.md` section 8): a damascene app,
//! in a browser page or a window of its own.

pub mod app;
pub mod canvas;
pub mod files;
pub mod host;
pub mod nav;
pub mod pool;
pub mod route;
pub mod screens;
pub mod search;
pub mod theme;

pub use app::PpApp;

/// The browser build's allocator: freed blocks kept by size and handed
/// out again (`pool`), over the standard one.
#[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
#[global_allocator]
// SAFETY: wasm without atomics has one thread.
static ALLOCATOR: pool::Pool<std::alloc::System> = unsafe { pool::Pool::new(std::alloc::System, true) };

/// The id of the page's canvas, which also says where the worker's script
/// is (`web/index.html`).
#[cfg(target_arch = "wasm32")]
const CANVAS: &str = "pp_ui";

/// The wasm's start. In the page: the app on the page's canvas, at the
/// place its address names. In a worker, which loads the same wasm to
/// search with, nothing: the worker's script calls `run_in_worker`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    use damascene_core::prelude::Rect;

    let Some(document) = web_sys::window().and_then(|window| window.document()) else { return };
    let script = document.get_element_by_id(CANVAS).and_then(|canvas| canvas.get_attribute("data-worker")).unwrap_or_else(|| "worker.js".into());
    let (search, wake) = host::worker::Worked::new(script);
    let inbox = host::Mailbox::new();
    let app = PpApp::new(Box::new(search), inbox.clone());
    let config = host::WebHostConfig::new(Rect::new(0.0, 0.0, 1280.0, 800.0)).with_canvas_id(CANVAS);
    let handle = host::start_with_config(config, app);
    *wake.borrow_mut() = Some(handle.clone());
    inbox.set_handle(handle);
}
