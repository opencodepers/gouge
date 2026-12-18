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

## D-21: Parallel field edits and extraction, deterministic for any thread count

**Context.** v0.1.0 ran brushes, remesh and dual contouring on one thread. The build VM has 2 vCPU, and results must stay reproducible (the same document bytes and mesh from the same input) so golden tests can compare against v0.1.0.

**Decision.** `gouge_core::threads` holds the worker count: automatic (available parallelism, capped at 16), the `GOUGE_THREADS` environment variable, or `set(n)`; the CLI adds a global `--threads N`. Work is split into independent jobs per block (or per cell block for extraction, per block for resampling and smoothing) with `map_chunks`, a scoped-thread map that returns results in input order. The per-block math is unchanged and results are combined in a fixed order. `apply_dab` now skips writing a block back when its samples did not change, so `blocks_changed` is smaller than in v0.1.0 while the field is identical.

**Why.** Determinism makes parallel code testable: `crates/gouge-core/tests/golden.rs` and `crates/gouge-mesh/tests/golden.rs` compare FNV-1a hashes of the field and mesh against values recorded from v0.1.0 with 1, 2 and 4 threads, and the CLI test checks that 1 and 4 threads write byte-identical files.

## D-22: Local undo entries with shared read-only blocks

**Context.** In v0.1.0 a stroke cloned every block it touched as `[f32; 729]` values and the whole undo history was a deep copy of the blocks, so a 76,699-block stroke at 1200 voxels per unit cost 496,931,845 bytes of history and seconds to copy. Undo also needed a cheap snapshot chain.

**Decision.** Block data in a `Volume` is `Arc<[f32; BLOCK_POINTS]>`, so cloning a `Volume` or a snapshot is pointer copies. A stroke undo entry stores the first `before` snapshot of every block or mask block the stroke touched (captured once per block in `StrokeSession`) plus the dab list; redo restores those blocks and replays the dabs, which is deterministic. A remesh entry stores `Arc<Volume>` of the volume before the remesh, the target resolution and the smoothing pass count; redo resamples and smooths again. `history_bytes()` sums the stored blocks and dabs; the budget is 1 GiB by default (64 KiB minimum, `set_history_budget`, batch `history_budget`, MCP `set_history_budget`), the oldest entries are dropped over budget, and the newest entry is always kept even if it alone exceeds the budget. History is still not written to `.gouge` files; the format stays version 1.

**Why.** Memory and time for a stroke entry now follow the blocks actually changed, not the volume or its file size. Replaying dabs instead of storing the `after` state halves the stored blocks and keeps redo exact (proven in `crates/gouge-core/tests/v02.rs` against `fileio::to_bytes`).

## D-23: Remesh units (millimetres) and seam smoothing

**Context.** Voxels per world unit is precise but not predictable for artists who think in millimetres, and resampling leaves visible voxel stairs along seams.

**Decision.** One world unit is 100 mm (`MM_PER_UNIT`); `res_for_voxel_mm(mm)` and `voxel_mm_for_res(res)` convert. `RemeshOptions { res, voxel_size_mm, smooth }` and `remesh_with` accept either `res` or `voxel_size_mm`; if both are given they must agree within 0.5 voxels per unit, otherwise the call fails with a message that names both values. Smoothing is 0 to 4 passes of a 0.5-weighted Laplacian over the active block band, applied after resampling. The CLI takes `--voxel-size-mm` (clap conflicts with `--res`) and `--smooth`; MCP `remesh` takes `voxel_size_mm` and `smooth`; the editor has a v/unit vs mm toggle and a smoothing slider. Remesh stats report `voxel_size_mm` and `smooth_passes`.

**Why.** Millimetres plus "voxels per unit" covers both mental models without a second volume type, and smoothing as post-passes keeps the resample itself bit-identical to v0.1.0 when `smooth = 0` (golden tests C and D).

## D-24: Editor extraction worker, incremental strokes, native dialogs and drag-and-drop

**Context.** The v0.1.0 editor extracted the mesh synchronously after every stroke update and cloned the whole document per drag event, dialogs were typed paths, and there was no drop support. The editor is a single binary, which makes it hard to test without a window.

**Decision.** `gouge-app` gains a library target (`src/lib.rs`). Mesh extraction runs on one long-lived worker thread; the UI thread sends the volume and a generation number, keeps drawing the previous mesh, and installs the result only when its generation is current (`wait_for_mesh()` blocks when a screenshot or export needs the fresh mesh). The editor uses `StrokeSession`: each drag step applies only the dabs that are new. Open, Save, Import OBJ and Export OBJ/PLY use `rfd` 0.15 native dialogs with `xdg-portal` and `tokio` features (no GTK dependency on Linux; `rfd` uses the XDG desktop portal). The typed-path modal is gone; only the New sculpt dialog remains in-app. `handle_dropped` opens `.gouge` files and imports `.obj` files, and the viewport shows a drop hint while files hover. A spinner chip and "Extracting mesh" status show the busy state. `--smoke-test` closes the windowed app after 8 seconds for CI.

**Why.** Keeping the extraction worker free of wgpu lets the UI stay at frame rate during a stroke at any volume size; a generation counter makes stale results harmless. Native dialogs and drag-and-drop are the expected desktop behaviour.

## D-25: What is verified on the build VM and what is verified in CI

**Context.** The build VM has no display server, no XDG desktop portal and no hardware GPU, so a window cannot be opened and a native dialog cannot be shown there.

**Decision.** The VM verifies: the library and binary build with `rfd`; `cargo test --workspace` includes headless egui input tests (`crates/gouge-app/tests/input.rs`) that drive the real `EditorApp::ui` with pointer, keyboard and drop events and check background extraction, incremental strokes, local undo, Ctrl+Z/Ctrl+Y and dropped `.gouge`/`.obj` files; `--screenshot` renders the real UI offscreen. CI adds a `windowed-smoke` job on Ubuntu with Xvfb and lavapipe that starts `gouge-editor --demo stone --smoke-test`, checks with `xdotool` that a window titled "Gouge" was mapped, and waits for a clean exit. Native dialog opening is not covered by an automated test on either machine: it needs an interactive desktop portal (or the native macOS/Windows pickers).

**Why.** It is honest about the boundary and puts the windowed check where a virtual display exists.

## D-26: New showcase renders from the same script

**Context.** v0.2.0 adds remesh options and faster remeshing; the showcase should show the detail and the remesh result with real renders.

**Decision.** `scripts/build-showcase.sh` adds `stone-head-detail.png` (close-up of the stone head), `remesh-before.png` (head at 64 voxels per unit after the stone strokes, clay, 47,800 triangles) and `remesh-after.png` (same camera after remesh to 0.4 mm voxels, 250 voxels per unit, with one smoothing pass, 727,296 triangles), plus a re-rendered editor screenshot from the v0.2.0 UI. All images come from the release binaries and the same lavapipe device; nothing is painted by hand.

**Why.** The same command keeps every image reproducible and comparable across releases.

## D-27: Idempotent solid columns and a stroke session whose committed stroke equals `apply_stroke`

**Context.** Local undo and redo replay exposed two problems in the v0.1.0 engine. First, `solid_add` cut an existing solid z-range short when it was given a z that was already inside it, so re-adding a solid block (which v0.1.0 did on every dab that reached an interior block, because it rewrote every target block) removed solid runs and left holes inside the volume at high resolution. Second, the editor stroke path called `apply_stroke` on a cloned volume for every drag event, and a replay-based redo must reproduce the committed stroke exactly.

**Decision.** `solid_add` now finds the insertion point with `partition_point(|&(_, b)| b < z)` and merges forward while the next range starts at or below the range high end, so adding a z that is already inside a range changes nothing. `apply_dab` never writes a block whose samples are unchanged, which also avoids calling `solid_add` on unchanged solid blocks. For live strokes, `StrokeSession` uses `stroke_preview_dabs` (step-spaced dabs without the tip dab) in `begin_stroke`/`step_stroke`, and `finish_stroke(session, points)` applies the remaining final dabs, including the tip dab, and records the full dab list. A committed session stroke is therefore byte-identical to one `apply_stroke` call and redo replays to the same document (`crates/gouge-core/tests/v02.rs`).

**Why.** `solid_add` must be idempotent for redo to be exact and for solid columns to stay intact. v0.1.0 golden hashes for the small reference scenes still match, because those scenes do not rewrite an already solid block. Results of large strokes differ from v0.1.0 only where v0.1.0 corrupted solid runs (see [PERFORMANCE.md](PERFORMANCE.md)). The tip dab stays in `finish_stroke` so a click without a drag still makes one dab, as in v0.1.0.



## D-28: Multires as a stack of complete sparse levels with delta propagation

**Context.** v0.3.0 needs coarse sculpting with fine detail kept, level switching, undo on the active level, and old files opening.

**Decision.** `SculptDoc` holds `levels: Vec<Volume>` where `levels[0]` is the base and each higher level has twice the resolution of the one below (at most 6 levels, 8192 voxels per unit). Each level is a complete sparse field whose blocks share `Arc` arrays with the level it was resampled from, so a new level costs only its changed samples. `volume` is kept equal to `levels[active_level]`, so every existing caller sees the active level without changes. `subdivide` resamples the top level at double resolution, `delete_higher_levels` drops everything above the active level, and `set_level` switches the active level without an undo step. Sculpting at a high level edits only that level. When a lower level changes, every higher level receives the low-frequency difference: for each sample of a higher level, `new = clamp(old + clamp(ratio * low_after) - clamp(ratio * low_before))`, with `ratio = high.res / low.res` and trilinear samples of the low field at the same world position. This adds the low form change and keeps the high level's own detail. Propagation runs in parallel over the candidate blocks around the changed low blocks and is deterministic. Undo entries record the level; an undo of a lower-level stroke restores the lower blocks and the propagated blocks on every higher level, switches to that level, and redo replays the stroke and the propagation. A remesh runs on the active level and removes higher levels; its undo entry keeps them.

**Why.** A stack of independent volumes is simple to reason about, saves and loads level by level, and makes level switching free. Delta propagation keeps detail when low-frequency form moves, without a separate displacement layer or a change to the brush code. The costs are honest: memory is the sum of the levels (a 3-level head 64/128/256 is 1.6 + 6.4 + 25.6 MiB), and a low-level stroke at the base of a 3-level stack took about 10 s on the 2-vCPU VM because propagation samples two higher levels per changed sample. A faster propagation is left for later.

## D-29: `.gouge` format version 2, version 1 still reads

**Context.** Multires needs several volumes, and each volume needs its own origin (grid snapping moves the origin).

**Decision.** Format version 2 writes a header with `format`, `format_version: 2`, `gouge_version`, `name`, `symmetry_x`, `active_level` and `levels: [{res, origin, solid, blocks, masks}]`, followed by each level's sample and mask payload in order. Version 1 files (v0.1.0, v0.2.0) are read into a one-level document and rewritten as version 2. Version 2 rejects trailing bytes; unknown versions fail with a message that names the supported versions. The single-level golden hashes are unchanged, so the field math did not move.

**Why.** One version bump covers levels and origin, old files keep opening, and the reader stays a small explicit parser.

## D-30: Remesh polish options and what was not built

**Context.** Remesh needs to keep detail better and give predictable grids. The roadmap also asked for adaptive density where strokes happened, but only if it can be done deterministically.

**Decision.** Four options were added to `RemeshOptions`: `snap_grid`, `project`, `fill_holes` and `hole_limit_blocks`. Snap moves the origin to `(origin * res).round() / res` (the shape moves by at most half a new voxel; free). Project replaces each in-band sample with the signed distance to the old zero level set via up to 4 Newton steps along the old gradient (5.5 times slower without smoothing, about 12 to 15 times slower with one smoothing pass; measured zero-crossing error gain was only 9.28e-5 to 9.27e-5 world units on a lumpy sphere remeshed 96 to 40). Fill holes flood-fills Empty blocks from the padded border of the block bounding box and marks enclosed components of at most `hole_limit_blocks` blocks (default 64) solid; holes smaller than one block are not detected and no holes were found on the smooth sculpt scenes. Adaptive density was **not** built: the sparse block grid, the resampler and dual contouring all assume one resolution per level, and a deterministic multi-resolution grid would need a new extraction path. It stays on the roadmap.

**Why.** Snap and fill are cheap and predictable. Projection is implemented and tested for determinism and bounded error, and its cost and small measured gain are reported instead of overselling it. Adaptive density is documented as not done rather than faked.

## D-31: QEM decimation and partial quad-dominant output

**Context.** Exports should be lighter, and quad output should only ship if it can be described honestly.

**Decision.** `gouge-mesh::decimate` is a deterministic quadric error metric edge collapse. Each vertex carries a 4x4 error quadric; boundary vertices get two extra perpendicular planes of weight 100, interior edges touching a boundary are never collapsed, boundary edges collapse only along the boundary, and non-manifold edges are frozen. Collapse cost is the quadric error at the better of the midpoint and the two endpoints; ties break by edge id. `decimate_mesh(mesh, ratio)` clamps `ratio` to 0.01..=1 and tests check closure, volume drift under 1%, and every new vertex within 2.5 mean original edge lengths of an original vertex (about 2.4 voxels on the test sphere), plus boundary preservation on an open mesh. `quads.rs` pairs two triangles sharing an edge when the four corners form a convex, nearly planar quad with the shared edge as the shorter diagonal; leftover triangles stay triangles. OBJ and PLY write mixed 3- and 4-sided faces; STL rejects `--quads` with an error. Measured on the stone head: 89% of faces became quads undecimated, 73% after `--decimate 0.25`.

**Why.** Decimation reuses the mesh crate with no new dependency, is deterministic, and keeps open boundaries in place. Triangle pairing gives real file-size savings and real quad faces without claiming an all-quad or retopology result.

## D-32: Showcase renders for v0.3.0

**Context.** The release should show multires and remesh polish with real output.

**Decision.** `scripts/build-showcase.sh` adds `multires-low.png` (head 64 base after a low inflate stroke), `multires-high.png` (same document subdivided to 128 and 256, stone strokes at level 2) and `multires-high-after-low.png` (back at level 2 after the base edit propagated up, detail kept), all at the same camera, plus `remesh-project-plain.png` and `remesh-project-projected.png` (the coarse stone head remeshed to 0.4 mm with one smoothing pass, without and with `--project`). The two projection renders look almost identical, which matches the measured 9.28e-5 against 9.27e-5 surface distance; the measured numbers, not the pictures, carry the claim. `editor.png` is re-rendered from the v0.3.0 UI and shows the new Multires section.

**Why.** Real renders from the same script keep the showcase reproducible; where an effect is too small to see, the docs say so.

## D-33: Retopology by resample, curvature-weighted collapse and quad pairing

**Context.** v0.4.0 needs a ZRemesher-like result: a quad-dominant mesh from the active level, steered by curvature and guide strokes, with a target quad count, close to the surface and deterministic. A full remesher with explicit edge loops is a large research project.

**Decision.** `gouge_mesh::retopo_volume(&Volume, &RetopoOptions)` estimates a working resolution from the target quad count and active block count (`res = vol.res * sqrt(target_quads / (40 * blocks))`, clamped to 8..vol.res), trilinearly resamples the field there, extracts with dual contouring, then runs QEM collapse (`decimate_mesh_weighted`) to about `2 * target_quads` triangles. Collapse cost is divided by the mean endpoint weight: curved vertices and vertices near guide polylines get a low weight (kept longer). Triangles are then paired with `quad_faces`. Stats report quads, triangles, faces, quad percentage, vertices, source and retopo resolution, extracted triangle count, mean and max surface distance from the retopo vertices to the active level's zero set, open boundary edges, guide count and curvature. Options are validated (target 50..500000). Tests check determinism, closure (Euler characteristic 2, zero boundary edges), quad share >= 70% and surface distance < 0.01 on a sphere, guide sensitivity, and the weighted decimation preference.

**Why.** It ships a real, measurable, deterministic tool now and states clearly what is not there: there are no explicit edge loops, and the quad share drops on detailed surfaces (59% to 61% on the stone head). Surface distance and quad percentage are reported so the result can be judged by numbers.

## D-34: Polygroups and masks as per-block byte planes

**Context.** Polygroups are needed for masking by region and for splitting into subtools, and must survive save/load and level switches.

**Decision.** `Volume.group` is a sparse map from block coordinate to `Box<[u8; 512]>` (same layout as masks, one id per voxel, 0 = ungrouped, 1..255). Both masks and groups are stored per level, so they survive level switches and save/load. `paint_group` writes ids on band cells within the radius around each point; `fill_group` validates a seed near the surface and sets every surface cell of the active level to the group (it does not stop at painted borders); `groups_info` counts cells and blocks. Mask ops: `mask_by_group` sets 255 on matching group cells (or the inverse), `grow_mask` is 6-neighbour dilation, `shrink_mask` removes cells that are not protected together with all 6 neighbours, `invert_mask` flips 0/255, `clear_mask` empties mask blocks. Every op is undoable through a block snapshot entry. A new subdivided level starts with no masks or groups; a remesh drops them on the remeshed level and undo restores them.

**Why.** Reusing the proven mask plane layout keeps the format simple and saves only what exists. The rules are easy to state and test (see `crates/gouge-core/tests/v04.rs`).

## D-35: Subtools as a list of independent level stacks

**Context.** A document must hold several volumes, each with its own resolution, levels, visibility and material, while all existing single-volume APIs keep working.

**Decision.** `SculptDoc` owns `subtools: Vec<SubTool>` where `SubTool { name, levels, active_level, visible, material }`. The active subtool's real level stack stays in `self.levels` / `self.active_level` for compatibility; the list entry mirrors it (`stash_active()` before reading the list, `load_active()` on switch). Every subtool operation is one undo entry (`Entry::Subtools`) and level entries carry `subtool`. `merge_subtool(source)` computes the boolean union by pointwise minimum on the active level, resampling the source when its resolution or origin differs, removes the source and drops the active subtool's higher levels. `apply_split` replaces the active subtool with the kept volume and appends the new subtool.

**Why.** Keeping the active stack in place avoids rewriting the brush, history and remesh code; the mirror is small and tested (switch, undo/redo, save/load, merge, remove).

## D-36: Split by polygroup in the mesh crate

**Context.** Splitting needs the extracted triangles labelled by polygroup, which lives in `gouge-mesh`'s extraction layer rather than in core.

**Decision.** `gouge_mesh::split_by_polygroup(doc, group)` extracts the active level, labels each triangle by the polygroup of the cell at its centroid, voxelizes the selected triangles into a new subtool (`<name> · group <id>`) and the remaining triangles back into the active subtool at the active resolution (`voxelize_mesh`), then calls `doc.apply_split`. An empty group or a group covering the whole surface is an error. Both parts become single-level and lose higher levels, masks and polygroups; undo restores the source.

**Why.** It is real and simple, and its cost is stated: two triangle-soup voxelizations took 84.3 s at res 192 (347k triangles) on the VM and the cut edge is blocky. A faster region-based split is future work.

## D-37: `.gouge` format version 3

**Decision.** Header: `{format, format_version: 3, gouge_version, name, symmetry_x, active_subtool, subtools: [{name, visible, material, active_level, levels: [{res, origin, solid, blocks, masks, groups}]}]}`. Payload per subtool and level: field samples (f32), mask bytes (u8), group bytes (u8). Version 1 (flat header) and version 2 (one level stack) files open and save as version 3; version 4+ is rejected naming the supported versions; trailing bytes and truncation are errors. A single-subtool document is the old layout wrapped in a one-element list.

**Why.** One format covers single and multiple subtools without a second code path. Files grow slightly because masks and group bytes are now always written; the old versions still open.

## D-38: Export, render and editor coverage of subtools

**Decision.** `export` (CLI) and `export_mesh` (MCP) export the active subtool by default; `--all` / `"all": true` merge all visible subtools in index order (`extract_doc_mesh`, deterministic), and decimation and quad pairing run on that merged mesh. `render` and the editor viewport extract all visible subtools merged and shade them with one material (the active subtool's material in the editor). Subtool materials are stored, saved and applied when a subtool becomes active.

**Why.** Single-subtool behaviour stays exactly as in v0.3.0, multi-subtool export has a documented deterministic meaning, and the one-material limit is stated instead of hidden.

## D-39: Showcase renders and `--wireframe` / `render --retopo`

**Context.** v0.4.0 should show real retopology and subtool output. The renderer had no wireframe mode and renders only `.gouge` documents, while retopology returns a mesh.

**Decision.** `RenderSettings.wireframe` adds a line-list pipeline over the same vertex buffer (edges pulled slightly toward the camera in clip space), exposed as `gouge render --wireframe` and batch `wireframe`. `gouge render --retopo N` builds the retopology mesh of the active level with target N and renders that mesh, which makes `retopo-head.png` a real wireframe of the retopology result (target 2500). `subtool-split.png` renders only the split-off subtool (other subtools hidden) and `subtools.png` renders two visible subtools of one document merged. No polygroup colour image was made because the renderer does not shade polygroups; the docs and ROADMAP say so.

**Why.** The images are produced by the release engine from real documents and the showcase script reproduces them; no image claims a feature that does not exist.

## D-40: Polypaint stored on the grid in sparse RGB blocks; format v4

**Context.** v0.5.0 needs durable colour. The extracted mesh is derived, so storing colour only in the mesh would lose it on remesh, level switch or undo.

**Decision.** `Volume.color: HashMap<BCoord, Box<[u8; COLOR_BLOCK_BYTES]>>` stores one RGB triple per grid sample (729 per 8 x 8 x 8 block, 2,187 bytes), per level, next to the field, mask and group blocks. Unpainted cells are RGB (0,0,0); unpainted vertices use the paint base colour (0.70, 0.65, 0.57). Pure black reads as unpainted. Paint skips cells with mask >= 128 and mirrors across X when symmetry is on. `paint_color`, `fill_color`, `fill_group_color`, `clear_color` and `pick_color` are one undo entry each; remesh drops colour on the remeshed level (undo restores it); split and merge transfer colour; retopology samples source colour at its vertices; decimation averages colours on collapse. Format version 4 adds a per-level `colors` block list and RGB payload; versions 1, 2 and 3 still open and rewrite as v4.

**Why.** Colour follows the sculpt through levels, undo and save/load, unpainted files stay as small as v3 (no colour blocks), and the format bump is small and testable.

## D-41: View modes are per-vertex colours in the existing renderer

**Decision.** `Mesh` gets optional `masks: Vec<f32>` and `groups: Vec<u8>` next to `colors`. Extraction fills each only when the matching blocks exist, so unpainted exports are unchanged. `gouge_mesh::view_colors(&mesh, mode)` builds colours for `clay` (None), `painted` (base or stored colour), `mask` (blend toward 0.16, 0.42, 0.95 by mask) and `polygroup` (8-colour palette by group id); `VIEW_MODES` lists them. The renderer gains a vertex colour attribute and uses it as albedo when present. `render --view`, MCP `render_viewport.view` and the editor view switch pass the mode through.

**Why.** One shader and one mesh path draw polypaint, mask overlay and real polygroup colours with the same lighting, and `clay` stays exactly the material-only look. The mask and polygroup images are real shader output.

## D-42: Cavity mask from the discrete Laplacian of the field

**Decision.** `mask_by_cavity(threshold, invert)` computes `cavity = -(sum of 6 neighbours - 6 f) * res * 0.5` at surface-band cells and masks cells with `cavity > threshold` (inverse world units, default 1.0); `invert` masks the other surface cells. One undo entry.

**Why.** The SDF field already carries curvature information without a full mesh pass: a concave surface has a positive Laplacian of the outside-positive field scaled by resolution. The threshold is in intuitive 1/radius world units (1.0 = concave radius near 1 unit).

## D-43: Insert mesh is a transformed field min-union plus an optional join remesh

**Decision.** `insert_volume` builds the SDF of a starter shape (sphere, cube, cylinder, cone, torus, head, blob) or a voxelized OBJ on the active grid and min-unions it into the active level with the shape evaluated in the inverse-transformed local frame (position, scale to largest dimension, XYZ Euler degrees) and an optional mirrored copy evaluated at the mirrored world point. This is undo entry one. `insert_shape`/`insert_volume` with `remesh_join` then calls `remesh_with(res, project: true)` at the same resolution as undo entry two; it drops higher levels, masks, polygroups and colour on the active level, which is stated in the docs.

**Why.** A field union needs no mesh boolean, keeps a single contiguous level and is deterministic. The join remesh smooths the seam and projects detail, and a separate undo step lets the user undo only the join.

## D-44: Editor inspector split into five tabs with fixed geometry at 900 px

**Context.** In v0.4.0 every new section was appended to one scrolling inspector and fell below the fold at 1440 x 900.

**Decision.** The inspector gets a tab row: Sculpt, Paint, Topology, Subtools, Export. Each tab shows only its own controls in view. Meridian tokens, brush rail, top bar and status bar are unchanged. `--view` and `--tab` flags set the initial mode for both the windowed app and `--screenshot`. Headless input tests click the Paint tab at its fixed cell position and drag a colour stroke.

**Why.** It fixes the 900 px layout problem without changing the visual language or rebuilding the inspector.

## D-45: Layer-like morph targets are left out of v0.5.0

**Decision.** Morph targets and layers are **not built** in v0.5.0. There is no control, tool, file field or dead button for them. The ROADMAP, CHANGELOG, README and release notes say so plainly and list them for a later release.

**Why.** A correct layer or morph stack (per-layer deltas at every multires level, blending order, undo, serialization, extraction and CLI/MCP parity) is a release of its own; a half-working version would be worse than none.

## D-46: Performance work in v0.5.0 (grow_mask, voxelize) and what was left

**Decision.** `grow_mask` now builds a local map of only the blocks it may touch instead of cloning and scanning the whole block map each step, giving 79 to 117 ms per step on the res-256 sphere (v0.4.0: 550.5 ms). Split-by-polygroup voxelization now scatters triangles to target blocks in parallel and scans one band instead of two, giving 57.99 s against 84.30 s at res 192. Low-level multires propagation was not changed and stays slow. Split is still slow (over 55 s) and its cut edge is blocky; both are stated as limits.

**Why.** These two were simple local fixes with measurable wins; propagation and the split's voxelized cut need larger redesigns and were left as documented limits rather than risky rewrites.

## D-47: Offline prompt-to-shape uses a curated shape grammar, not a trained model

**Context.** v0.6.0 needs offline text-prompt blockout with no network, no key and no large weight download. The build VM is a 4-vCPU CPU-only box.

**Decision.** Use a curated, keyword-driven shape grammar in `gouge-core/src/blockout.rs` with 10 hand-built recipes (`mushroom-house`, `dragon-skull`, `round-vase`, `robot-torso`, `stone-tower`, `wooden-boat`, `old-tree`, `chair`, `table-lamp`, `creature`) and a deterministic hash-driven fallback of six abstract families. Recipes are smooth unions and smooth subtractions of ellipsoids, rounded boxes, capsules and tori, sampled directly into the sparse SDF. A seed applies a small non-uniform scale so the same prompt with different seeds changes proportions while staying recognisable.

**Why not a neural text-to-shape model.** No small permissively licensed text-to-SDF model fits in a Rust binary without new runtimes, weights and a GPU; shipping one would break the no-Python, small-binary and offline-first constraints and could not be benchmarked honestly on 4 vCPUs. A grammar is deterministic, inspectable, fast (about 88 to 168 ms for 62k to 82k triangles at res 96 on the build VM) and testable for real prompt-to-prompt difference.

**Consequences.** Arbitrary language is not understood: unknown prompts get abstract forms, and recognised prompts are coarse, smooth, seam-free volumes meant for hand sculpting, not finished assets. Tests prove the four named prompts differ in bounds, volume fraction, active blocks and silhouette IoU (under 0.62); see `crates/gouge-core/tests/v06.rs`.

## D-48: Image blockout is silhouette inflation with contrast depth, not 3D reconstruction

**Context.** A sketch or image must become a coarse volume offline from a single PNG, PGM or BMP on a CPU-only VM.

**Decision.** Decode the image, derive a foreground mask (alpha if present, else pixels differing from the border tone) and a 0..1 depth map from luminance contrast, compute a 2D chamfer signed distance, and inflate into a rounded slab: `max(sdf2d, |z| - half_thickness)` with half-thickness scaled by `depth_scale`, depth^0.7 and a rim factor over 0.14 world units. Largest image side = 1 world unit; X mirror takes the max of left/right partners in mask and depth before the distance transform; smoothing reuses the existing Laplacian passes. Format decoding is hand-written for PGM and uncompressed BMP plus the existing `png` 0.17 crate, keeping the dependency surface small.

**Consequences.** This is single-view inflation, not multi-view or monocular-depth reconstruction. Depth is a heuristic, not metric; thin islands, holes and sharp concavities are approximate; the result is a good starting blockout for brushes, not a faithful 3D scan. Tests check mask coverage, world width, thickness limit, mirror symmetry and smoothing on checked-in fixtures.

## D-49: Optional hosted provider uses Stability AI with env-only key and mock-tested request path

**Context.** Hosted providers are optional in v0.6.0. The user asked for a key-based image or text to depth/volume path that is off by default.

**Decision.** Use a single provider name, `stability`, posting a multipart request to the Stability AI stable-image core endpoint (`https://api.stability.ai/v2beta/stable-image/generate/core`) with `Authorization: Bearer <key>` from `GOUGE_STABILITY_KEY`, `prompt`, `output_format=png`, `aspect_ratio=1:1` and `seed`, via `ureq` 2 with rustls. `GOUGE_PROVIDER_URL` overrides the endpoint. The returned PNG goes through the same offline image inflater, so the hosted path adds a text-to-image step only. The key is read from the environment, never printed, logged or saved; errors name the missing env var, HTTP status or transport failure without echoing the key; responses are capped at 32 MiB. Offline is the default everywhere; the provider is never contacted unless `--provider stability` / `provider: "stability"` / the editor Hosted checkbox is chosen.

**Why Stability.** It is an image API with a documented multipart text-to-image endpoint and PNG output that fits the existing image inflater without a second model runtime. No provider account or key was available on the build VM.

**Consequences and honesty.** A live Stability call is **not verified**. Tests prove the request shape, bearer header, prompt and seed fields, PNG decoding, missing-key error, closed-port network error and that the key never appears in stdout/stderr or the saved document, against a local mock HTTP server in `crates/gouge-cli/tests/cli.rs`. If Stability changes its endpoint or form fields, the default URL or form body needs an update. Hosted image-to-volume is not offered; only local PNG/PGM/BMP images are used for image blockout.

## D-50: Blockout lives in the Subtools tab and adds a subtool with one undo step

**Context.** The editor inspector had five equal-width tabs at 1440 x 900. A sixth tab made the labels overlap in the headless screenshot (`BlockoutTopologySubtools`), so adding a tab would break the 900 px layout rule.

**Decision.** Keep the five tabs and put a **Blockout** section at the top of the Subtools tab, with prompt, optional image path, seed, resolution, smooth passes, Mirror X, Hosted (Stability), Run blockout and a result line. With no document open, Run blockout starts a new document (camera fitted, no undo entry). With a document open, it calls `add_subtool`, which is one undo step and makes the new blockout the active subtool. CLI and MCP follow the same rule: missing output document = new document; existing document = new active subtool.

**Consequences.** The Blockout controls sit with the subtool list, which is a natural home for "make a new subtool", and the tab row and 900 px layout are unchanged. The hosted checkbox is a real control but a live hosted call from the editor was not made; the CLI mock test and core provider path cover the logic.
