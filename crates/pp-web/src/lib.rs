//! The search alone, built for `wasm32-unknown-unknown` and called from
//! JavaScript, to time it as a browser would run it (`docs/design.md`
//! section 6, "In the browser"). There are no threads there, so the
//! engine's three workers take their turns one after another. The app's
//! own page runs the search from `pp-ui`'s wasm, in a worker; this is the
//! same search without the app.
//!
//! `cargo run -p xtask -- web` builds it into `target/web`, and
//! `tools/time_wasm.mjs` times it under Node.

use std::time::Duration;

use pp_nest::{Layout, Request, Turns, Watch, job, nest, offered};
use pp_shadow::Options;
use wasm_bindgen::prelude::*;

/// Tells JavaScript of each layout as it is found.
struct Told<'a> {
    found: &'a js_sys::Function,
}

impl Watch for Told<'_> {
    fn found(&mut self, layout: &Layout) {
        // What the function makes of it is its own affair.
        let _ = self.found.call1(&JsValue::NULL, &JsValue::from(layout.sets as u32));
    }
}

/// Fills one bed of a project, given as a 3MF's bytes, with the spacing
/// and margin the project's settings offer and parts turned to any angle.
/// `found` is called with the count of sets each time a larger layout is
/// found. `seconds` is the time allowed, or none if it is not above
/// nothing. Returns a line saying how it went.
#[wasm_bindgen]
pub fn fill_bed(project: &[u8], bed: u32, tries: u32, seconds: f64, seed: u32, found: &js_sys::Function) -> Result<String, JsError> {
    let project = pp_3mf::read(project).map_err(|e| JsError::new(&e.to_string()))?;
    let offer = offered(&project.settings);
    let job = job(&project, bed as usize, offer.spacing_mm, offer.margin_mm, Turns::Any, &Options { tolerance_mm: 0.05 }).map_err(|e| JsError::new(&e.to_string()))?;
    let time = (seconds > 0.0).then(|| Duration::try_from_secs_f64(seconds).ok()).flatten();
    let request = Request { seed: u64::from(seed), tries: tries as usize, time, ..job.request };
    let outcome = nest(&request, &mut Told { found }).map_err(|e| JsError::new(&e.to_string()))?;
    Ok(format!("{} sets, {} copies, ended {:?}", outcome.layout.sets, outcome.layout.placed.len(), outcome.ended))
}
