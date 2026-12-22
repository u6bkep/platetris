//! Print Packer in a window of its own: `print-packer-ui [project.3mf]`.
//! A project is opened by naming it here, with Browse…, or by dropping it
//! on the window, and what Export gives is saved beside it.

#[cfg(not(target_arch = "wasm32"))]
mod window;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    window::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
