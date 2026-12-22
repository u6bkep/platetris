//! `cargo run -p xtask -- web`: builds `pp-web` for the browser and
//! writes it, with the JavaScript that loads it, to `target/web`.

use std::path::Path;
use std::process::{Command, ExitCode};

fn web() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is in the workspace");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let built = Command::new(cargo)
        .current_dir(root)
        .args(["build", "--release", "--target", "wasm32-unknown-unknown", "-p", "pp-web"])
        .status()
        .map_err(|e| format!("cargo could not be run: {e}"))?;
    if !built.success() {
        return Err("pp-web did not build".into());
    }
    let out = root.join("target/web");
    // An ES module, which a page, a worker and Node can each load.
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();
    bindgen.input_path(root.join("target/wasm32-unknown-unknown/release/pp_web.wasm")).web(true).map_err(|e| format!("{e:#}"))?.typescript(false);
    bindgen.generate(&out).map_err(|e| format!("the JavaScript could not be made: {e:#}"))?;
    println!("built into {}", out.display());
    Ok(())
}

fn main() -> ExitCode {
    let result = match std::env::args().nth(1).as_deref() {
        Some("web") => web(),
        _ => Err("usage: cargo run -p xtask -- web".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
