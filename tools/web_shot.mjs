// Copied from fabric-cutting (tools/web_shot.mjs at ba38392), which had it
// from scan-to-cushion's pipeline_ui, for
// pp-ui's page: the canvas is `pp_ui`, and `#status` holds the failure.
//
// A shot of the browser build in headless Chrome: loads a page, waits until
// the app has drawn some frames (the canvas's `data-frames`, set by
// src/host/web.rs), runs the given steps, saves a PNG and prints the page's
// console.
//
//   node tools/web_shot.mjs <url> <out.png> [--frames N] [--size WxH]
//        [--dpr D] [--timeout S] [--gpu MODE] [--page-may-fail]
//        [--platform NAME] [--chrome PATH] [--downloads DIR]
//        [--throttle MBPS] [--throttle-up MBPS] [--files PATH,...]
//        [--init JS] [--scheme light|dark] [--do STEP]...
//   node tools/web_shot.mjs --probe [--gpu MODE] [--chrome PATH]
//
// No window opens (headless), and Chrome runs on a profile of its own in a
// temporary folder, never the user's. Chrome and that folder go however the
// run ends: done, failed, a throw in this script, or Ctrl+C.
//
// --gpu MODE is what Chrome draws with (the app takes WebGPU when an
// adapter comes back, else WebGL2):
//   webgl2       the default: WebGL2 on the machine's GPU, through ANGLE on
//                OpenGL (`--use-angle=gl`), with no WebGPU adapter. This is
//                what stock Chrome on Linux gives on most GPUs (an AMD card
//                draws with `ANGLE (AMD, …, OpenGL ES 3.2)`); headless
//                Chrome's own default is SwiftShader.
//   swiftshader  WebGL2 on the CPU (SwiftShader), which every machine has.
//   webgpu       WebGPU on Vulkan (`--enable-unsafe-webgpu
//                --enable-features=Vulkan,WebGPU --use-angle=vulkan
//                --ignore-gpu-blocklist`): a configuration no default Linux
//                Chrome has.
//   none         no WebGL and no WebGPU, so the page's GPU setup fails.
// Before the page loads, a blank page asks Chrome what it offers, and the
// log's first lines name the configuration: the mode, Chrome's version and
// flags, the WebGL2 renderer and the WebGPU adapter (`[config] ...`). Every
// PNG written carries the same in a text chunk (`web-shot-config`). --probe
// prints those lines and exits: 0 when the mode draws on a GPU (its WebGL2
// or WebGPU is not SwiftShader or llvmpipe), 1 when it does not.
//
// The page's workers (the app's threads) are watched as the page is:
// their console is printed tagged `[worker NAME]`, and a panic or an
// uncaught exception in one fails the page as one on the page would.
//
// --init JS runs in the page before any of its own scripts, on every load
// (a PerformanceObserver for long tasks, say, read later with `eval`).
//
// Exit status 0 means the frames were drawn, every step ran, and the page
// did not fail. The page fails on an uncaught exception, a panic, or its
// own failure message (`#status[data-state=failed]`: the GPU could not
// start, the app stopped); the run stops waiting at once, saves the shot
// and exits 1. --page-may-fail lets the steps go on and the run pass after
// such a failure, to shoot the failure message or drive a failed page
// (with --gpu none --frames 0). --timeout (default 120 s) bounds only a page
// that is slow.
//
// Steps run in order after the first frames, one per --do. Points are CSS
// pixels from the page's top left.
//   click X,Y [right|middle] [shift|ctrl|alt]...   press and release
//   move X,Y                                       move the pointer
//   drag X1,Y1 X2,Y2 [right|middle]                press, move in steps, release
//   wheel X,Y DY [DX]                              scroll (DY > 0 scrolls down)
//   key CHORD                                      e.g. ctrl+s, meta+z, Escape, shift+a
//   type TEXT                                      key presses for each character
//   clip TEXT                                      put TEXT on the clipboard
//   wait MS
//   frames N                                       until N more frames are drawn (30 s at most)
//   settle MS                                      until no frame has been drawn for MS ms
//                                                  (the app draws only on a change: a
//                                                  move's answer, a picture decoded)
//   waitfor [@MS] JS                               until the expression is truthy
//                                                  (for MS ms at most when given,
//                                                  else until --timeout)
//   eval JS                                        print the expression's value
//   shot FILE                                      a screenshot now
//   resize WxH                                     the page's size
//   scheme light|dark                              the desktop's colour scheme changes
//   hover X,Y PATH                                 drag a file from outside over the page
//   unhover                                        and off it again
//   drop X,Y PATH                                  drag a file from outside and drop it
//   reload                                         location.reload(), as a user would
//
// --platform NAME is the `navigator.platform` the page sees (MacIntel, to
// try the keys on a Mac). --downloads DIR lets the page download into DIR
// and prints each finished download. --throttle MBPS limits the page's
// downloads to that many megabytes a second (to see the loading state), and
// --throttle-up MBPS its uploads (to see an upload's progress). --files
// answers every file picker the page opens (an <input type=file> clicked)
// with these files, as PIPELINE_UI_OPEN_ANSWER does for the desktop's
// shots: all of them for a picker of several, the first for one of one.
// A dialog (beforeunload's "leave site?") is printed and accepted.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, readlinkSync, writeFileSync, existsSync, rmSync, rmdirSync, mkdirSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { crc32 } from "node:zlib";
import { basename, dirname, join, resolve } from "node:path";

const args = process.argv.slice(2);
const flag = (name, fallback) => {
    const i = args.indexOf(name);
    if (i < 0) return fallback;
    const v = args[i + 1];
    args.splice(i, 2);
    return v;
};
const flags = (name) => {
    const out = [];
    for (let i = args.indexOf(name); i >= 0; i = args.indexOf(name)) {
        out.push(args[i + 1]);
        args.splice(i, 2);
    }
    return out;
};
const has = (name) => {
    const i = args.indexOf(name);
    if (i < 0) return false;
    args.splice(i, 1);
    return true;
};
const frames = Number(flag("--frames", "2"));
let [w, h] = flag("--size", "1600x1000").split("x").map(Number);
// The device pixel ratio is Chrome's own (--force-device-scale-factor), not
// DevTools' emulated one, which the canvas's ResizeObserver does not see
// (its device-pixel box stays at CSS pixels).
const dpr = Number(flag("--dpr", "1"));
const timeout = Number(flag("--timeout", "120")) * 1000;
const GPU_ARGS = {
    webgl2: ["--use-angle=gl"],
    swiftshader: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
    webgpu: ["--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU", "--use-angle=vulkan", "--ignore-gpu-blocklist"],
    none: ["--disable-gpu", "--disable-webgl", "--disable-3d-apis", "--disable-features=WebGPU"],
};
const gpu = flag("--gpu", "webgl2");
const probeOnly = has("--probe");
const mayFail = has("--page-may-fail");
const platform = flag("--platform", null);
const chrome = flag("--chrome", "/usr/bin/google-chrome-stable");
const downloads = flag("--downloads", null);
const throttle = Number(flag("--throttle", "0"));
const throttleUp = Number(flag("--throttle-up", "0"));
const files = flag("--files", null)?.split(",").filter(Boolean).map((f) => resolve(f));
const init = flag("--init", null);
const scheme = flag("--scheme", null);
const steps = flags("--do");
const [url, out] = args;
const unknown = args.filter((a) => a.startsWith("--"));
if ((!probeOnly && (!url || !out)) || unknown.length || !GPU_ARGS[gpu]) {
    if (unknown.length) console.error(`unknown flag: ${unknown.join(" ")}`);
    if (!GPU_ARGS[gpu]) console.error(`--gpu is one of ${Object.keys(GPU_ARGS).join(", ")}, not ${gpu}`);
    console.error("usage: node tools/web_shot.mjs <url> <out.png> [--frames N] [--size WxH] [--dpr D] [--timeout S] [--gpu webgl2|swiftshader|webgpu|none] [--page-may-fail] [--platform NAME] [--chrome PATH] [--downloads DIR] [--throttle MBPS] [--throttle-up MBPS] [--files PATH,...] [--init JS] [--do STEP]...");
    console.error("       node tools/web_shot.mjs --probe [--gpu MODE] [--chrome PATH]");
    process.exit(2);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const started = Date.now();
const logs = [];
const flushLogs = () => {
    for (const line of logs.splice(0)) console.log(line);
};

// Chrome, and the folders it leaves: the profile; the folder of its
// single-instance socket, which it makes in TMPDIR (a profile path is too
// long for a socket) and links from the profile; and the folder its
// component updater fetches into, which it makes there too: only when it
// is new since this run started and empty, since another Chrome using the
// same TMPDIR may own it. One that a fetch at shutdown left a file in
// stays.
const temp = process.env.TMPDIR || tmpdir();
const profile = mkdtempSync(join(temp, "web-shot-"));
const FETCHER = /^(com\.google\.Chrome|org\.chromium\.Chromium)\.chrome_(chrome_)?url_fetcher_/;
const fetchersBefore = new Set(readdirSync(temp).filter((n) => FETCHER.test(n)));
let proc = null;
let socketDir = null;
const running = () => proc?.pid && proc.exitCode === null && proc.signalCode === null;
// Chrome leads a process group of its own (`detached`), so a signal to the
// group reaches its helpers too (zygote, GPU, renderers).
const signal = (sig) => {
    try {
        process.kill(-proc.pid, sig);
    } catch {}
};
const removeFolders = () => {
    for (const dir of [profile, socketDir]) {
        if (dir) try { rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 }); } catch {}
    }
    for (const name of readdirSync(temp).filter((n) => FETCHER.test(n) && !fetchersBefore.has(n))) {
        try { rmdirSync(join(temp, name)); } catch {}
    }
};
const stopChrome = async () => {
    if (!running()) return;
    const exited = new Promise((r) => proc.once("exit", r));
    signal("SIGTERM");
    if (await Promise.race([exited.then(() => true), sleep(5000).then(() => false)])) return;
    signal("SIGKILL");
    await Promise.race([exited, sleep(2000)]);
};
// Every way out goes through here: Chrome stopped, its folders removed.
let finishing = null;
const finish = (code) =>
    (finishing ??= (async () => {
        flushLogs();
        await stopChrome();
        removeFolders();
        process.exit(code);
    })());
// The last resort, for a way out that skipped `finish`: no waiting here.
process.on("exit", () => {
    if (running()) signal("SIGKILL");
    removeFolders();
});
const crashed = (e) => {
    logs.push(`[tool failed] ${e?.stack ?? e}`);
    finish(1);
};
process.on("uncaughtException", crashed);
process.on("unhandledRejection", crashed);
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.on(sig, () => {
        logs.push(`[tool] stopped by ${sig}`);
        finish(1);
    });
}

// Why the page cannot go on, once it fails (see the header).
let failure = null;
const pageFailed = (why) => {
    if (failure) return;
    failure = why;
    logs.push(`[page failed] ${why}`);
};
// Stop waiting: the page failed (and that is not allowed), or time is up.
const givenUp = (until) => (failure && !mayFail) || Date.now() >= until;

let send;
let evaluate;
// The configuration, once Chrome has said what it offers.
let config = `gpu=${gpu}`;
// A screenshot (base64 PNG) saved with the configuration in a tEXt chunk
// after the header, so a shot names what drew it wherever it goes.
const savePng = (file, base64) => {
    const png = Buffer.from(base64, "base64");
    const body = Buffer.concat([Buffer.from("tEXtweb-shot-config\0", "latin1"), Buffer.from(config.replace(/[^\x20-\x7e]/g, "?"), "latin1")]);
    const chunk = Buffer.alloc(body.length + 8);
    chunk.writeUInt32BE(body.length - 4, 0);
    body.copy(chunk, 4);
    chunk.writeUInt32BE(crc32(body), body.length + 4);
    // The signature (8 bytes) and IHDR (25) come first.
    writeFileSync(file, Buffer.concat([png.subarray(0, 33), chunk, png.subarray(33)]));
};
// The frames the app has drawn; notes the page's own failure message.
const drawn = async () => {
    const [count, failed] = await evaluate(
        "(() => { const s = document.getElementById('status'); return [Number(document.getElementById('pp_ui')?.dataset.frames ?? 0), s?.dataset.state === 'failed' ? s.textContent : null]; })()",
    ).catch(() => [0, null]);
    if (failed) pageFailed(`the page says: ${failed}`);
    return count;
};
const waitFrames = async (n, until = started + timeout) => {
    let d = await drawn();
    while (d < n && !givenUp(until)) {
        await sleep(250);
        d = await drawn();
    }
    return d;
};

async function main() {
    const chromeArgs = [
        "--headless=new",
        "--remote-debugging-port=0",
        `--user-data-dir=${profile}`,
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-extensions",
        `--window-size=${w},${h}`,
        `--force-device-scale-factor=${dpr}`,
        ...GPU_ARGS[gpu],
        "about:blank",
    ];
    proc = spawn(chrome, chromeArgs, { stdio: ["ignore", "ignore", "pipe"], detached: true });
    let chromeErr = "";
    proc.stderr.on("data", (d) => (chromeErr += d));
    proc.on("error", (e) => (chromeErr += `\n${e.message}`));

    const portFile = join(profile, "DevToolsActivePort");
    while (!existsSync(portFile)) {
        if (Date.now() - started > 20000 || (proc.exitCode ?? proc.signalCode) !== null || !proc.pid) {
            throw new Error("chrome did not start:\n" + chromeErr.slice(-2000));
        }
        await sleep(100);
    }
    await sleep(100);
    try {
        const link = readlinkSync(join(profile, "SingletonSocket"));
        if (/^(com\.google\.Chrome|org\.chromium\.Chromium)\./.test(basename(dirname(link)))) socketDir = dirname(link);
    } catch {}
    const [port, path] = readFileSync(portFile, "utf8").trim().split("\n");
    const ws = new WebSocket(`ws://127.0.0.1:${port}${path}`);
    await new Promise((r, e) => {
        ws.onopen = r;
        ws.onerror = () => e(new Error("no DevTools connection to chrome"));
    });

    let nextId = 1;
    const pending = new Map();
    let session = null;
    let loaded = 0;
    const downloading = new Map();
    // The page's workers, by their DevTools session: what to tag their
    // lines with.
    const workers = new Map();
    // Where a console line or exception came from: "" for the page.
    const sourceOf = (msg) => (msg.sessionId && workers.has(msg.sessionId) ? `worker ${workers.get(msg.sessionId)}` : "");
    ws.onmessage = (m) => {
        const msg = JSON.parse(m.data);
        if (msg.id && pending.has(msg.id)) {
            const { resolve, reject } = pending.get(msg.id);
            pending.delete(msg.id);
            msg.error ? reject(new Error(JSON.stringify(msg.error))) : resolve(msg.result);
        } else if (msg.method === "Target.attachedToTarget") {
            // A worker the page started: watched from its first line, then
            // let go (it waits for this at its start).
            const { sessionId, targetInfo } = msg.params;
            if (!/worker$/.test(targetInfo.type)) {
                // Anything else the page starts (a frame) is not watched.
                send("Runtime.runIfWaitingForDebugger", {}, sessionId).catch(() => {});
                return;
            }
            workers.set(sessionId, targetInfo.title || targetInfo.url || targetInfo.targetId);
            send("Runtime.enable", {}, sessionId)
                .then(() => send("Runtime.runIfWaitingForDebugger", {}, sessionId))
                .catch(() => {});
        } else if (msg.method === "Target.detachedFromTarget") {
            workers.delete(msg.params.sessionId);
        } else if (msg.method === "Runtime.consoleAPICalled") {
            const text = msg.params.args.map((a) => a.value ?? a.description ?? "").join(" ");
            const from = sourceOf(msg);
            logs.push(`[${from ? `${from} ` : ""}console.${msg.params.type}] ${text}`);
            if (msg.params.type === "error" && /panicked at/.test(text)) pageFailed(from ? `a panic in ${from}` : "a panic");
        } else if (msg.method === "Runtime.exceptionThrown") {
            const d = msg.params.exceptionDetails;
            const from = sourceOf(msg);
            logs.push(`[${from ? `${from} ` : ""}exception] ${d.exception?.description ?? d.text}`);
            pageFailed(from ? `an uncaught exception in ${from}` : "an uncaught exception");
        } else if (msg.method === "Log.entryAdded") {
            logs.push(`[${msg.params.entry.level}] ${msg.params.entry.text}`);
        } else if (msg.method === "Page.loadEventFired") {
            loaded++;
        } else if (msg.method === "Page.fileChooserOpened") {
            const chosen = msg.params.mode === "selectMultiple" ? files : files.slice(0, 1);
            logs.push(`[file picker ${msg.params.mode}] answered with ${chosen.map((f) => basename(f)).join(", ")}`);
            send("DOM.setFileInputFiles", { files: chosen, backendNodeId: msg.params.backendNodeId }).catch((e) => logs.push(`[tool] the file picker could not be answered: ${e.message}`));
        } else if (msg.method === "Page.javascriptDialogOpening") {
            logs.push(`[dialog ${msg.params.type}] ${JSON.stringify(msg.params.message)}`);
            send("Page.handleJavaScriptDialog", { accept: true }).catch(() => {});
        } else if (msg.method === "Browser.downloadWillBegin") {
            downloading.set(msg.params.guid, msg.params.suggestedFilename);
        } else if (msg.method === "Browser.downloadProgress" && msg.params.state !== "inProgress") {
            const name = downloading.get(msg.params.guid);
            const file = join(downloads ?? ".", name ?? "?");
            const size = existsSync(file) ? statSync(file).size : msg.params.receivedBytes;
            logs.push(`[download ${msg.params.state}] ${file} (${size} bytes)`);
        }
    };
    ws.onclose = () => {
        for (const { reject } of pending.values()) reject(new Error("chrome closed the DevTools connection"));
        pending.clear();
    };
    send = (method, params = {}, sessionId = session) =>
        new Promise((resolve, reject) => {
            const id = nextId++;
            pending.set(id, { resolve, reject });
            ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
        });
    evaluate = async (expression) => {
        const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true, userGesture: true });
        if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
        return r.result?.value;
    };

    // The page in a browser context of its own, so only its downloads land
    // in --downloads (Chrome's own component downloads go to the default
    // context).
    const { browserContextId } = await send("Target.createBrowserContext", {}, null);

    // What Chrome offers: the configuration every log and shot names. Asked
    // in a tab of its own, closed before the page under test loads, so the
    // page's own GPU setup is untouched; on a file page, as WebGPU is only
    // offered to a secure context (a blank tab is not one).
    const { product } = await send("Browser.getVersion", {}, null);
    const probeFile = join(profile, "probe.html");
    writeFileSync(probeFile, "<!doctype html><title>probe</title>");
    const probe = await send("Target.createTarget", { url: `file://${probeFile}`, browserContextId }, null);
    const { sessionId: probeSession } = await send("Target.attachToTarget", { targetId: probe.targetId, flatten: true }, null);
    const probeEval = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, probeSession)).result?.value;
    for (let i = 0; i < 100 && !(await probeEval('location.protocol === "file:" && document.readyState === "complete"')); i++) await sleep(50);
    const offered = await probeEval(`(async () => {
        const gl = document.createElement("canvas").getContext("webgl2");
        const info = gl?.getExtension("WEBGL_debug_renderer_info");
        const webgl2 = gl ? (info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER)) : "none";
        gl?.getExtension("WEBGL_lose_context")?.loseContext();
        let webgpu = "no navigator.gpu";
        if (navigator.gpu) {
            const a = await navigator.gpu.requestAdapter().catch(() => null);
            webgpu = a ? [a.info?.vendor, a.info?.architecture, a.info?.description].filter(Boolean).join(" ") || "an adapter" : "no adapter";
        }
        return { webgl2, webgpu };
    })()`);
    await send("Target.closeTarget", { targetId: probe.targetId }, null);
    config = `gpu=${gpu}; ${product}; flags: ${GPU_ARGS[gpu].join(" ")}; WebGL2: ${offered?.webgl2}; WebGPU: ${offered?.webgpu}`;
    logs.push(`[config] ${config}`);
    const software = (s) => /SwiftShader|llvmpipe|softpipe/i.test(s ?? "");
    const onGpu = gpu === "webgpu" ? /^(?!no )/.test(offered?.webgpu ?? "no ") && !software(offered.webgpu) : gpu !== "none" && !!offered?.webgl2 && offered.webgl2 !== "none" && !software(offered.webgl2);
    if (probeOnly) return onGpu ? 0 : 1;

    const { targetId } = await send("Target.createTarget", { url: "about:blank", browserContextId }, null);
    ({ sessionId: session } = await send("Target.attachToTarget", { targetId, flatten: true }, null));
    await send("Runtime.enable");
    await send("Log.enable");
    await send("Page.enable");
    await send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: true, flatten: true });
    if (init) await send("Page.addScriptToEvaluateOnNewDocument", { source: init });
    const setScheme = (value) => send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value }] });
    if (scheme) await setScheme(scheme);
    // The page has the focus a window would (the clipboard asks for it).
    await send("Emulation.setFocusEmulationEnabled", { enabled: true });
    // The page's size exactly (the window's would lose some to its frame);
    // deviceScaleFactor 0 keeps Chrome's own.
    await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: false });
    if (platform) {
        const { userAgent } = await send("Browser.getVersion", {}, null);
        await send("Emulation.setUserAgentOverride", { userAgent, platform });
    }
    if (downloads) {
        mkdirSync(downloads, { recursive: true });
        await send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: resolve(downloads), eventsEnabled: true, browserContextId }, null);
    }
    const origin = new URL(url).origin;
    await send("Browser.grantPermissions", { origin, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"], browserContextId }, null).catch((e) => logs.push(`[tool] no clipboard permission: ${e.message}`));
    if (throttle || throttleUp) {
        await send("Network.enable");
        await send("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: throttle ? throttle * 1e6 : -1, uploadThroughput: throttleUp ? throttleUp * 1e6 : -1 });
    }
    if (files) await send("Page.setInterceptFileChooserDialog", { enabled: true });
    await send("Page.navigate", { url });

    let count = await waitFrames(frames);
    let ok = count >= frames && !(failure && !mayFail);
    if (count < frames && !failure) logs.push(`[tool] ${count} of ${frames} frames drawn in ${timeout / 1000} s`);

    // Input, as the browser's own (trusted) events.
    const MOD = { alt: 1, ctrl: 2, meta: 4, shift: 8 };
    const BUTTONS = { left: 1, right: 2, middle: 4 };
    const point = (s) => s.split(",").map(Number);
    const mouse = (type, x, y, extra = {}) => send("Input.dispatchMouseEvent", { type, x, y, ...extra });
    const NAMED = {
        Enter: [13, "\r"], Escape: [27], Backspace: [8], Tab: [9], Delete: [46], Home: [36], End: [35],
        ArrowLeft: [37], ArrowUp: [38], ArrowRight: [39], ArrowDown: [40], PageUp: [33], PageDown: [34],
        F1: [112], F5: [116], " ": [32, " "],
    };
    const MODIFIER_KEYS = [
        [MOD.ctrl, "Control", "ControlLeft", 17],
        [MOD.shift, "Shift", "ShiftLeft", 16],
        [MOD.alt, "Alt", "AltLeft", 18],
        [MOD.meta, "Meta", "MetaLeft", 91],
    ];
    const keyPress = async (chord) => {
        const parts = chord.length > 1 ? chord.split("+") : [chord];
        const name = parts.pop() || "+";
        const modifiers = parts.reduce((m, p) => m | (MOD[p.toLowerCase()] ?? 0), 0);
        let key, code, vk, text;
        if (NAMED[name]) {
            key = name;
            code = name === " " ? "Space" : name;
            [vk, text] = NAMED[name];
        } else {
            const c = name[0];
            const upper = c.toUpperCase();
            key = modifiers & MOD.shift ? upper : c;
            if (/[a-z]/i.test(c)) code = `Key${upper}`;
            else if (/[0-9]/.test(c)) code = `Digit${c}`;
            vk = upper.charCodeAt(0);
            text = key;
        }
        // A chord with Ctrl, Alt or Meta types nothing.
        if (modifiers & (MOD.ctrl | MOD.alt | MOD.meta)) text = undefined;
        // The modifier keys go down first and up last, as on a keyboard: winit's
        // browser backend reports a modifier change after the key that carried it.
        const held = MODIFIER_KEYS.filter(([bit]) => modifiers & bit);
        let down = 0;
        for (const [bit, mkey, mcode, mvk] of held) {
            down |= bit;
            await send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: mkey, code: mcode, windowsVirtualKeyCode: mvk, modifiers: down });
        }
        const base = { key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers };
        await send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...base, ...(text ? { text, unmodifiedText: text } : {}) });
        await send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
        for (const [bit, mkey, mcode, mvk] of held.reverse()) {
            down &= ~bit;
            await send("Input.dispatchKeyEvent", { type: "keyUp", key: mkey, code: mcode, windowsVirtualKeyCode: mvk, modifiers: down });
        }
    };

    const runStep = async (step) => {
        const [verb, ...rest] = step.trim().split(" ");
        const tail = step.trim().slice(verb.length + 1);
        switch (verb) {
            case "click": {
                const [x, y] = point(rest[0]);
                const button = ["right", "middle"].find((b) => rest.includes(b)) ?? "left";
                const modifiers = rest.reduce((m, p) => m | (MOD[p] ?? 0), 0);
                await mouse("mouseMoved", x, y, { modifiers });
                await mouse("mousePressed", x, y, { button, buttons: BUTTONS[button], clickCount: 1, modifiers });
                await mouse("mouseReleased", x, y, { button, buttons: 0, clickCount: 1, modifiers });
                break;
            }
            case "move": {
                const [x, y] = point(rest[0]);
                await mouse("mouseMoved", x, y);
                break;
            }
            case "drag": {
                const [x1, y1] = point(rest[0]);
                const [x2, y2] = point(rest[1]);
                const button = ["right", "middle"].find((b) => rest.includes(b)) ?? "left";
                await mouse("mouseMoved", x1, y1);
                await mouse("mousePressed", x1, y1, { button, buttons: BUTTONS[button], clickCount: 1 });
                for (let i = 1; i <= 10; i++) {
                    await mouse("mouseMoved", x1 + ((x2 - x1) * i) / 10, y1 + ((y2 - y1) * i) / 10, { button, buttons: BUTTONS[button] });
                    await sleep(16);
                }
                await mouse("mouseReleased", x2, y2, { button, buttons: 0, clickCount: 1 });
                break;
            }
            case "wheel": {
                const [x, y] = point(rest[0]);
                await mouse("mouseMoved", x, y);
                await mouse("mouseWheel", x, y, { deltaY: Number(rest[1] ?? 0), deltaX: Number(rest[2] ?? 0) });
                break;
            }
            case "key":
                await keyPress(rest[0] || " ");
                break;
            case "type":
                for (const c of tail) await keyPress(c);
                break;
            case "clip":
                await evaluate(`navigator.clipboard.writeText(${JSON.stringify(tail)}).then(() => true)`);
                break;
            case "wait":
                await sleep(Number(rest[0]));
                break;
            case "frames": {
                // A step's frames come within seconds, or not at all.
                const target = (await drawn()) + Number(rest[0]);
                if ((await waitFrames(target, Date.now() + 30000)) < target && !failure) throw new Error(`fewer than ${rest[0]} more frames were drawn in 30 s`);
                break;
            }
            case "settle": {
                const quiet = Number(rest[0]);
                let last = await drawn();
                let since = Date.now();
                while (Date.now() - since < quiet) {
                    if (givenUp(started + timeout)) {
                        if (!failure) throw new Error(`the page was still drawing after ${timeout / 1000} s`);
                        break;
                    }
                    await sleep(100);
                    const now = await drawn();
                    if (now !== last) {
                        last = now;
                        since = Date.now();
                    }
                }
                break;
            }
            case "waitfor": {
                const within = /^@\d+$/.test(rest[0] ?? "") ? Number(rest[0].slice(1)) : null;
                const expr = within === null ? tail : tail.slice(rest[0].length + 1);
                const until = within === null ? started + timeout : Math.min(started + timeout, Date.now() + within);
                let v = await evaluate(expr).catch(() => null);
                while (!v && !givenUp(until)) {
                    await sleep(250);
                    await drawn();
                    v = await evaluate(expr).catch(() => null);
                }
                if (!v && !(failure && !mayFail)) throw new Error(`timed out${within === null ? "" : ` after ${within} ms`} waiting for ${expr}`);
                break;
            }
            case "eval":
                logs.push(`[eval] ${tail} => ${JSON.stringify(await evaluate(tail))}`);
                break;
            case "shot": {
                await sleep(300);
                const s = await send("Page.captureScreenshot", { format: "png" });
                savePng(rest[0], s.data);
                logs.push(`[shot] ${rest[0]}`);
                break;
            }
            case "resize": {
                [w, h] = rest[0].split("x").map(Number);
                await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: false });
                break;
            }
            case "scheme":
                await setScheme(rest[0]);
                break;
            case "hover":
            case "drop": {
                const [x, y] = point(rest[0]);
                const data = { items: [], files: [resolve(tail.slice(rest[0].length + 1))], dragOperationsMask: 1 };
                for (const type of ["dragEnter", "dragOver", ...(verb === "drop" ? ["drop"] : [])]) await send("Input.dispatchDragEvent", { type, x, y, data });
                break;
            }
            case "unhover":
                // DevTools' own dragCancel sends the page nothing.
                await evaluate('document.getElementById("pp_ui").dispatchEvent(new DragEvent("dragleave", { bubbles: true })), true');
                break;
            case "reload": {
                const before = loaded;
                await evaluate("location.reload(), true");
                while (loaded === before && !givenUp(started + timeout)) await sleep(100);
                if ((await waitFrames(Math.max(frames, 1), Date.now() + timeout)) < 1 && !(failure && !mayFail)) throw new Error("nothing drawn after the reload");
                break;
            }
            default:
                throw new Error(`unknown step: ${step}`);
        }
        // A beat for the app to take the input and draw.
        await sleep(150);
    };

    for (const step of ok ? steps : []) {
        logs.push(`[step] ${step}`);
        try {
            await runStep(step);
        } catch (e) {
            logs.push(`[step failed] ${step}: ${e.message}`);
            ok = false;
            break;
        }
        if (failure && !mayFail) {
            ok = false;
            break;
        }
    }
    // One more beat so the last frame is on screen before the capture.
    await sleep(300);
    const shot = await send("Page.captureScreenshot", { format: "png" });
    savePng(out, shot.data);
    // A download may still be finishing.
    if (downloads) await sleep(500);
    // The last round trip: a failure in the beats above still counts, as
    // its events came in ahead of this answer.
    count = await drawn();
    if (failure && !mayFail) ok = false;
    flushLogs();
    console.log(`frames drawn: ${count}; wrote ${out} in ${((Date.now() - started) / 1000).toFixed(1)} s`);
    return ok ? 0 : 1;
}

main().then(finish, crashed);
