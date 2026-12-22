//! What cargo alone does not build.
//!
//! - `cargo run -p xtask -- dist`: the app as static files, in `dist/`.
//! - `cargo run -p xtask -- web`: `pp-web`, the search alone, with the
//!   JavaScript that loads it, in `target/web`, for timing under Node.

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

/// A short name for some bytes: a new build's files are never taken from
/// a cache of the last one's.
fn hash(bytes: &[u8]) -> String {
    // FNV-1a, 64 bits: a name, not a seal.
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// `cargo run -p xtask -- dist`: the page, its script, the search worker's
/// script and the wasm, in `dist/`, to be served as static files from any
/// folder of any server (`docs/design.md` section 3).
fn dist() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is in the workspace");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let built = Command::new(cargo).current_dir(root).args(["build", "--release", "--target", "wasm32-unknown-unknown", "-p", "pp-ui", "--lib"]).status().map_err(|e| format!("cargo could not be run: {e}"))?;
    if !built.success() {
        return Err("pp-ui did not build".into());
    }
    let made = root.join("target/pp-ui-bindgen");
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();
    bindgen.input_path(root.join("target/wasm32-unknown-unknown/release/pp_ui.wasm")).web(true).map_err(|e| format!("{e:#}"))?.typescript(false).out_name("pp_ui");
    bindgen.generate(&made).map_err(|e| format!("the JavaScript could not be made: {e:#}"))?;

    let read = |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let text = |path: &Path| std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    let (js, wasm) = (read(&made.join("pp_ui.js"))?, read(&made.join("pp_ui_bg.wasm"))?);
    let (js_name, wasm_name) = (format!("pp_ui-{}.js", hash(&js)), format!("pp_ui-{}.wasm", hash(&wasm)));
    let web = root.join("crates/pp-ui/web");
    let worker = text(&web.join("worker.js"))?.replace("{{JS}}", &js_name).replace("{{WASM}}", &wasm_name);
    let worker_name = format!("worker-{}.js", hash(worker.as_bytes()));
    let index = text(&web.join("index.html"))?;
    for hole in ["{{JS}}", "{{WASM}}", "{{WASM_SIZE}}", "{{WORKER}}"] {
        if !index.contains(hole) {
            return Err(format!("index.html lacks {hole}"));
        }
    }
    let index = index.replace("{{JS}}", &format!("./{js_name}")).replace("{{WASM_SIZE}}", &wasm.len().to_string()).replace("{{WASM}}", &format!("./{wasm_name}")).replace("{{WORKER}}", &format!("./{worker_name}"));

    let out = root.join("dist");
    // Only this build's files are there.
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for (name, bytes) in [("index.html", index.as_bytes()), (js_name.as_str(), js.as_slice()), (wasm_name.as_str(), wasm.as_slice()), (worker_name.as_str(), worker.as_bytes())] {
        std::fs::write(out.join(name), bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    println!("built into {}: the wasm is {:.1} MB", out.display(), wasm.len() as f64 / 1e6);
    Ok(())
}

fn main() -> ExitCode {
    let result = match std::env::args().nth(1).as_deref() {
        Some("web") => web(),
        Some("dist") => dist(),
        _ => Err("usage: cargo run -p xtask -- web | dist".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
