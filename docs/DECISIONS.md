# Decisions

Numbered records of design choices and why they were made. New decisions are appended with the next number.

## D-1: Sparse voxel blocks of 8 x 8 x 8 cells with 9 x 9 x 9 samples

**Context.** A sculpt engine for tens of millions of polygons must not allocate memory for empty space, and neighbouring blocks must agree at their shared face so extraction has no cracks.

**Decision.** Split space into 8 x 8 x 8 cell blocks. Each active block stores 9 x 9 x 9 `f32` samples (2,916 bytes), duplicating the shared face plane with its neighbours. Only blocks near the surface are active.

**Why.** 8 cells per axis fits the surface shell of a one-unit shape in about 70 to 160 thousand blocks at res 1200, which is 458.5 MiB measured. The extra plane per block is 23% memory overhead and removes all cross-block interpolation logic at the edges. 729 floats is also a good size for one dab's inner loop.

## D-2: Signed distance field clamped to a band of 3 voxel units

**Context.** Brushes, snapping, raycasting and dual contouring all read the field.

**Decision.** Samples deeper than 3 voxel units inside or outside are clamped to [-3, 3]. Beyond the active blocks, lookups return a solid or empty constant.

**Why.** A field that is exact everywhere needs every block. A band of 3 voxel units covers every brush radius offset by at least 2 cells and gives clean gradients at the surface. Limitation: interior samples after a lowering remesh carry the old band depth, which only affects cavities deeper than the band. Tests account for that.

## D-3: Solid z-ranges per block column instead of solid blocks

**Context.** Parity-based voxelization and remesh need to know that the interior is solid without storing interior blocks.

**Decision.** Each `(bx, by)` column keeps sorted z-ranges of solid blocks. `sample` returns a solid value when the query falls in a run, and extraction reads through `sample`.

**Why.** A solid block would cost 2,916 bytes for no surface information. A run list is a few bytes per column. This keeps a 1200-voxel sphere at 458.5 MiB instead of adding a filled interior.

## D-4: Masks as separate sparse `u8` blocks, and negative strength as carve

**Context.** The brush list includes mask and protect. Artists also need a subtractive brush, and the brief lists no separate carve brush.

**Decision.** Masks live in their own sparse blocks of 512 bytes, created only where painted. Brushes scale their effect by `1 - mask`; draw skips cells masked above 0.6. Strength runs from -1 to 1 and negative strength inverts inflate, flatten, pinch and smooth.

**Why.** Keeping masks out of the field blocks keeps the extraction loop free of mask checks and makes unmask exact. Negative strength gives carve without a ninth brush, and it was used to cut the eye sockets and mouth line in the showcase head.

## D-5: Dual contouring with one QEF vertex per cell and quads per sign-changing edge

**Context.** Marching cubes gives smooth surfaces but many small triangles and stair-stepping on flat faces.

**Decision.** One vertex per sign-changing cell, placed at the regularised QEF minimum and clamped to the cell. One quad per sign-changing grid edge, split into two triangles. Normals come from the interpolated field gradient rather than from triangle averaging.

**Why.** Dual contouring adapts to the surface: flat regions come out as large quads, curved regions as fine ones. Clamping keeps vertices inside their own cell so quads never cross. Gradient normals stay smooth even where the field changes fast, as with negative-strength carving.

## D-6: Deterministic vertex ids from sorted blocks and bitmask popcounts

**Context.** Tests and automation need repeatable output. Hash-map iteration order would leak into vertex order and file bytes.

**Decision.** Sort active blocks, columns and masks by coordinate everywhere. Within a block, store a 512-bit mask of cells that own a vertex and compute vertex ids by a prefix sum of popcounts over the sorted blocks.

**Why.** Vertex and triangle order depend only on the field. Two fresh MCP servers running the same script produce byte-identical OBJ files; a test checks this.

## D-7: Remesh by trilinear resampling with a full-volume undo snapshot

**Context.** Dynamic remesh means changing the voxel resolution without losing the shape.

**Decision.** `remesh(new_res)` clones the old volume as the undo entry, then resamples the old field at new grid points that fall inside the old active neighbourhood. Blocks with band samples become active. Solid columns are rebuilt from the resampled sign.

**Why.** Resampling the field keeps detail at the old resolution as far as the new grid can represent it, and keeps the shape for both lowering and raising. A full clone is simple and exact for undo; the memory cost is acceptable because remesh is rare compared with strokes.

## D-8: Undo history as block snapshots with a 64-step and 1 GiB budget

**Context.** Undo must be exact and fast to restore, and a stroke can touch tens of thousands of blocks at high resolution.

**Decision.** `EditCtx` records the before and after copy of every block and mask block that a stroke first touches. One undo entry per stroke. History keeps at most 64 entries and at most 1 GiB of snapshots, dropping the oldest first.

**Why.** Snapshotting first-touch blocks is exact and independent of brush math, so undo tests can check restored fields bit for bit. Storing diffs would save memory but add a format and a merge step. The cap bounds memory; `history_bytes` reports the current use.

## D-9: History is not saved in `.gouge` files

**Context.** A `.gouge` file could carry undo history, but the snapshots can be as large as the volume itself.

**Decision.** `.gouge` v1 stores only the current volume state, resolution, symmetry flag and name. Undo history lives in memory per process. `gouge batch` and `gouge mcp` keep one process so undo works across their steps.

**Why.** Files stay compact and simple, and a document opens at its saved state. The trade-off is that separate CLI invocations start with an empty undo stack; the docs and CLI reference say so.

## D-10: `.gouge` format is a JSON header plus raw sorted payloads

**Context.** The file must be simple to parse, deterministic and tolerant of growth.

**Decision.** Magic `GOUGE\0`, `u16` version, `u32` header length, JSON header (columns, sorted block and mask coordinates), then raw little-endian `f32` samples and `u8` masks.

**Why.** JSON keeps the header inspectable and lets new fields appear without a binary layout change. Raw payloads avoid per-block framing and read straight into arrays. Unknown versions fail with a clear message.

## D-11: Brushes edit the field on the CPU; no GPU compute in v0.1.0

**Context.** wgpu is available and could run field edits in compute shaders.

**Decision.** All brushes run on the CPU against a cached old field, iterating only blocks inside the dab radius.

**Why.** The CPU path works identically on every target, including CI runners with no GPU in scope for tests, and is deterministic. The measured cost is acceptable at the editor's working resolution and for batch work. High-resolution live strokes are slow; moving field edits and extraction to worker threads is the first roadmap item for v0.2.0.

## D-12: One shared wgpu renderer with an offscreen target for the editor

**Context.** The CLI, the MCP server and the editor all need the same image.

**Decision.** `gouge-render` owns the camera, materials, scene and PNG output. The editor calls `render_rgba` into an RGBA buffer, wraps it as an egui texture and draws it in the viewport panel. Screenshots go the other way: egui renders its UI through egui-wgpu to an offscreen texture and reads it back.

**Why.** One renderer means the showcase renders, MCP renders and the editor viewport cannot drift apart. The offscreen round trip is the same approach used by the other opencodepers tools and it is what makes `--screenshot` possible on a machine with no display.

## D-13: Meridian dark studio palette, Lucide icons parsed at build time

**Context.** The product should look like a sibling of Muslin and OpenEmber, not a generic toolkit app.

**Decision.** Use the Meridian v1.1 tokens in `theme.rs`. Bundle Inter and JetBrains Mono. Store Lucide SVGs in `crates/gouge-app/assets/icons/` and generate `icons.rs` from their path data so the UI strokes them with the egui painter at any size. No emoji or typed glyphs anywhere in the UI or docs.

**Why.** Consistent tokens and icon rendering give a calm studio look, and vector icons stay crisp at 16 to 20 px. Generating the icon table keeps the binary free of an icon font or a runtime SVG parser.

## D-14: The Gouge mark is a stone with a scoop and a chip

**Context.** The brief asks for a simple sculpting-tool/stone mark, wordmark and social card, with no fake screenshots.

**Decision.** Three circles: a stone, a background-coloured circle cutting a scoop from the upper right, and a small chip below it. Drawn in code by `theme::draw_mark`, and exported as `assets/brand/gouge-mark.svg`, `gouge-wordmark.svg` and `social-card.svg`. The raster social card is generated from the app's own `--social-card` path.

**Why.** The negative space reads as a gouge cut; it works at 16 px and as a 120 px hero. One colour plus the surface colour means it sits on any dark Meridian surface without a special asset. The social card is rendered by the app, so it uses the real bundled fonts.

## D-15: Editor demo and showcase come from shared stroke specs

**Context.** Screenshots and README renders should show the same sculpting a user gets.

**Decision.** `examples/strokes/stone.json` is applied by `gouge brush --stroke`, by `examples/batch/stone-head.json` and by `gouge-editor --demo stone`. The README images are produced by those commands and by `gouge-editor --screenshot`, with the exact commands recorded in captions and in PERFORMANCE.md.

**Why.** One source of truth means the demo cannot rot, and every image in the repo can be reproduced from a command in the repo. No image is mocked up.

## D-16: A demo sculpt is a head base plus strokes, not a hand-modelled mesh

**Context.** The engine needs a real showcase sculpt for v0.1.0 that runs in a few seconds on a CPU-only VM.

**Decision.** The starter `head` shape provides a stylized skull. The `stone.json` spec adds 11 symmetric stroke paths: carve eye sockets, draw brow, cheeks, nose, lips and chin, then smooth the joins. The showcase batch remeshes from 224 to 256 voxels per unit for the final 757,472-triangle render.

**Why.** It exercises symmetry, positive and negative strength, multiple brushes, remesh, export and render in one pipeline, and it looks like a sculpted stone head rather than a test sphere. It is honest about scope: Gouge v0.1.0 ships a base head, not a sculpting artist.

## D-17: MCP tools mirror the CLI, with tool errors as `isError`

**Context.** Agents and clients need predictable failures.

**Decision.** The MCP server exposes the same engine powers as the CLI, one active document per process, autosaving to the path given at create or open. Tool-level failures (no document, bad argument, unknown brush) return `isError: true` with a short message; JSON-RPC errors are kept for protocol problems only.

**Why.** Clients handle tool errors by showing the text to the model, which is more useful than a transport error. The protocol tests check each error path and the CLI test spawns the real `gouge mcp` subprocess.

## D-18: CI on three operating systems plus a lavapipe render job

**Context.** The app is native on Linux, macOS and Windows, but the build VM has no display and no GPU.

**Decision.** The CI workflow has three jobs: lint (fmt and clippy with `-D warnings`), tests on Ubuntu, macOS 15 and Windows, and a separate Ubuntu 24.04 release job that installs Mesa lavapipe and runs sculpt, remesh, export, render, editor screenshot and `gouge mcp` smoke tests on the software Vulkan device.

**Why.** Compile and unit coverage run everywhere. The expensive GPU-dependent smoke tests run once, on the platform that mirrors the build VM, so the software path that produces the showcase images stays covered. Rendering on macOS and Windows uses each runner's own adapter.

## D-19: Release artifacts by GitHub Actions with local Linux build as fallback

**Context.** macOS arm64 and Windows binaries need native runners; the build VM cannot cross-compile them.

**Decision.** `.github/workflows/release.yml` triggers on a published release, a `v*` tag or manual dispatch. It builds three native archives (Linux x86_64 tar.gz, macOS arm64 tar.gz, Windows x86_64 zip), a source tar.gz, per-file `.sha256` files and a combined `SHA256SUMS.txt`, attached to the release: 9 assets in total. `scripts/package-unix.sh` and `scripts/package-windows.ps1` hold the packaging logic.

**Why.** Native runners produce trustworthy binaries and the workflow is reproducible locally for the Linux archive. The Linux archive and source archive were built and checked on the build VM for v0.1.0; the macOS and Windows archives come from the workflow and are marked unverified on the VM.

## D-20: Windowed interaction, GPU timings and non-Linux binaries are documented as unverified

**Context.** The build VM has no display server and no GPU, and the first release was prepared without running the macOS or Windows binaries.

**Decision.** README, PERFORMANCE.md and CHANGELOG.md state exactly what was measured and what was not. The windowed app is described as built and linked but not opened; all render and sculpt timings name the software Vulkan device; the non-Linux archives are described as built by CI.

**Why.** The project rule is to never claim a speed or quality that was not measured. Marking these items lets a reader see the evidence boundary in one place, and the editor's headless screenshot path means the UI work still has real visual evidence.
