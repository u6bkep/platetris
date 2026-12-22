# Print Packer

Fills a 3D printer's bed with as many copies of your parts as fit.

Give it a project saved by your slicer (a `.3mf` file). It looks at each
part from above, nests as many as it can on the bed, and gives you the
project back with your settings intact, ready to slice.

**Try it in your browser: <https://u6bkep.github.io/platetris/>.** Your
files stay on your computer; nothing is uploaded.

## How to use it

1. Arrange **one set** of parts on a bed in the slicer and save the project.
   Three brackets and one lid on a bed means "keep this ratio": the result
   has 6 and 2, or 9 and 3, and so on. Each bed is filled separately.
2. Open the project here: drop it on the window, or use *Browse…*.
3. Set the spacing between parts, the margin to the bed's edge, and how
   parts may be turned. Then press *Fill*.
4. Better layouts show as they are found. Finding them takes seconds; being
   sure there are no more can take a minute or two, so press *Stop* when you
   are happy.
5. *Export*, and open the result in your slicer.

## What works

| Slicer | State |
|---|---|
| PrusaSlicer | Works; checked by re-saving and slicing the result in 2.9.7 |
| Bambu Studio | Works; checked the same way in 02.08.02.60 |
| OrcaSlicer | Uses Bambu Studio's format, but its own files are untested |

Good to know:

- Beds must be rectangular.
- No room is left for a **wipe tower**, or for areas the printer keeps for
  itself. The app warns you when a project has either.
- A part made of several separate pieces is nested as one shape stretched
  around them all.
- Preview pictures in the exported file show the old layout until the slicer
  saves it again.

## Running it yourself

You need [Rust](https://rustup.rs) and, for the page, a C++ compiler. The
right toolchain is installed on first use.

**Desktop app** (developed and tested on Linux):

```sh
cargo run --release -p pp-ui -- project.3mf
```

**Command line**, filling every bed:

```sh
cargo run --release -p pp-cli -- project.3mf -o packed.3mf
```

**Web page**, built as static files into `dist/`:

```sh
cargo run -p xtask -- dist
python3 -m http.server -d dist
```

Any static file server will do, from any folder. Compressed copies (`.br`,
`.gz`) sit beside the large files for servers that can send them: in Caddy,
`file_server { precompressed br gzip }`; in nginx, `gzip_static on` and
`brotli_static on`.

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

Tests that need sample projects look in `../examples/` and are skipped when
it isn't there. [`docs/design.md`](docs/design.md) explains how everything
works and why. Every push to `main` builds the page and publishes it to
GitHub Pages.

## Built on

- [sparrow](https://github.com/JeroenGar/sparrow) and
  [jagua-rs](https://github.com/JeroenGar/jagua-rs), the nesting engine.
  Part of sparrow's search is adapted here; its licence is in
  [`LICENSES/sparrow`](LICENSES/sparrow).
- [damascene](https://github.com/computer-whisperer/damascene), the user
  interface.
