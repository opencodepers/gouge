# Contributing

Gouge is MIT-licensed. Issues and pull requests are welcome.

## Build and run

You need a stable Rust toolchain. The release was built and tested with 1.100.1.

Binary assets (the bundled Inter and JetBrains Mono fonts in `crates/gouge-app/assets/fonts/` and the showcase PNGs in `assets/showcase/`) are restored by the `Showcase` workflow (`scripts/fetch-fonts.sh` and `scripts/build-showcase.sh`) or by running those two scripts yourself. `scripts/fetch-fonts.sh` downloads the two OFL fonts and checks their SHA-256.

```bash
cargo build --release --locked -p gouge-cli -p gouge-app
./target/release/gouge --version
./target/release/gouge-editor --version
```

Linux packages used by the editor and by the software Vulkan renderer: `mesa-vulkan-drivers`, `libvulkan1`, `libxkbcommon-x11-0`, `libx11-6`, `libxcursor1`, `libxrandr2`, `libxi6`, `libx11-xcb1`, `libgl1`, `libwayland-client0`. The CI workflow installs the same set.

## Checks before you open a pull request

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

CI runs these on Ubuntu, macOS and Windows. A separate CI job on Ubuntu builds the release binaries and runs a headless sculpt, export, render, editor screenshot and `gouge mcp` smoke test on Mesa lavapipe.

## Project layout

| Path | Contents |
| --- | --- |
| `crates/gouge-core` | Sparse voxel/SDF volume, brushes, strokes, history, remesh, `.gouge` files, shapes, voxelizer |
| `crates/gouge-mesh` | Dual-contouring extraction, OBJ/PLY/STL export, OBJ import |
| `crates/gouge-render` | wgpu viewport renderer and headless PNG output |
| `crates/gouge-app` | `gouge-editor` desktop app: UI, icons, theme, screenshot path, demo |
| `crates/gouge-cli` | `gouge` command-line tool, batch runner, integration tests |
| `crates/gouge-mcp` | MCP server over stdio and its protocol tests |
| `docs/` | Spec, CLI, MCP, performance, roadmap, brand, decisions, changelog |
| `examples/` | Stroke specs and batch scripts |
| `assets/` | Brand SVGs and real showcase images |
| `scripts/` | Release packaging scripts |

## Code rules

- Keep the engine crates free of UI dependencies. `gouge-core`, `gouge-mesh` and `gouge-mcp` must not depend on egui or eframe.
- One behaviour, one implementation. The CLI, MCP server and editor call the same `gouge-core` functions. The renderer is shared through `gouge-render`.
- Determinism: do not iterate over hash maps in an order that changes output. Blocks and masks are stored in sorted coordinate order and extracted in that order. Tests check byte-identical OBJ output.
- Run `cargo fmt --all` and keep clippy clean with `-D warnings`.
- Tests: add a test in the crate that owns the behaviour. `crates/gouge-core/tests/engine.rs` covers volume, brushes, masks, symmetry, undo/redo, remesh and file round trips. `crates/gouge-cli/tests/cli.rs` spawns the real binary. `crates/gouge-mcp/tests/protocol.rs` drives JSON-RPC.
- Performance claims: measure on a named machine and update [PERFORMANCE.md](PERFORMANCE.md). Never write a number you did not measure.
- User-facing text: simple English, short sentences, no hype, no emoji. The UI uses Lucide icons only; see [BRAND.md](BRAND.md).

## Adding a brush

1. Add the variant to `BrushKind` in `crates/gouge-core/src/brush.rs`, with `name()`, `parse()`, `ALL`, and the dab code in `apply_dab`.
2. Add it to the brush list in `crates/gouge-app/src/app.rs` with a Lucide icon from `crates/gouge-app/assets/icons/`.
3. Add a core test in `crates/gouge-core/tests/engine.rs` that checks the field change.
4. Update `docs/SPEC.md` and the README feature list if the brush is user-visible.

## Release steps

1. Update the version in the workspace `Cargo.toml`, `docs/CHANGELOG.md` and the docs that name the version.
2. `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`.
3. Run the showcase and performance commands in [PERFORMANCE.md](PERFORMANCE.md) and update the numbers if the code changed.
4. If a render or UI change affects the showcase, run `bash scripts/build-showcase.sh` after a release build (or dispatch the `Showcase` workflow) and commit the updated images.
5. Commit, tag `vX.Y.Z`, push the tag. `.github/workflows/release.yml` builds Linux x86_64, macOS arm64 and Windows x86_64 archives, the source archive, per-file `.sha256` files and `SHA256SUMS.txt`, and attaches all 9 assets to the GitHub Release.
6. On a Linux machine, the same assets can be produced locally with `bash scripts/package-unix.sh vX.Y.Z linux-x86_64` after a release build.

## Reporting

Open an issue with the command you ran, the output, your OS, GPU or software Vulkan device, and the `gouge --version` line.
