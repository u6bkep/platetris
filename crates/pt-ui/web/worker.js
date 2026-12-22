// The search's worker (docs/design.md section 8): loads the page's own
// wasm, says it is ready, and runs the search it is then sent
// (src/host/worker.rs). `cargo run -p xtask -- dist` fills in the names.
import init, { run_in_worker } from "./{{JS}}";

await init({ module_or_path: new URL("./{{WASM}}", import.meta.url) });
self.onmessage = (event) => run_in_worker(event.data);
self.postMessage("ready");
