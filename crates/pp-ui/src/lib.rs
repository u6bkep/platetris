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
