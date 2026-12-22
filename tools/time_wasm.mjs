// Times the search as a browser would run it, under Node:
//
//   cargo run -p xtask -- web
//   node tools/time_wasm.mjs project.3mf [bed, from 1] [tries] [seconds] [seed]
//
// Says when each count of sets was reached.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const web = new URL("../target/web/", import.meta.url);
const { default: init, fill_bed } = await import(new URL("pt_web.js", web));
await init({ module_or_path: readFileSync(fileURLToPath(new URL("pt_web_bg.wasm", web))) });

const [file, bed = "1", tries = "3", seconds = "0", seed = "0"] = process.argv.slice(2);
if (!file) {
  console.error("usage: node tools/time_wasm.mjs project.3mf [bed] [tries] [seconds] [seed]");
  process.exit(2);
}
const project = readFileSync(file);
const started = performance.now();
const reached = [];
const said = fill_bed(project, Number(bed) - 1, Number(tries), Number(seconds), Number(seed), (sets) => {
  reached.push(`${sets} at ${((performance.now() - started) / 1000).toFixed(2)} s`);
});
const shown = reached.filter((_, i) => i >= reached.length - 4 || Number.isInteger(Math.log2(i + 1)));
console.log(`bed ${bed}: ${shown.join(", ")}`);
console.log(`  ${said}, after ${((performance.now() - started) / 1000).toFixed(1)} s`);
