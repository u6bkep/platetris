//! What cargo alone does not build.
//!
//! - `cargo run -p xtask -- dist`: the app as static files, in `dist/`.
//! - `cargo run -p xtask -- web`: `pt-web`, the search alone, with the
//!   JavaScript that loads it, in `target/web`, for timing under Node.

use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode};

/// The workspace's folder.
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is in the workspace")
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Builds `package`'s wasm, optimised, and the JavaScript that loads it (an
/// ES module, which a page, a worker and Node can each load), into `out`:
/// `{name}.js` and `{name}_bg.wasm`.
fn built(package: &str, out: &Path) -> Result<(), String> {
    let name = package.replace('-', "_");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root())
        .args(["build", "--release", "--target", "wasm32-unknown-unknown", "-p", package, "--lib"])
        .status()
        .map_err(|e| format!("cargo could not be run: {e}"))?;
    if !status.success() {
        return Err(format!("{package} did not build"));
    }
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();
    bindgen.input_path(root().join(format!("target/wasm32-unknown-unknown/release/{name}.wasm"))).web(true).map_err(|e| format!("{e:#}"))?.typescript(false).out_name(&name);
    bindgen.generate(out).map_err(|e| format!("the JavaScript could not be made: {e:#}"))?;
    // Binaryen's `-O3`, which also drops the functions' names.
    let (wasm, optimised) = (out.join(format!("{name}_bg.wasm")), out.join(format!("{name}_opt.wasm")));
    let before = read(&wasm)?.len();
    wasm_opt::OptimizationOptions::new_opt_level_3().run(&wasm, &optimised).map_err(|e| format!("wasm-opt: {e:#}"))?;
    std::fs::rename(&optimised, &wasm).map_err(|e| format!("{}: {e}", wasm.display()))?;
    println!("{package}: {:.1} MB of wasm, {:.1} MB after wasm-opt", before as f64 / 1e6, read(&wasm)?.len() as f64 / 1e6);
    Ok(())
}

fn web() -> Result<(), String> {
    let out = root().join("target/web");
    built("pt-web", &out)?;
    println!("built into {}", out.display());
    Ok(())
}

/// `bytes` compressed with brotli as small as it goes, with the largest
/// window every browser reads.
fn brotli(bytes: &[u8]) -> Vec<u8> {
    let params = brotli::enc::BrotliEncoderParams { quality: 11, lgwin: 24, size_hint: bytes.len(), ..Default::default() };
    let mut out = Vec::new();
    brotli::BrotliCompress(&mut &bytes[..], &mut out, &params).expect("brotli into memory");
    out
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    out.write_all(bytes).expect("gzip into memory");
    out.finish().expect("gzip into memory")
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
///
/// Beside the script and the wasm lie the same compressed, `.br` and `.gz`,
/// for a server that sends those to a browser that takes them: Caddy's
/// `file_server { precompressed br gzip }`, nginx's `brotli_static on` and
/// `gzip_static on`. (Browsers ask for brotli only over HTTPS and from
/// localhost.) Any other server sends the files as they are.
fn dist() -> Result<(), String> {
    let made = root().join("target/pt-ui-bindgen");
    built("pt-ui", &made)?;
    let (js, wasm) = (read(&made.join("pt_ui.js"))?, read(&made.join("pt_ui_bg.wasm"))?);
    let (js_name, wasm_name) = (format!("pt_ui-{}.js", hash(&js)), format!("pt_ui-{}.wasm", hash(&wasm)));
    let web = root().join("crates/pt-ui/web");
    let worker = text(&web.join("worker.js"))?.replace("{{JS}}", &js_name).replace("{{WASM}}", &wasm_name);
    let worker_name = format!("worker-{}.js", hash(worker.as_bytes()));
    let index = text(&web.join("index.html"))?;
    for hole in ["{{JS}}", "{{WASM}}", "{{WASM_SIZE}}", "{{WORKER}}"] {
        if !index.contains(hole) {
            return Err(format!("index.html lacks {hole}"));
        }
    }
    let index = index.replace("{{JS}}", &format!("./{js_name}")).replace("{{WASM_SIZE}}", &wasm.len().to_string()).replace("{{WASM}}", &format!("./{wasm_name}")).replace("{{WORKER}}", &format!("./{worker_name}"));

    // Brotli takes its time over the wasm: the four at once.
    let [js_br, js_gz, wasm_br, wasm_gz] = std::thread::scope(|scope| {
        [scope.spawn(|| brotli(&js)), scope.spawn(|| gzip(&js)), scope.spawn(|| brotli(&wasm)), scope.spawn(|| gzip(&wasm))].map(|made| made.join().expect("compressed"))
    });

    let out = root().join("dist");
    // Only this build's files are there.
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let files: [(String, &[u8]); 8] = [
        ("index.html".into(), index.as_bytes()),
        (worker_name, worker.as_bytes()),
        (format!("{js_name}.br"), &js_br),
        (format!("{js_name}.gz"), &js_gz),
        (js_name, &js),
        (format!("{wasm_name}.br"), &wasm_br),
        (format!("{wasm_name}.gz"), &wasm_gz),
        (wasm_name, &wasm),
    ];
    for (name, bytes) in files {
        std::fs::write(out.join(&name), bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    let mb = |bytes: &[u8]| bytes.len() as f64 / 1e6;
    println!("built into {}: the wasm is {:.1} MB, {:.1} MB with brotli, {:.1} MB with gzip", out.display(), mb(&wasm), mb(&wasm_br), mb(&wasm_gz));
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
