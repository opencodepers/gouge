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


## D-51: Morph layers are level-local deltas from an exact stored base, saved in `.gouge` v5

**Context.** v1.0.0 item 1 asks for ZBrush-style morph targets: add, select, strength, mute, remove, bake, with CLI, MCP, editor controls and a format bump that keeps older files opening. A layer's effect has to stay exact when the user slides strength back and forth, and strokes on a layer should not silently rewrite the base.

**Decision.** Each subtool keeps `layers: Vec<Layer>` with a `level`, `name`, `strength` (-1..=1), `muted` and sparse per-block deltas (`BTreeMap<BCoord, [f32; 729]>`), plus `active_layer` and `layer_bases: BTreeMap<usize, Volume>`. The evaluated level is `clamp(base + sum(effective * delta))` with `effective = 0` when muted else `strength`, always computed from the exact stored base, so strength and mute are lossless and repeatable. With a layer selected, a stroke on that level is recorded as `stroke_delta / strength` into the layer (empty, muted or zero-strength layers fall back to base recording) and is not propagated to higher levels. Non-layer edits reconstruct the base as evaluated minus the layer sum, which is approximate only where clamping occurred. Prune rules follow the level: `delete_higher_levels` prunes layers on removed levels, remesh prunes the remeshed level, split clears layers on both parts, merge keeps the merged level's layers with a refreshed base, and undo/redo rebuilds the bases. `.gouge` is format version 5: each subtool header adds `active_layer` and `layers` (deltas as sorted block coordinates) and the delta payload follows the subtool's levels; v3/v4 headers default to no layers, v1 to v4 files open and rewrite as v5. Strength, mute, remove and bake are one undo step each; select is not.

**Why level-local.** ZBrush layers are per subdivision level and the existing propagation pass moves low-frequency form into higher levels while keeping their detail; applying a layer through propagation would make strength changes re-clamp high-level detail and couple layers to grids they were not recorded on. Level-local deltas keep strength/mute exact and make the file format simple.

**Consequences and honesty.** A layer lives on one level; selecting a layer on a higher level while a stroke runs on a lower one is not possible (the layer is reported with `on_active_level: false` and recording is off). A split drops layers on both parts (stated in the result and docs). The base reconstruction after non-layer edits is approximate under clamping. Tested in `gouge-core/tests/v10.rs` (record, strength, mute, bake, remove, undo/redo, level locality, prune rules, v4 opening) and in CLI, MCP and headless editor tests.

## D-52: Split by polygroup works on the voxel grids of every level, with canonical ghost samples

**Context.** v0.5.0 split voxelized two triangle soups at the active resolution and lost higher levels, masks and groups (58.0 s at res 192). v1.0.0 asks for seconds, not minutes, with no data loss.

**Decision.** `split_by_polygroup` builds both parts directly on every level's grid. Reference level = the active level if it has the group, else the nearest level that does. On the reference level, surface-band samples (`f > -BAND`) take the polygroup of their canonical grid point and deep samples (`f <= -BAND`) get the label of the nearest surface region from a six-neighbour breadth-first walk seeded from every surface sample; selected samples keep their exact value and the other side becomes `+BAND`. Masks, polygroups and colour blocks are copied to both parts on every level. Other levels classify each grid point against the reference selected part through a dense float grid cache (`DenseField`) and keep their own field and attributes. Every shared block ghost sample (local index 8 on any axis) is filled from the canonical field `sample_grid_f`, never from the block's own possibly stale array. The cut follows the voxel-grid group boundary.

**Bugs found while benchmarking.** (1) The split loops ran `0..BLOCK` (8) instead of `0..=BLOCK` (9), so the shared ghost layer stayed at `+BAND`; neighbouring blocks disagreed at every block boundary and both parts' triangle counts were about 8x too high (42,768 became 129,028; remaining 376,460 became 2,987,306 at res 192). (2) Deep-interior labels were read from the block-local copy instead of the canonical block (`div_euclid`/`rem_euclid`), so edge samples disagreed too. Both are fixed, checked with a ghost-vs-canonical diagnostic, and guarded by a triangle-count bound in `crates/gouge-mesh/tests/v10.rs`. (The first diagnostic also showed the original node was consistent because brushes update ghosts everywhere.)

**Consequences and honesty.** 2,079.9 ms at res 192 (27.9x faster), 2,463.4 ms for a 96/192/384 stack; the two cut faces add 20.8% triangles over the source. The cut wall is a voxel staircase and the L1-style interior labelling can make the removed cap wider inside than its surface patch; layers are cleared on both parts. A smooth seam would need a different (non-grid) cut.

## D-53: Remesh carries attributes and keeps higher levels; insert join remesh inherits both

**Context.** v1.0.0 item 3: join remesh must stop dropping masks, polygroups, colour and higher levels. The join remesh and plain remesh are the same `remesh_with` path.

**Decision.** `remesh_with` no longer truncates levels above the active one. After resampling the active level, `carry_attributes` copies mask, polygroup and colour blocks to the new grid by the nearest old grid point (counts in `masks_kept`, `groups_kept`, `colors_kept`), and `propagate_delta_changed(low_before, low_after, None, high)` propagates the remesh delta into each higher level (`higher_levels_kept`). `RemeshStats.removed_higher_levels` stays for compatibility and is always 0. Layers on the remeshed level are pruned and bases refreshed; the undo entry keeps them. Merge is left as in v0.4.0 (union on the active level, target higher levels dropped) because moving the source into higher levels is a different operation.

**Consequences and honesty.** Insert cylinder + join remesh on the res-192 sphere takes 3,560.3 ms (v0.5.0: 4,706.2 ms); a 2-level test keeps 1 higher level and 45 mask, 45 group and 45 colour blocks. Attributes are carried by nearest grid point, so a mask, group or colour boundary can move by up to half a new voxel on a resampling remesh (a same-resolution projected join keeps them in place within a voxel). Colour and mask are not blended from several old points.

## D-54: Propagation visits only blocks above changed low blocks and caches the low-field patch

**Context.** v1.0.0 item 4: a base-level stroke with two higher levels took about 10 s.

**Decision.** `propagate_delta_changed(low_before, low_after, changed: Option<&[BCoord]>, high)` builds the candidate high-block set from the changed low blocks expanded by the band and ratio (or every high block when `changed` is `None`, as remesh does). For the standard grid relationship (same origin, integer ratio) it caches the trilinear low-field patch per high block with `patch_trilinear`, which replicates `sample_trilinear` exactly, instead of doing 8 sparse hash lookups per high sample; when origin or resolution differ it falls back to the full per-sample pass. `finish_stroke` and redo pass the changed coordinates.

**Consequences and honesty.** The same 3-level head base stroke takes 241 to 277 ms against about 9.1 to 9.95 s before. `crates/gouge-core/tests/v10.rs` compares the changed-block pass against the full pass block for block. A stroke that changes almost every low block gets little culling, so the speedup scales with how local the low edit is.

## D-55: Retopology adds a tangent-field loop guidance and reports honest loop and distance metrics

**Context.** v1.0.0 item 5: edge-loop support so the quad result follows loops instead of raw patches, with honest quad percentages and surface distance before and after.

**Decision.** `RetopoOptions.loops` (default true) adds `direction_field` (tangent seeds from guide tangents near guides and from the largest normal change elsewhere, 6 sign-aligned tangent-plane smoothing passes) and `quad_faces_guided`, which ranks the valid pairs of `quad_faces` by `2 * max(|u.d|, |v.d|) + 0.5 * n1.n2` and matches greedily in that order, then augments with one-step alternating paths from unmatched triangles. `trace_quad_loops` traces the straight-through graph of the quads (opposite edges) with a union-find; loops shorter than two quads are ignored and each geometric loop appears twice, so `loops = components / 2`. `RetopoStats` adds `quad_percent_baseline`, `edge_loops`, `loops`, `mean_loop_length`, `loop_quad_percent`, `mean_surface_distance_before`, `max_surface_distance_before`. `RetopoResult.faces` is the chosen face list; `write_obj_faces`/`write_ply_faces` write it for CLI, MCP and editor retopo output so exported quads equal the reported `quads`. The distance bug found during benchmarking (an already world-unit distance divided by `res` again, so all distances printed 0.0) is fixed.

**Consequences and honesty.** Measured on the stone head res 128 target 2000: 83.62% quads with loops against 87.44% plain, 433 loops, mean loop length 8.25 quads, 99.11% of quads on loops of 4+ quads; target 5000: 82.78% against 85.98%. Loop-guided pairing is 3 to 4 points below the plain greedy pairing on the stone head: augmentation recovers most quads, not all. Surface distance before and after is equal (0.0015 mean, 0.0181 max at target 2000) because pairing moves no vertices. This is loop guidance on triangle pairing, not a quad layout and not all-quad.

## D-56: Adaptive remesh density is left out of v1.0.0

**Context.** v1.0.0 item 6 asked for adaptive remesh density "if it fits without regressing anything else; otherwise say why and leave it".

**Decision.** Do not build it in v1.0.0. The sparse block format stores 9 x 9 x 9 samples per 8 x 8 x 8 cell block on a uniform grid per level. Extraction (dual contouring per block from one shared apron), the resampler (`resample_volume_opts`), multires propagation (fixed ratio per level), split (grid-level classification), retopology working resolution, and the `.gouge` v5 format all assume that one resolution per level. Local density would require a variable-resolution grid carried through all of those paths and a new file encoding, and every one of the five areas changed in this release would have to handle mixed-density blocks. That is a release-sized change with a real regression risk on the features shipped here, so it is left out and one resolution per level stays documented.

**Consequences and honesty.** Adaptive density remains on the roadmap as an open item; no controls or flags for it exist. The reason is stated in the CHANGELOG, ROADMAP, README, SPEC and this record.

## D-57: Full symmetry is one `Symmetry` transform with world-position dedupe

**Context.** v1.1.0 adds Y and Z mirror planes and radial copies around Y to the single X mirror flag. Symmetry must reach sculpt strokes, polypaint and polygroup paint, and must not change results of existing X-symmetric documents or the v0.1.0 golden hashes.

**Decision.** `Symmetry { x, y, z, radial }` in `gouge-core/src/brush.rs` produces the images of a dab (`transform(p, n, d)`): the mirror planes that are on, then `radial` rotations around the Y axis by `k * 360 / radial` degrees for `k = 1..radial`. Images whose world position is within 1e-6 units of an image already in the list are dropped. With only X on, this gives the same result as the old rule (mirror across X = 0 when `|center.x| > 1e-6`), which the golden test confirmed: an earlier 1e-4 threshold silently removed 8 dabs from the stone stroke near the centre line and failed the golden test, so the 1e-6 threshold was kept. `SculptDoc` stores `symmetry_x`, `symmetry_y`, `symmetry_z`, `radial`; `symmetry()` joins them, `set_symmetry(Symmetry)` sets all four. `paint_color` and `paint_group` expand their points through `Symmetry::images`.

**Consequences and honesty.** Radial is around Y only and capped at 32. A stroke on a mirror plane or on the Y axis is applied once, not doubled. Symmetry is a document flag and is not an undo step. The CLI `brush --radial` and MCP `apply_stroke.radial` override only that call; the document value changes only through `gouge symmetry` / `set_symmetry`.

## D-58: Lazy mouse is an anchor path computed from the stroke prefix

**Context.** Lazy mouse should keep the brush a set distance behind the cursor on a smoothed path and still reach the release point, and live editor strokes must commit the same result as one-shot CLI and MCP strokes.

**Decision.** `BrushParams.lazy` is a radius in world units. `lazy_path(points, radius, step, with_tip)` resamples the stroke polyline at fine steps of `max(0.2 * lazy, voxel, 1e-4)`, walks an anchor `lazy` behind the cursor along the path and emits a dab every `step = max(spacing * radius, 0.5 * voxel)`; when the remaining distance to the cursor is less than `lazy` (always at the end of a one-shot stroke, i.e. `with_tip`), the anchor catches up to the cursor with intermediate steps. `StrokeSession::step_stroke` calls the same function over the whole stroke so far without the tip, and `finish_stroke` calls it with the tip, so a live session and one `apply_stroke` give the same dabs. Zero lazy returns the input points unchanged.

**Consequences and honesty.** Lazy mouse smooths the dab path; it is not pen pressure and the editor draws no trailing anchor ring. A straight stroke gets no time saving, and on this VM lazy mouse made the saw-tooth benchmark faster only because it produced about 50 dabs instead of 278.

## D-59: `.gouge` version 6 adds symmetry fields with defaults, old files rewrite as v6

**Context.** Y mirror, Z mirror and radial must be saved with the document.

**Decision.** Bump `FORMAT_VERSION` to 6. `HeaderV3` gains `symmetry_y`, `symmetry_z` and `radial` (serde defaults false, false, 1), written for version 6 and read only for version >= 6; `radial` is clamped to 1..=32 on load. The reader still accepts versions 1 to 5 and the writer always writes 6.

**Consequences and honesty.** v1 to v5 files open with Y/Z mirror off and radial 1 and rewrite as v6. A file with symmetry off has the same size as in v5 apart from the version number. Binaries older than v1.1.0 reject v6 files with their supported-versions message instead of misreading them.

## D-60: Per-subtool materials travel as a per-vertex slot into a fixed shader palette

**Context.** Merged renders used one material for all visible subtools even though each subtool stores its own material.

**Decision.** `gouge-mesh::extract_doc_mesh_materials(doc)` merges visible subtools as `extract_doc_mesh` does and returns one slot per vertex (`material_index`: clay 0, stone 1, terracotta 2, graphite 3, unknown 0). `gouge-render` adds a flat `mat` vertex attribute, a `SceneMesh.materials` slice, and the four palette colours and deep colours as shader constants; when slots are present the fragment shader picks the material colour by slot instead of the single material. Vertex colour, when supplied (`--view painted|mask|polygroup`), still overrides albedo, so the behaviour of the existing view modes does not change. `render_mesh_png` passes no slots.

**Consequences and honesty.** Per-subtool materials affect renders only; OBJ/PLY export is unchanged (vertex colour carries polypaint only), the four materials have fixed colours, and the editor material swatch now also stores the material on the active subtool so the editor can produce multi-material documents. On the benchmark document a mixed three-material render took the same time as an all-clay render on llvmpipe.

## D-61: Editor polish fits the 900 px layout by replacing Mirror X and using the viewport bottom-left

**Context.** The Sculpt tab already fits at 1440 x 900 without scrolling. Adding Y/Z symmetry, radial copies, lazy mouse, camera presets and a wire toggle must keep every tab visible and clickable at that size.

**Decision.** The single Mirror X checkbox becomes a **Symmetry** row of three toggle buttons (**X**, **Y**, **Z**) and a **Radial** drag value (1 to 16, so the row fits; the engine supports 1 to 32) followed by a **Lazy mouse** slider (0 to 0.20). The camera presets (**Front**, **3/4**, **Side**, **Back**, **Top**) and the **Wire** toggle sit on the viewport bottom-left as overlay buttons at `rect.bottom() - 14 - 24`, and the control hint line moved up to `rect.bottom() - 46` so they do not overlap. Quick keys `[` / `]` (radius x0.9 / x1.1) and `,` / `.` (strength -0.05 / +0.05, clamped) are handled only when no text field has focus and with plain modifiers. The material swatch keeps its viewport preview and also calls `set_subtool_material` on the active subtool.

**Consequences and honesty.** The presets set fixed angles (not animated) and Wire toggles the existing line overlay. Radial above 16 is CLI/MCP only. The layout was checked with a headless screenshot at 1440 x 900 and a headless input test that clicks the new controls; no live window was opened on the build VM.

## D-62: Delete lower levels makes the active level the new base

**Context.** Multires levels shipped in v0.3.0, but there was no way to drop the levels below the one being edited (for example after deciding a 256 v/unit level is the new base), and the level stack could only be trimmed from the top with `delete_higher_levels`.

**Decision.** `SculptDoc::delete_lower_levels()` removes `levels[..active_level]`, renumbers the rest so the old active level is index 0, sets `active_level = 0`, and removes the active-layer selection when that layer lived on a removed level. `cut_lower_levels` returns the removed volumes, the removed layers and the old active index; `Entry::Levels` stores them with `LevelAction::DeleteLower` (and `before_active`), so undo puts the removed levels back and restores the old active level, and redo removes them again. Layers on kept levels are moved down with their level. The CLI `delete-lower`, MCP `delete_lower_levels`, batch `delete_lower` and the editor **Delete lower** button call the same method.

**Consequences and honesty.** Multi-resolution sculpting itself (subdivide, sculpt high, step down and edit the base, detail preserved on stepping back up) was already shipped in v0.3.0 and sped up in v1.0.0; this release adds the missing lower-level delete and does not re-claim the earlier work as new. The `.gouge` format stays v6. Undo keeps a full copy of the removed levels in memory until the history entry is dropped, so deleting a large stack is memory-heavy while that undo entry lives.

## D-63: The falloff curve is a 33-sample table stored in each dab

**Context.** Brushes need a custom radial weight that is fast to evaluate per sample, validated on input, and stable for recorded dabs, redo and live sessions.

**Decision.** `FalloffCurve { samples: [f32; 33] }` (`CURVE_SAMPLES = 33`, `CURVE_MAX_POINTS = 16`). `from_points(&[(x, y)])` requires 2 to 16 points with strictly increasing `x` from 0 to 1, endpoints at `x = 0` and `x = 1`, and `y` in 0..1; it interpolates them linearly into the 33 samples. `eval(t)` clamps `t` and interpolates linearly between the two nearest samples. `Falloff::Curve` reads `BrushParams.curve`, every `Dab` stores its own curve copy and `compute_block` uses `Dab::weight(t)`, so a stroke's weight does not change when the editor curve is edited later. `Falloff::weight(Curve)` without a dab falls back to the smooth table. CLI and MCP take control points (never the baked table) and validate them with the same `from_points`. The editor edits control points and evaluates them into the same `FalloffCurve` through `from_points`.

**Consequences and honesty.** The curve is a 1D radial weight: no pressure, direction or tilt, and no undo inside the curve graph. The curve is a session setting, not saved in `.gouge` (strokes are not stored). Linear interpolation of up to 16 points is slightly polygonal between points; sampling at 33 values keeps the cost equal to the preset tables.

## D-64: Clay, Trim and Polish are plane-based brushes on the SDF

**Context.** The parity list asked for at least three more ZBrush-style brushes. The engine edits a signed-distance field, so the brushes must be expressible as local field targets.

**Decision.** All three use the dab tangent plane through the brush centre (`plane = (pv - centre) . normal`) and the existing flatten offset prepass: **Clay** pulls the field toward a parallel plane shifted outward by `radius * 0.22 * strength` with blend `clamp(falloff * |strength| * 0.7 * (1 - mask), 0, 0.85)`; **Trim** moves samples toward `max(old, plane)` for positive strength (and `min` for negative) with blend `clamp(falloff * |strength| * 0.9 * (1 - mask), 0, 0.9)`; **Polish** trims toward the plane with blend `clamp(falloff * |strength| * 0.65 * (1 - mask), 0, 0.85)` and then relaxes toward the six-neighbour average with `clamp(falloff * 0.4 * (1 - mask), 0, 0.4)`. Names are `clay`, `trim`, `polish` in `BrushKind::ALL`, CLI, MCP, batch and editor; the rail icons are the existing Lucide `layers`, `crop` and `sparkles`.

**Consequences and honesty.** These are plane-based approximations of ZBrush Clay, TrimDynamic and hPolish on a voxel SDF, not a triangle-mesh topological cutter: a long stroke over a strongly curved surface cuts a series of facets following each dab's tangent plane, and Trim does not remove topology. Polish reads six neighbours per sample, so its measured stroke time is about twice a draw dab.

## D-65: Maps are baked by orthographic ray marching in world space, not from UVs

**Context.** The sculpt has no UV unwrap and no triangle mesh at bake time; the surface is the sparse SDF. A normal, AO and cavity map had to be baked from the real sculpt at a chosen resolution with progress, from the CLI, MCP and the editor.

**Decision.** `gouge-core/src/bake.rs` traces one orthographic ray per output pixel from one of six axis-aligned views (`front`, `back`, `right`, `left`, `top`, `bottom`), starting at the ray's entry into the padded allocated band. It sphere-traces the field with a per-row cached block sampler (step `0.85 * f`, at least `0.25` voxel near the surface, `1.8 * f` where the field is clamped at `BAND`), takes one Newton step to the zero level set, and computes: the normal from central differences (one voxel) of the field; AO from 12 golden-angle hemisphere directions (configurable 1..=64) sampled at geometrically spaced distances (6 by default, 1..=16) up to `ao_radius_voxels` voxels, where a sample is blocked when the field is closer than the ray height (saturating at `+-BAND`) and weighted down with distance; cavity from the six-axis Laplacian at `cavity_radius_voxels` voxels as `0.5 + 0.5 * lap * 6`. Rows are split across threads; every pixel is a pure function of the volume and options. Output is 8-bit PNG (`normal.png` RGB `n*0.5+0.5`, `ao.png` and `cavity.png` grey), miss pixels black, no alpha, deterministic +-0.5 step dither on grey maps. The editor runs the same `bake_volume` on a worker thread with atomic row progress.

**Consequences and honesty.** This bakes the active multires level only, in a square framing of the whole bounding box, one view per file: it is not a UV atlas, has no tangent basis and no high-to-low transfer. Coverage on the stone head front at res 128 is 31.2%. AO is a local horizon estimate and is subtle on shallow creases; cavity is single-radius and shows contour rings on smooth low-resolution shapes. The cached sampler and the band step were added after the first measurement (17.6 s at 1024 px), bringing the 1024 px three-map bake on the stone head to 6.7 s on 2 vCPUs; both numbers are in PERFORMANCE.md.

## D-66: Soft masks, five falloff buttons and the bake panel keep the 900 px editor layout

**Context.** The Sculpt tab already fits at 1440 x 900 with four falloff buttons, and the Export tab must gain a bake panel with resolution, view, maps, folder, button, progress and results without breaking the layout.

**Decision.** `blur_mask(steps)` runs 1 to 16 passes of a 6-neighbour box filter directly on the raw mask bytes of the active level (undoable), and `mask_all()` sets 255 on every surface cell. Every brush already scales by `1 - mask`; the mask brush now uses `Dab::weight` so it follows the falloff curve and blurred masks. In the editor the Falloff row uses a new `compact_segment_button` (11.5 px text, 12 px horizontal padding, 40 px minimum width) so five buttons fit the 268 px inspector column; the curve graph (78 px) is shown only when **Curve** is selected, so the default layout and old click coordinates are unchanged. The **Bake maps** panel sits at the top of the Export tab, with 512/1024/2048, six view buttons (`horizontal_wrapped`, two rows), three checkboxes, a folder text field with a picker, the action button, an egui `ProgressBar` and percent while `bake_running`, and value rows for the last bake.

**Consequences and honesty.** The curve graph has no undo and no snap-to-grid. The five-button row does not use the standard `segment_button` width, so its hit targets are slightly narrower (40 to 50 px). The editor was checked with release-build screenshots at 1440 x 900 and a headless input test; no live window was opened on the build VM.

## D-67: UV unwrap is seam-by-angle charts flattened with LSCM, and failed solves are cut

**Context.** v1.3.0 needed a UV layout from extracted Gouge meshes: deterministic, without new heavy dependencies, measurable, and good enough that UV bakes and OBJ UVs are usable on sculpts.

**Decision.** `gouge-mesh/src/uv.rs`. Interior manifold edges whose dihedral angle exceeds `UvOptions.angle_deg` become seams; charts grow over the remaining edges. Topology that cannot flatten (closed charts, handles, multi-hole charts), charts over 8,000 triangles and charts whose flatten fails are split with a plane through the centroid along the longest bounding-box axis and solved recursively up to 12 levels deep. Disk charts are flattened with Least Squares Conformal Maps: two linear equations per triangle, normal equations assembled as sparse symmetric rows, solved with IC(0)-preconditioned conjugate gradients (CGLS when the factorisation is not positive definite), warm-started from a planar projection, two farthest boundary vertices pinned. Islands are rotated to their minimum-area rectangle and shelf-packed into `[0,1]^2` with one binary-searched uniform scale and `padding_px` spacing. Stats are area-weighted: mean and maximum per-triangle angular distortion `s1/s2 - 1` from the singular values of the UV Jacobian (triangles with world area <= 1e-10 or UV area <= 1e-12 are left out), texel density `atlas_size * sqrt(uv_area/world_area)`, coverage, counts, ms.

**Consequences and honesty.** The first version fell back to a planar projection whenever the solve failed; on the res-64 head (46,856 triangles) that left 4 fallback islands and a maximum distortion of 654.2, and the planar projection of curved chunks caused the worst islands. Cutting failed charts in two instead (and excluding sub-area slivers) gives 56 islands, 0 fallbacks, mean 0.0078 and max 0.1959 at the same scale of time (629 ms release vs 665 to 728 ms before; the extra 33 small islands cost nothing measurable). The cost is a higher island count and small fragments on sharp details. Unwrap is automatic only: no manual seams, no island editing, no UDIM, and LSCM is conformal rather than area-preserving (texel density 337.8 to 426.2 px/unit, 52.3% coverage on that mesh).

## D-68: UV layouts live per subtool in `.gouge` format version 7 and are tied to the mesh

**Context.** Unwrapping is expensive enough (0.6 s on 46k triangles) that the layout must survive save/open and be shared by the CLI, MCP, editor and export paths.

**Decision.** `SubTool.uv: Option<UvLayout>`. Format 7 appends the layout per subtool after the layer payload as `u16` quantised `(u, v)` pairs in mesh corner order, and writes the statistics in the JSON header; files without UVs have the same layout as under v6 apart from the version. `set_uv_layout` and `clear_uv_layout` are undo entries (`Entry::Uv`). The layout is keyed to the mesh triangle count: when the active level's extracted mesh no longer has that triangle count, UV bake and UV export report the layout as out of date and refuse until it is unwrapped again; the stored layout itself is never deleted by sculpting.

**Consequences and honesty.** One layout per subtool (active level's mesh); no per-level layouts. Quantising to `u16` gives 1/65535 atlas precision, far below a texel at any allowed atlas size. Exporters other than OBJ (PLY, STL) do not carry UVs; the OBJ writer emits `vt` and `f v/vt/vn` (no material or texture files).

## D-69: UV-space baking rasterises the UV layout and shades the field; EXR/PNG16 are written in-house

**Context.** The v1.2.0 bake projected six views in world space. A real texture pipeline needs maps through a UV atlas, tangent-space normals, curvature/thickness/colour and float outputs, without adding an image crate for EXR.

**Decision.** `gouge-mesh/src/uvbake.rs` builds a uniform grid over UV space to find candidate triangles per pixel, rasterises each triangle with barycentrics and shades the interpolated surface point against the sparse field through the now-public `FieldSampler`: normal in the per-triangle UV tangent frame (tangent and bitangent from UV derivatives) or world space, AO with the v1.2.0 hemisphere sampling, cavity with the v1.2.0 Laplacian, curvature `kappa = lap / (2|grad|)` encoded `0.5 + 0.5*clamp(kappa*r*2,-1,1)` (convex brighter), thickness by an inward march along `-normal` with bisection at the exit, colour by barycentric polypaint. Uncovered pixels get `padding` 4-neighbour dilation passes. Rows are parallel and bit-identical for any thread count. `gouge-core/src/imageio.rs` writes PNG 8/16-bit through the existing `png` crate and uncompressed half-float RGB OpenEXR (`B`, `G`, `R` channel planes) by hand, and decodes EXR for tests and tools. `BakeFile` carries `data: Vec<u8>` and `format`; `write_bake_files` takes a slice. The world bake is untouched behind `--space world`.

**Consequences and honesty.** Tangent normals use per-triangle tangents, so curved surfaces show some faceting compared with smoothed vertex tangents. There is no cage or high-to-low transfer: the bake shades the active level's own mesh. EXR is half-float, scanline, uncompressed RGB only (scalars replicated to RGB); there is no 32-bit float option, no alpha and no tiling. Curvature/AO are single-scale estimates and thickness is capped at the march length. Curvature, thickness and colour exist in UV space only; the world bake stays normal/AO/cavity.

## D-70: One Bake maps panel for both spaces, with per-map resolution

**Context.** The Export tab already had a working world-bake panel at 1440 x 900 (six views, three maps). UV baking adds a space, a format, a normal space, three more maps, a free resolution and per-map overrides.

**Decision.** The panel gains Space (World / UV), Format (PNG 8 / PNG 16 / EXR), Normals (Object / Tangent; UV only), checkboxes for Normal, AO, Cavity, Curvature, Thickness, Colour, a drag value for resolution 16 to 4096 with 512 / 1024 / 2048 quick buttons, and a per-map resolution grid (0 = default, UV only). View buttons appear only in world space. The status line names the space and format, the map count, time and pixel coverage, and lists each file with its byte size. PNG 16 was named `PNG 16` in the UI and `png16`/`--format png16` on the CLI; EXR is `exr`. The last panel check on the res-64 head: six maps at 256 px in 679 ms (UV layout, PNG 8, release binary, llvmpipe VM).

**Consequences and honesty.** The resolution row first used five segment buttons; 4096 clipped at the inspector width, so 4096 is reachable through the drag value and the row shows 256 [value] 512 1024 2048. UV bake refuses stale layouts and documents without UVs, both in the CLI/MCP and the editor (status message). Only the active level is baked.

## D-71: Sculpt layers are cards; Subtools, Layers and Blockout share the Subtools tab

**Context.** Layers existed since v1.0.0 as one-line rows (select, mute, bake, remove). v1.3.0 asked for named layers with mute, reorder, opacity and a full-quality UI, while the Subtools tab already held Subtools and Blockout and must still fit 1440 x 900.

**Decision.** `SculptDoc::rename_layer(index, name)` (trimmed, non-empty, no-op when unchanged) and `move_layer(from, to)` (0-based, selection follows the layer, redo re-applies in order) are layer-list history entries (`Entry::Layers` snapshots), so undo restores the list and the level as one step. `set_layer_strength` remains the opacity setter (0..1 in the slider, -1..1 by API). The editor draws each layer as a card with selection badge, mute, up, down, bake and trash Octicon buttons, an inline rename field, an opacity slider and an actions row **Add layer** / **Base** / **Bake all**. Tab order: Subtools, Sculpt layers, Blockout. **Run blockout** moved to the right of the Blockout section header so it stays visible without scrolling.

**Consequences and honesty.** The card list has no drag-and-drop reorder (buttons only) and no multi-select. Layer names are plain text. The existing pointer tests for Blockout, Add layer and symmetry now read rectangles the editor records (`EditorApp::control_rects`) instead of hard-coded pixels, because the six-tab grid and the cards moved those controls.

## D-72: The editor uses GitHub Primer tokens for dark and light themes

**Context.** The editor UI used a hand-written dark "Meridian" look. The brief asked for GitHub Primer light and dark at full quality.

**Decision.** `theme.rs` is a set of token functions (`bg`, `surface`, `surface_2`, `surface_3`, `line`, `line_strong`, `text`, `muted`, `faint`, `brand`, `on_brand`, `success`, `warning`, `danger`, `info`, `primary`, `primary_hover`, `on_danger`, `alpha`) ported from `@primer/primitives` for `ThemeMode::Dark` and `ThemeMode::Light`; all former `theme::CONST` uses became function calls. `theme::setup/apply` install an egui `Visuals` built from those tokens (4 px spacing scale, Primer corner radii, button and input fills, focuses). A top-bar sun/moon button toggles and repaints; `gouge-editor --theme dark|light` selects the mode at start and for screenshots; the renderer takes `RenderSettings.light_background` for a light backdrop and floor, and the app render key includes it so toggling re-renders. The UV view and the screenshot background take the active tokens too.

**Consequences and honesty.** The tokens are a curated port of the Primer scales (dark and light), not a generated file from the npm package. Fonts stay Inter and JetBrains Mono. The theme is session state, not saved in `.gouge`. Light-theme screenshots are checked at 1440 x 900 through the headless screenshot path; no live window was opened on the VM.

## D-73: Octicons replace Lucide as tinted 64x64 masks, rasterized without native dependencies

**Context.** The brief requires Octicons only, never typed glyphs or emoji. The sandbox has no system cairo usable from Python, so an SVG rasterizer that shells out to cairosvg was not possible.

**Decision.** 44 unmodified 16 px Octicons SVGs are committed under `crates/gouge-app/assets/octicons/svg/` with their MIT licence. `scripts/gen-octicons.py` is a small pure-Python rasterizer (paths with lines, cubics, arcs and even-odd/nonzero fill rules, supersampled coverage) that writes white straight-alpha 64x64 RGBA PNGs to `assets/octicons/png/`; `--check` verifies the PNGs match the SVGs. `icons.rs` embeds the PNGs, decodes one per name on first use, caches an egui texture and draws it tinted with `Color32` (Octicons are filled shapes; `stroke_px` is accepted and ignored). Legacy names used by older call sites (`brush`, `eraser`, `layers`, `folder-open`, `trash-2`, `crop`, `palette`, ...) map to Octicons through `ALIASES`; `names`, `has_icon` and `icon_image` expose the set.

**Consequences and honesty.** Rasterization is done at build-commit time, not at runtime; icons are not vector-perfect at arbitrary scale beyond 2x but are crisp at the 64 px source for 16 to 24 px UI use. 44 icons cover the UI roles; some Lucide names were aliased to the closest Octicon rather than a semantic equivalent. The `--check` script needs only Python 3 and zlib/struct.

## D-74: Measured pass on unwrap quality; tests use recorded control rectangles

**Context.** A measured pass was asked for (profile, fix the biggest cost, before/after table, machine named). Profiling the res-64 head unwrap showed the visible defect was quality, not speed: 4 planar fallback islands with distortion up to 654.

**Decision.** Three changes in `gouge-mesh/src/uv.rs`: (1) a failed LSCM solve on a chart larger than 32 triangles is cut with a plane and the halves are re-solved instead of keeping a planar projection; (2) the chart-cut recursion limit went from 5 to 12 so large head charts are split enough for the solves to succeed; (3) triangles with world area <= 1e-10 or UV area <= 1e-12 are excluded from the distortion mean/max (their angle distortion is undefined). Before/after on the res-64 head (46,856 triangles, 1024 atlas, release binary): islands 23 -> 56, fallback islands 4 -> 0, mean angular distortion 0.1188 -> 0.0078, max angular distortion 654.2205 -> 0.1959, coverage 52.2% -> 52.3%, unwrap time 665 ms -> 629 ms. Both measurements are from the same VM (Linux 7.0.0-38-generic x86_64, 2 vCPUs of AMD Ryzen 7 3800X, 3,910 MiB RAM, llvmpipe LLVM 20.1.2, no display).

**Consequences and honesty.** The time change is within run-to-run noise on the shared VM; the pass bought quality, not speed. Island count rose (more, smaller charts), which slightly increases draw calls in UV views and the number of entries in island lists. For deterministic pointer tests the editor records a few control rectangles each frame (`control_rects`); tests click the centre of the recorded rectangle, so layout spacing changes no longer break the Blockout, Add layer and symmetry click tests.

## D-75: Curves are stored cubic Hermite splines with per-point handles and brush settings

**Context.** v1.4.0 adds curve sculpting: draw a spline on the surface, sculpt along it, edit its handles. A curve must survive save/load and be editable point by point.

**Decision.** `SplineCurve` stores 2..=64 world-space control points, each with a position and in/out handles relative to the point (zero = automatic). Segments are cubic Hermite splines; the tangent on a side with a zero handle is the Catmull-Rom tangent from the neighbouring points (one-sided at open ends, wrapped when closed). Each curve carries its brush settings (brush, radius, strength, falloff, spacing, samples). Stored per subtool in `.gouge` format version 8 (header JSON only, no payload change). `add_curve`, `edit_curve`, `remove_curve` and `apply_curve` are undoable (`Entry::Curves`); `apply_curve` is one stroke: sample, snap to the surface, run the curve's brush along the whole path with the document symmetry.

**Consequences.** Curves do not change the mesh topology, so they survive remesh, level changes and sculpting; they move with the subtool. Handle edits are free-form in world space and the samples snap to the surface at apply time, so a curve drawn on one shape can be re-applied after a remesh. Limits: no curves on a hidden subtool, no Python-style curve stroke types (the brush set is the 11 core brushes minus the two mask brushes), no snapping of control points to the surface during edits.

## D-76: Dynamic topology refines the active level in place instead of a separate adaptive grid

**Context.** The parity list asked for dynamic topology: brush adds or removes detail on the fly without losing sculpt layers. The block grid, resampler and dual contouring assume one resolution per level, and adaptive density was explicitly not built (ROADMAP v0.3.0).

**Decision.** When dynamic topology is on and a stroke's brush radius covers fewer than `min_radius_voxels` voxels at the active resolution (`radius * res < min_radius_voxels`), the active level is refined in place before the first dab: resolution doubles per step, up to `max_steps` steps and `max_res`. The refinement resamples the active field (projected), trilinearly resamples the sculpt layers of the active level (deltas divided by the scale factor so they stay in voxel units), carries masks, polygroups and colour through, and removes higher multires levels exactly like a remesh. It is one undoable `Entry::Levels` + `LevelAction::Refine`; redo re-runs the refinement. Strokes report `dyn_topo_steps` and `dyn_topo_res`.

**Consequences.** This is automatic in-place refinement of the whole active level (twice the resolution everywhere), not adaptive density: one fine stroke on a res-64 head at radius 0.03 refines twice to res 256 and costs about 0.8 s on the build VM (the refine plus the stroke). Layers on the active level survive and stay editable; higher levels are lost (undo restores them). No holes are carved by removing material: the level's blocks stay wherever the refined surface passes.

## D-77: Mask-aware deformation uses a blurred soft mask; unmasked cells keep the exact old path

**Context.** Masking existed since v0.4.0 but Grab and Pinch skipped masked cells with a hard threshold and Draw blended only at the centre, so mask edges produced hard seams in a deformation.

**Decision.** Grab and Pinch weight their displacement by a 7-point blurred mask (`soft_mask`), giving a smooth falloff into protected areas. Draw scales its push by `(1 - mask)` at the dab centre. When no cell in the dab has a non-zero mask, the original formulas run unchanged, so the golden field hashes stay identical.

**Consequences.** Soft falloff across mask edges for the three brushes that move material the most. Inflate, Smooth, Flatten, Clay, Trim and Polish keep the hard cell skip (mask >= 128 cells are not written). The mask stays a grid cell mask (0..255), not a per-vertex weight.

## D-78: Mask maps go through the UV layout as an 8-bit greyscale PNG

**Context.** Masks were internal grid data. Users want to paint or edit a mask outside Gouge and bring it back.

**Decision.** Export rasterises the mesh in UV space and writes `mask.png` (8-bit grey, `res` square, 255 = masked), sampling the mask of the grid cell nearest to each texel's surface point (crisp edges, no blur from interpolation), with one edge-bleed pass for uncovered pixels. Import reads 8-bit grey or RGB (red channel) and maps each covered texel to the nearest grid cell (strongest value wins). Because a painted mask covers the whole grid band around the surface, imported cells grow through the band into cells no texel claimed but stop at cells within one step of an unmasked claim; zero texels set their cells to 0. Both sides use the saved UV layout and refuse a missing or stale one with a message. Import is one undo step (`paint_mask_cells`).

**Consequences.** A cavity mask on the head res 64 exported at 1024 px and imported into a cleared copy gives a slightly fuller shell (44,513 protected cells in 297 blocks against 39,529 in 477 before; the export re-renders with the same 18,440 byte PNG because the surface cells are identical). The mask is tied to the mesh and its UV layout: after re-unwrapping or remeshing, import the PNG into the new layout and re-check the fit. No mask maps for world-space projection (UV only) and no 16-bit PNG.

## D-79: Material preview derives cavity and curvature from the mesh vertices, not the voxel field

**Context.** The four materials shade from fixed palette colours, so a material render does not visibly react to sculpt detail.

**Decision.** `mesh_cavity_curvature(&Mesh)` computes a per-vertex cavity (how far the vertex sits below its one-ring average along the normal, 0..1) and curvature (mean curvature signed by the normal, 0..1) on the CPU when the renderer uploads the mesh. With `RenderSettings.preview` on, those two values are extra vertex attributes and the fragment shader darkens creases (`cavity * cavity_strength`) and brightens ridges (`curvature * curvature_strength`). With preview off nothing extra is computed and the output is unchanged.

**Consequences.** The preview follows the extracted triangle mesh, so it works at any resolution and after any brush, curve or refine, with no bake step or UVs. It is a local, single-scale shading cue on the four materials, not a PBR material and not a replacement for the UV/world bakes. Cost on the build VM (llvmpipe, head res 128, 1024 x 1024): 20.6% of pixels differ from the plain render with cavity 0.8 and curvature 0.8; the render time change is within llvmpipe noise (plain 328 ms against preview 266 to 394 ms).

## D-80: `.gouge` format version 8 adds curves and dynamic topology to the header only

**Context.** Curves and the dynamic topology setting must persist in the project.

**Decision.** Format version 8. The JSON header gains `dyn_topo` at the top level and `curves` per subtool; the binary payload is unchanged from version 7. Files from versions 1 to 7 open with dynamic topology off and no curves and rewrite as version 8. A file with no curves and dynamic topology off has the same layout and size as under version 7 apart from the version number.

**Consequences.** No migration code; defaults fill missing fields. Unknown future versions fail with the supported range (1 to 8).

## D-81: Hard-surface brushes are field edits with explicit planes, not post-mesh tools

**Context.** Hard-surface work needs flat facets, exact cuts and curves clipped by a plane. A mesh-space boolean would not undo with the field, would not work with masks or symmetry, and would lose the resolution of the active level.

**Decision.** Six new `BrushKind` values edit the field in `compute_block`: hPolish, Planar, Trim outer, Trim inner, Flatten by plane and Clip curve. Planar captures its tangent plane once at stroke start (`Dab.plane`) so every dab of the stroke pulls to the same plane. Clip curve fits one plane to the stroke path (Newell normal over the sampled points) and cuts the field to one half-space; the sign of strength picks the side. The clip has no dabs: the stroke entry stores only the before/after block snapshots and the same cut propagates to higher multires levels, so undo and redo replay it in one step.

**Consequences.** All six run in the viewport, CLI batch and MCP, follow masks and the hard cell skip, and cost about the same as existing brushes. Clip curve needs at least three non-collinear path points and does not use dynamic topology. Planar's plane lives in the stroke session; stored dabs carry their own plane so redo is identical.

## D-82: Deformers are per-subtool non-destructive modifiers applied at extraction

**Context.** Bend, twist, taper and squash should stay editable and undoable without rewriting the voxel field until the user bakes.

**Decision.** `SubTool.deformers: Vec<Deformer>` (kind, axis, strength -1..=1) is evaluated around the volume bounds (`DeformFrame`) with closed-form forward maps and inverses (`gouge-core/src/deform.rs`). The field stays untouched; `deform_mesh` moves the extracted vertices in the viewport, exports, renders, CLI `info` and MCP `triangles`. Undo entries store the before/after list (`Entry::Deformers`). Bake resamples the active level at `inverse_deform_point` of each grid point via `sample_world`, records a subtool snapshot, drops higher levels and clears the list.

**Consequences.** Deformers are cheap to edit (list change only) and exactly reversible through save/open in format v9. Editing a deformer does not re-extract until the next request; the viewport worker applies the list to the new mesh. Bake costs one resample of the active level and loses higher levels (undo restores). The inverse of bend is closed form for |k| >= 0.001 and a small-angle series below that, tested to 3e-3 world units.

## D-83: Shell extraction builds a back surface from selected surface cells

**Context.** Users want a separate shell from a masked or painted region with a chosen thickness and smoothness.

**Decision.** `build_shell` takes the surface cells of the selected region (mask above zero, polypaint, or either), keeps the original outer surface over them, adds a back surface `thickness` world units below it and smooths the region wall with 0 to 4 Laplacian passes. The shell is a new subtool made active and is removed by undo. Empty regions are an error.

**Consequences.** The shell is a real volume that can be sculpted, exported and remeshed. Thickness is exact after smoothing only where the wall is wider than a voxel; below that the thickness check reads 0 at low resolution. The shell does not inherit masks, colour or layers from the source.

## D-84: The thickness check marches inward along the gradient normal and reports connected thin regions

**Context.** Thin walls are hard to spot on a voxel sculpt; a check has to give numbers and regions the user can act on.

**Decision.** For every surface cell (`|f| <= 0.75` voxel) the check takes the gradient normal, steps inward until it enters the solid, measures to the exit (bisection over 12 steps) up to `min_thickness`, and compares the Laplacian curvature against `cavity_threshold`. It reports cells checked, thin cells and percent, cavity cells, thin-and-cavity cells, minimum and mean measured thickness, and 6-neighbour connected thin regions (largest first). With `mark` the thin cells become a protection mask as one undo step.

**Consequences.** The check is a single-ray estimate: it does not find internal voids, holes or self-intersections, and thin walls below one voxel read as 0 at low resolution. It runs on the active level only.

## D-85: `.gouge` format version 9 adds per-subtool deformers to the header only

**Context.** Deformers must survive save and open.

**Decision.** Format version 9: each subtool header gains `deformers`; the binary payload is unchanged from version 8. Versions 1 to 8 open with no deformers and rewrite as version 9.

**Consequences.** No migration code; defaults fill missing fields. The supported range is 1 to 9.

## D-86: The new tools sit in two inspector tabs in a two-row grid so nothing is below the fold at 900 px

**Context.** The requirement is full quality UI: Primer tokens, light and dark, Octicons only, real tooltips, and nothing hidden below the fold at 900 px.

**Decision.** The inspector tab grid becomes 4 columns by 2 rows: Sculpt, Paint, UV, Topology / Deform, Shell, Subtools, Export. The Deform tab holds kind, axis and strength controls, add/update, the deformer row list (select and remove), bake and clear. The Shell tab holds region, thickness (units and mm), smooth, extract and the result line, then minimum thickness, cavity threshold, mark, check and the report. Both use existing theme tokens, Octicon icons (`sparkle`, `tab`, `zoom-out`, `zoom-in`, `split-view`, `square`, `check`, `plus`, `trash`, `download`, `shield`, `package`) and hover tooltips. The brush rail grows to 17 buttons.

**Consequences.** All controls of both new tabs and the 17-brush rail are inside y 70..855 at 1440 x 900 without scrolling; `crates/gouge-app/tests/v15.rs` clicks every new control with real pointer events and asserts the rectangles. Existing tests that clicked old tab coordinates now read the recorded tab rectangles. Showcase screenshots of the new tabs use 1440 x 900.

## D-87: Clip curve gets a dab-based Stroke mode next to the whole-solid Plane mode

**Context.** v1.5.0 Clip curve cut the whole solid from one fitted plane and skipped dabs and dynamic topology, so a user could not trim a swath along a curved stroke or use it on a refined grid.

**Decision.** `ClipMode::{Plane, Stroke}` in `BrushParams.clip_mode` (default Plane), exposed as `StrokeSpec.clip_mode`, CLI `--clip-mode`, batch and MCP `clip_mode`, and the Sculpt tab Cut row. Stroke mode runs the normal dab pipeline: the snapped path is dabbed at the normal spacing, `fit_clip_plane` fits one Newell plane to the whole path and each dab carries its plane; `compute_block` cuts the half-space on the strength-sign side inside the dab radius with weight `fall * (1 - mask)`. Symmetry mirrors and rotates the plane for each image, the stroke keeps its dab list for redo, dynamic topology runs and layers are resampled. The live preview ignores an incomplete collinear path while the mouse is down; `apply_stroke` validates the path first.

**Consequences.** Plane mode is unchanged and still has `dabs: 0` and higher-level snapshots. Stroke mode cuts only inside the dab radius along the path (a swath on one global fitted plane), not a mesh boolean or a split. No format change: clip mode is a stroke parameter.

## D-88: Bake resamples every multires level instead of dropping higher levels

**Context.** v1.5.0 `bake_deformers` dropped higher levels like a remesh, so baking deformers lost multires detail.

**Decision.** `bake_deformers` resamples the active level and every higher level on its own grid through `inverse_deform_point`, resamples active-level layers on affected levels through `delta_sample`, updates layer bases and clears the deformer list in one subtool snapshot. `DeformerBakeStats` reports `levels_baked`, `higher_levels_kept` and `layers_resampled`.

**Consequences.** All levels survive a bake. A bake is still a grid resample of the field: detail finer than a level's voxel size is lost and the baked mesh differs slightly from the live deformed mesh; the bend inverse stays a small-angle series below strength 0.001. Undo restores levels, layers and deformers.

## D-89: Shell extraction copies attributes on the shell band, opt-out

**Context.** A shell extracted from a masked or painted region lost its mask, colour, polygroups and layers, so users had to repaint them.

**Decision.** `ShellOptions.copy` defaults to true. `build_shell_full` copies mask, colour and polygroup cells onto the shell band cells (`|f| < BAND`) and resamples active-level layer deltas onto the shell grid, clamped to the band. `add_subtool_with_layers` adds the subtool and its layers in one undo step. `ShellStats` reports `copy`, `masks_copied`, `color_cells`, `groups_copied`, `layers_copied`. Editor toggle **Copy attributes**, CLI `--no-copy`, batch and MCP `copy` opt out.

**Consequences.** Copied masks protect the matching band cells; Mark thin cells on a shell copied from a fully masked source reports thin cells but adds no new mask blocks because those cells are already masked. UV layouts, curves and deformers are not copied; layers are the source's active-level layers only.

## D-90: Thickness check traces several cone rays and reports void cells

**Context.** The v1.5.0 check traced one normal ray, so a thin spot off the normal or a hollow wall with solid behind it could be missed.

**Decision.** `ThicknessOptions` gains `rays` (1..=9, default 5) and `cone_deg` (0..=60, default 30). The normal ray plus `rays - 1` rays on the cone are traced (deterministic azimuths); the reported thickness is the minimum over rays. `inward_ray` keeps marching after leaving the wall and flags a void when it re-enters solid. `ThicknessReport` adds `rays`, `cone_deg` and `void_cells`; validation rejects out-of-range values. Editor Shell tab has Rays and Cone fields and the report line shows rays, cone and void cells.

**Consequences.** The default check is slower than a single ray and reports at least as many thin cells. Because cone rays are local, a grazing ray on a curved thin shell can leave the wall and hit the same shell again, so `void_cells` can be non-zero on a closed sphere shell; it is a re-entry counter, not a watertight test. `--rays 1 --cone-deg 0` reproduces the v1.5.0 single-ray check.

## D-91: Format stays version 9 in v1.6.0

**Context.** v1.6.0 adds clip mode, bake stats, shell copy and thickness options, all of which are operation parameters or results.

**Decision.** No new persisted document state is added. `.gouge` format version stays 9 and the payload is byte-for-byte unchanged.

**Consequences.** v1.5.0 and v1.6.0 files are interchangeable; no migration code.

## D-92: `.gouge` format version 10 adds selection blocks, UV sets, an active set and painted seams

**Context.** v1.7.0 adds per-cell lasso selection, several UV sets per subtool, an active set that export and baking use, and manual seam segments. All of them must survive save and open, and old files must keep loading.

**Decision.** `FORMAT_VERSION = 10`. Each `LevelHeader` gains `selection: Vec<[i32; 3]>`; the payload writes 729 `u8` selection weights per selection block in sorted block order after the colour blocks, like masks and groups. `SubToolHeader` gains `uv_sets: Vec<UvHeader>`, `active_uv_set: usize` and `seams: Vec<[[f32; 3]; 2]>`; the payload writes each set's quantised `u16` pairs in set order after the layer deltas. The old single `uv` field is still read for v7 to v9 files as one set 0 with active index 0. The reader accepts versions 1 to 10 and rewrites as 10; versions 1 to 9 get defaults (empty selection, one or no UV set, no seams). `active_uv_set` is clamped to the set count on load. `Entry::Uv { before, before_active, after, after_active }` and `Entry::Seams` make set edits and seam edits undoable.

**Consequences.** Old files open and rewrite as v10 with no user action. v1.7.0 files cannot be opened by older Gouge builds (the version error names 1 to 10). A file without selection, seams or extra sets grows only by the new header fields (selection list empty, one set stored under `uv_sets` instead of `uv`). Deterministic output is unchanged.

## D-93: Cage baking casts one ray along the low normal from a fixed envelope, with a BVH for high meshes

**Context.** Normal maps from the field-resample bake only describe the active level's own smooth surface. Real sculpt users want detail from a higher level (or a separate high mesh) on a lower, UV-mapped mesh.

**Decision.** `CageBakeOptions { resolution, map_res: [u32; 3], envelope (0..=2, default 0.05), normal, ao, curvature, format, ao_directions, ao_steps, ao_radius_voxels, curvature_radius_voxels, padding, select_only }` and `CAGE_MAP_NAMES = ["normal", "ao", "curvature"]`. `CageHigh::{Volume(&Volume), Mesh(&Mesh)}`. For every covered texel the ray starts at `p_low + n_low * envelope` along `-n_low` and stops after `envelope * 2 + high_diagonal`. A high level volume is sphere-traced and refined with one Newton step; a high mesh is intersected against a binary BVH and returns the first hit's geometric normal. The high normal is written in the low mesh's smoothed per-vertex tangent frame. AO and curvature are measured on the high field at the hit point; a high mesh refuses them with "a separate high mesh supports the normal map only". A missed ray leaves the texel uncovered. The field-resample bake stays as `space: "uv"`; the editor's Mode row labels the two **Field resample** and **Cage high-to-low**.

**Consequences.** No edited cage mesh, no both-direction search, no normal smoothing across the high mesh; uncovered texels on deep cavities with a small envelope. Envelope, map selection and high-source range are validated up front. The cage bake shares the UV rasteriser, tangent code, padding and file writers with the UV bake, so the two modes produce the same file names and formats.

## D-94: Smoothed vertex tangents keyed by vertex and UV position replace the per-triangle tangent frame

**Context.** Tangent-space normal maps from v1.3.0 used the UV derivatives of each triangle, so curved surfaces showed facets in the normal map even when the mesh was smooth.

**Decision.** `uvbake.rs::build_tris` accumulates per-triangle UV tangents and bitangents per `(vertex index, quantized uv)` key, weighted by triangle face length, and orthonormalises the accumulated tangent against the vertex normal. A vertex on a UV seam has one key per side, so tangents do not average across seams. `Tri` stores `t` and `bt` per corner. Tangent normals (UV and cage) interpolate the smoothed axes and bitangents across the triangle, remove the normal component against the surface normal and take the bitangent sign from the interpolated bitangent.

**Consequences.** Normal maps on smooth curved surfaces are flat where the geometry is smooth and show only real detail and curvature deviation. Object-space normals are untouched. No new data is stored; the layout's UV coordinates drive the tangents as before.

## D-95: Selection is a separate sparse weight grid; lasso is a planar polygon with a linear feather; selective bakes blend toward neutral

**Context.** Selection was polygroups only. A soft, temporary selection should drive protection masks and selective bakes without overwriting the mask, and a lasso should work on the surface from a free 3D loop.

**Decision.** `Volume.selection` is a sparse per-cell `u8` grid (0..255) parallel to masks and saved per level in format v10. `SelectMode::{Replace, Add, Subtract}`. `lasso_select(points, mode, feather)` fits a plane to the closed loop (centroid, Newell normal; at least three non-collinear points), projects cells into that plane and selects surface-band cells inside the polygon with the even-odd rule; `feather` ramps the weight linearly from the boundary inward over that many world units. Replace overwrites, add takes the maximum, subtract takes the minimum (clearing cells that reach zero). `select_all` fills the 8 x 8 x 8 surface-cube cells; `selection_to_mask` and `mask_to_selection` copy cell for cell over the same cube cells, so a round trip keeps the count. Selective bakes (`select_only` / `--select`) evaluate the map normally, then use the selection weight `w` at the sampled point: AO `1 - w * (1 - AO)`, cavity, curvature and cage curvature `0.5 + w * (map - 0.5)`. Normal, thickness and colour are not affected.

**Consequences.** The selection and the mask stay independent and undoable. The lasso is a flat polygon: a loop around the whole model selects front and back. Feathers give soft transitions in selective bakes. With no selection a selective AO map is neutral 255 everywhere and curvature 128; selecting all reproduces the full bake. Selection is per level and not copied by remesh or split.

## D-96: Painted seams are world-space segments on the subtool; seam-aware unwrap; several UV sets per subtool

**Context.** Automatic dihedral-angle seams cannot cut a smooth surface where the user wants an island border, and one layout per subtool cannot serve both a lightmap and a tiling layout.

**Decision.** `SubTool.seams: Vec<[[f32; 3]; 2]>` stores world-space segments; `seam_segments(mesh, points, radius)` picks mesh edges whose two endpoints both lie within `radius` of the polyline; `add_seams` snaps nothing itself (callers snap) and skips zero-length and duplicate segments. `unwrap_mesh_with_seams(mesh, opts, seams)` matches segments to mesh edges by quantised endpoints (1e-3, unordered pair) and adds them to the seam set before chart growth on top of the dihedral-angle seams. `SubTool.uv_sets: Vec<UvLayout>` plus `active_uv_set` replace the single layout; `uv_layout()` returns the active set and `uv_layout_at(i)` any set; `set_uv_layout`, `set_uv_layout_at`, `add_uv_set`, `activate_uv_set`, `remove_uv_set` and `clear_uv_layout` edit the list undoably. Export and baking default to the active set and accept an explicit set index. Seams draw as blue overlay lines through `SceneMesh.lines`.

**Consequences.** Seams are saved in format v10 and cut islands on the next unwrap; automatic seams and topology cuts still apply, so painted seams add cuts rather than replacing the automatic ones. A painted stroke snaps to the nearest mesh edges within the radius. Older files with one `uv` read as one set. No hand island editing or UDIM; every set is tied to the mesh it was built for, and stale sets are refused by bake and export.

## D-97: Turntable export renders rotated frames with the fixed camera and encodes one global-palette GIF in-house

**Context.** v1.6.0 had no animation export; users asked for turntables from the CLI, batch and MCP and a row in the editor.

**Decision.** `render_turntable_frames` rotates the extracted mesh around its bounds centre by `360 / frames` degrees per frame around `x`, `y` or `z` from `start_deg`, with the camera fixed and fitted to the mesh, and returns RGBA8 frames. `gouge_core::gif::encode_gif(width, height, frames, delay_cs)` builds one global 256-colour palette by median cut over the frames (sampled at most about 100,000 pixels), maps pixels to the nearest palette colour with a cache, and writes a looping GIF89a with LZW, the delay in centiseconds, disposal method 0x04 and a NETSCAPE2.0 loop block. CLI `turntable` (also batch step), MCP `render_turntable` and the editor's **Turntable** row use the same options and write `turntable_000.png` ... and `turntable.gif`.

**Consequences.** No external GIF crate and no video encoder; the GIF is 256 colours with a single palette, so strong colour gradients can band and a long or large sequence costs one RGBA frame buffer per frame plus the encode pass. Rendering uses the open viewport renderer settings (material, view, floor, supersample); the editor runs it on a worker thread with its own headless renderer. Output is deterministic on the same software adapter.

## D-98: Multi-scale AO and curvature are wider-radius passes of the same estimators, off by default

**Context.** Single-radius AO and curvature miss large creases and read mostly fine detail; a second, wider scale was requested with its own files and parameters.

**Decision.** `UV_MAP_NAMES` grows from six to eight: `ao_wide` and `curvature_wide` join the list. `UvBakeOptions` gains `map_res: [u32; 8]`, `ao_wide`, `curvature_wide`, `ao_wide_radius_voxels` (default 64), `curvature_wide_radius_voxels` (default 16) and `select_only`. `ao_wide` calls the same hemisphere AO estimator with the wider trace length; `curvature_wide` the same Laplacian curvature estimator with the wider radius. Files are written next to the others as `ao_wide.png` / `curvature_wide.png` (and `_16.png` / `.exr`). Both default off; `--maps all` and MCP `all` now mean all eight UV maps while the default map list stays the five base maps.

**Consequences.** No new algorithm, only a second radius; the maps are local estimates at two scales, not a multi-bounce or global AO solve. Bake time grows with each extra map (roughly one AO pass per wide AO map). `map_res` arrays grow from 6 to 8 entries in the API; CLI `--map-res`, MCP `map_res` and the editor grid accept the new names.

## D-99: `.gouge` format version 11 is accepted for hand UV edits and UDIM

**Context.** v1.8.0 adds a triangle-to-island map, a tile index per island, an active tile and a rotate-to-fit flag to each UV set. Some of that state (the triangle map and island tiles) cannot be derived reliably from UV coordinates once islands are moved or overlapping, and it must survive save/open.

**Decision.** `FORMAT_VERSION = 11`. The UV set header gains `active_tile`, `rotate_to_fit` and a `tile` per island; the payload appends `triangles` u32 island indices per UV set after its UV coordinates. Version 1 to 10 files still open: missing state defaults to tile 0 (UDIM 1001), active tile 0, rotate-to-fit true, and `ensure_tri_island` derives the island map from UV connectivity on load. Saving always writes version 11; older Gouge builds reject v11 with the version error.

**Consequences.** Files with no hand edits grow by four bytes per mesh triangle per UV set. Users who open a v1.8.0 file in an older Gouge version get a clear version error rather than a misread file. v1.7.0 tags and release assets stay as they are (D-108).

## D-100: Two cage projection modes are kept, with Cage ray as the default

**Context.** The v1.7.0 cage bake casts one ray per texel from `p_low + n_low * envelope` along `-n_low`. An offset-shell projection changes where rays start and how they are chosen, which changes output on concave or steep low geometry. Silently replacing the old estimator would make existing bakes unreproducible.

**Decision.** `CageMode::{Ray, Offset}` with names `ray` and `offset`, labels "Cage ray" and "Offset shell". `Ray` is the default in `CageBakeOptions::default()`, in the CLI (`--cage-mode ray`), in MCP and in the editor. `Offset` is opt-in. The editor keeps both as a Projection row in the cage Bake panel; CLI, MCP and batch expose `cage_mode` / `--cage-mode`.

**Consequences.** Existing commands, files and tests produce identical files unless `offset` is requested. Both modes share UV rasterisation, tangent frames, padding and file writers, so coverage and file naming are comparable.

## D-101: Offset shell geometry uses vertex normals, envelope plus margin, and a cone of rays inside the shell

**Context.** A per-vertex bake margin must move the projection surface in or out relative to the envelope and must be bounded so a mistaken value cannot cast across the whole model.

**Decision.** The outer offset is `(envelope + margin).max(0)` and the inner bound is `margin - envelope`, both along the low mesh's vertex normals. `margin` is one global value in -0.5..=0.5 world units (`MIN_CAGE_MARGIN`, `MAX_CAGE_MARGIN`), `rays` is 1..=9 (default 5) and `cone_deg` is 0..=60 (default 20, `MAX_CAGE_CONE_DEG`). Each texel casts `rays` rays in the cone around the low normal, each ray marching only inside the shell; among the low points hit in the shell the nearest wins. Values outside the bounds are rejected by validation.

**Consequences.** Positive margins push the capture shell outward and negative margins pull it inward; the effective envelope is still at least the margin. The shell is derived from the low mesh and is not an editable cage; deep undercuts or self-intersecting shells can still miss and those texels stay uncovered in `coverage`.

## D-102: Cone AO is optional and denoise runs only when cone AO is on

**Context.** Multi-ray cone AO changes the AO map. To keep v1.7.0 AO output byte-identical by default, the new estimator and denoise must be opt-in.

**Decision.** `UvBakeOptions` and `CageBakeOptions` add `ao_cone: bool` (default false), `ao_samples: u32` (default 64, 1..=256), `ao_cone_deg: f32` (default 60, 0..=90) and `ao_denoise: u32` (default 1, 0..=4 passes). When `ao_cone` is false the base hemisphere AO estimator runs and `ao_denoise` is ignored. When true, the AO map traces `ao_samples` rays inside the cone around the normal, and `ao_denoise` applies up to four 3 x 3 passes with weights 4/2/1 over covered pixels only. Cone AO affects the AO map only; cavity, curvature and wide maps keep their old estimators.

**Consequences.** Old commands and defaults are unchanged. The denoise count has no effect without cone AO, so the default `ao_denoise = 1` does not alter baseline output. Measured cost and quality are in [PERFORMANCE.md](PERFORMANCE.md).

## D-103: Animated WebP is hand-rolled in pure Rust instead of linking libwebp

**Context.** The project has no image codec dependency beyond `png` and the in-house GIF encoder, and the VM and release builds should not need a C library for WebP. A full VP8 encoder is large and lossy; the requirement is a valid animated WebP alongside PNG and GIF.

**Decision.** `gouge_core::webp::encode_webp_anim(width, height, frames, delay_ms, loop_count)` writes a RIFF/WebP container with VP8X, ANIM, ANMF chunks and one VP8L lossless frame per image. Each frame uses literal (uncompressed) pixel data with no LZ77, no backward references and no colour cache. `encode_webp_anim` is pure Rust with no new dependency. The turntable export always writes `turntable.webp` next to the PNG frames and `turntable.gif`.

**Consequences.** Output is valid, pixel-exact lossless WebP, verified by decoding with Pillow during development; files are much larger than libwebp output because the frames are not compressed. An LZ77/transform encoder stays on the roadmap. GIF `encode_gif` is unchanged and byte-identical; `encode_gif_with(..., per_frame_palette)` adds the optional per-frame palette.

## D-104: UDIM tiles are 0-based internally with 1001 labels, island UVs tile-local, bake files suffixed, OBJ UVs offset globally

**Context.** UDIM numbering starts at 1001 but indices are easier to store as small integers, and islands must not straddle tile borders.

**Decision.** `UDIM_BASE = 1001`, `MAX_UDIM_TILES = 100` (labels 1001 to 1100); `UvIsland.tile` is 0-based (0 = 1001), `udim_label(tile)` and `parse_udim(label)` convert, `udim_cell(tile)` gives the cell origin, `udim_uv(corner)` returns the tile-local UV plus the cell origin. Island UVs are stored tile-local in `[0,1]^2`. UV and cage bakes write one file per used tile with a `_{udim}` suffix (`{map}_{udim}.png`, `_{udim}_16.png`, `_{udim}.exr`); a layout with one tile keeps the old unsuffixed names. OBJ export writes `vt` in global coordinates through `udim_uv` and reports `uv_udim` and `uv_tiles`. The editor UV canvas draws only the active tile and is captioned `UV · 1001`.

**Consequences.** Old single-tile exports and bakes are byte-identical. Tile labels outside 1001..=1100 are rejected. An island cannot span two tiles, there is no cross-tile packing, and layout stats such as coverage and fill ratio are per used tile (`fill_ratio` is the mean over used tiles).

## D-105: Orbit turntable moves the camera and leaves the mesh static

**Context.** v1.7.0 spins the mesh with a fixed camera, which cannot express a start/end azimuth, an elevation or a camera radius. Both must be available side by side.

**Decision.** `render_orbit_frames(renderer, mesh, colors, materials, settings, frames, start_deg, end_deg, elevation_deg, radius)` keeps the mesh static and moves the camera around the bounds centre: azimuth is interpolated from `start_deg` to `end_deg` inclusive over the frames, elevation is clamped to -89..=89 degrees and radius defaults to the fitted camera distance when omitted (0 in the editor). `path` is `spin` or `orbit` (default `spin`); `render_turntable_frames` is unchanged for spin. Per-frame GIF palettes are opt-in (`--gif-palette frame`, `gif_palette: "frame"`, editor **Frame**), with one global palette as the default.

**Consequences.** Spin output stays byte-identical. Orbit frames have the same lighting and floor as spin, and the floor is static so the camera motion reads against it. There is no easing, keyframe animation or video container; GIF delay stays in whole centiseconds (25 fps = 4 cs) and WebP delay in whole milliseconds (25 fps = 40 ms).

## D-106: Editor canvas shows the active UDIM tile only

**Context.** Island UVs are tile-local, so drawing every island into one `[0,1]^2` atlas canvas would overlap islands from different tiles and make seams and edits unreadable.

**Decision.** `UvCanvas::image` draws only triangles whose island lives on `UvLayout.active_tile` when the layout uses more than one tile (`is_udim()` and a valid `tri_island` map); single-tile layouts draw as before. The texture cache key hashes every UV corner, island tile and area and the active tile, so island edits, tile assignments and repacks always rebuild the texture. The canvas caption shows the active UDIM label.

**Consequences.** The UV tab needs an active-tile selector (the **Active** field in the UDIM tiles section) to look at another tile; switching tiles is undoable like other tile edits. Export and baking are unaffected by the active tile and use every island's own tile.

## D-107: The CI Linux test job stays pinned to ubuntu-24.04 with the Mesa workaround

**Context.** The Linux test job crashed inside Mesa 26.2.4 during the v1.7.0 release cycle on the default runner image. Pinning the job to ubuntu-24.04 and keeping the software-renderer environment made the job reliable.

**Decision.** Keep the Linux test job pinned to `ubuntu-24.04` and keep the Mesa workaround and its note in the workflow. Do not spend release time investigating the Mesa crash. Xvfb windowed smoke runs on the pinned image.

**Consequences.** CI stays green on the pinned image; the newer Mesa crash is documented as an environment issue rather than fixed. Moving back to a newer runner image needs a separate investigation with a real Mesa build.

## D-108: The v1.7.0 tag and release stay at 668e11f

**Context.** Two follow-up commits landed on main after the v1.7.0 release (the CI pin and showcase CI screenshots). Moving an annotated tag or re-cutting a release would break checksums and downstream pins.

**Decision.** Keep the annotated tag `v1.7.0` at `668e11f` and keep release 494070243 and its nine assets unchanged. The follow-up commits ship in v1.8.0.

**Consequences.** v1.8.0 is a normal minor release on top of main; nobody needs to re-download v1.7.0. History stays append-only.

## D-109: UV corner coordinates are global UDIM coordinates in format v12, stored as f32

**Context.** Multi-tile atlas editing needs an island to span tile borders, which tile-local `[0,1]^2` UVs cannot express. The v11 payload stored two u16 per corner, quantised over a single tile.

**Decision.** Since format v12 `UvLayout.uvs` and `udim_uv()` are global UDIM coordinates in `0..UDIM_GRID` (10); each `UvIsland` stores `tiles` (sorted list of every tile its bounding boxes touch) and `tile` (the lowest). v12 writes two f32 per corner (exact roundtrip); v7 to v11 files are read as tile-local u16 and shifted by their triangle island's tile cell on load, with `tiles = [tile]`. Editing clamps to the 10 x 10 grid, `set_island_tile` translates the whole island by the cell delta, and bakes draw every triangle whose global UV box overlaps a tile into that tile in local coordinates.

**Consequences.** Islands can span any number of tiles; `UvPackOptions.cross_tile` and per-tile resolution become possible. v1.9.0 files are larger in the UV payload than v11 (8 bytes per corner instead of 4) and older builds reject v12.

## D-110: Chart merge joins shared mesh seam edges; stitch uses an orientation-preserving similarity

**Context.** Unwrap can produce more charts than the 448-island limit; the user needs to join charts by hand without breaking UV orientation.

**Decision.** `merge_islands(mesh, uv, a, b)` finds a 3D mesh edge shared by triangles of both islands and calls `stitch_edges` on it. `stitch_edges(mesh, uv, (tri_a, slot_a), (tri_b, slot_b))` matches shared vertices when the edges are the same mesh edge, otherwise the given endpoint order, and maps island B onto island A with `alpha = target / source` (complex division: rotation, uniform scale, no reflection). The result must stay inside the 10 x 10 tile grid; otherwise the call fails with an error. The merge sets all triangles of B to island A, compacts the island list, renumbers indices, recomputes bounds, area, tiles and coverage and returns `IslandMergeResult` with islands before and after (also `triangles_merged`, `mesh_edge`, `uv_scale`, `uv_rotation_deg`). The editor stores the result through `replace_active_uv_layout`, so undo/redo and saving use the existing UV entry. `UV_ISLAND_LIMIT = 448` is shown in the UV panel and in UV JSON.

**Consequences.** Charts cut along a seam merge in one click; arbitrary pairs need the two-edge stitch pick. A chart that would need mirroring or leave the grid is refused and the message names the reason; merged charts are not re-solved for lower distortion.

## D-111: Cross-tile packing is one shelf pack over the used tile-grid rectangle

**Context.** Per-tile packing cannot place a spanning island or use empty space in neighbouring tiles; a global pack over the 10 x 10 grid would move islands far from their used tiles.

**Decision.** `UvPackOptions.cross_tile` (default false, keeping v1.8 behaviour) packs every island into the bounding tile rectangle of the used tiles with one uniform scale, the pixel margin and optional rotate-to-fit, using the same shelf order as before. A placement may cross internal tile borders and never leaves the outer border of the used rectangle or overlaps another island. Per-tile mode packs single-tile islands inside their own tile and leaves already-spanning islands unchanged.

**Consequences.** Islands may span tile borders after a cross-tile pack; fill ratio is reported over the used tiles as before. The pack is not a global atlas optimiser and can leave empty tile space.

## D-112: Painted bake margins live on the document as a full per-vertex vector with NaN = unpainted

**Context.** A per-vertex margin needs paint and erase, a fallback default, saving and undo, and must stay backwards compatible with v11 documents and the existing `margin` option.

**Decision.** `SubTool.bake_margins` stores one f32 per active-level mesh vertex, `NaN` for unpainted, appended to the v12 payload (`margin_verts`, f32 each). `SculptDoc::paint_bake_margins(positions, points, radius, value, fallback)` blends painted vertices toward `value` by `(1 - d / radius)^2`, erase sets vertices inside the brush to `NaN`, and the vector is resized to the mesh when the mesh changed; `clear_bake_margins` empties it. `CageBakeOptions.vertex_margin` carries the vector (empty or `None` = none) and `margin` is the fallback for vertices with `NaN`. The offset-shell outer and inner bounds and every cone ray use the barycentrically interpolated, clamped margin of the texel. `CageMode::Ray` and `CageMode::Mesh` do not use margins. Brush thresholds: paint/erase skip weights `<= 0.01`.

**Consequences.** Old files open with no painted margins and use the fallback; undo entries store the full before/after vector (3264 vertices = 13 KB per stroke on the benchmark low mesh). Paint blends repeatedly on one vertex like a brush; erasing removes the paint rather than setting zero.

## D-113: Editable cage mesh keeps low topology; the automatic offset shell stays a labelled option

**Context.** The v1.8 offset shell is derived from the low mesh and cannot be pushed or smoothed by hand; the requirement is an editable cage mesh used for projection while keeping the auto shell.

**Decision.** `SubTool.cage` stores one cage position per low mesh vertex (same vertex order and topology) appended to the v12 payload (`cage_verts`, 3 f32 each); empty means automatic. `gouge_mesh::{auto_cage, cage_push, cage_smooth, cage_inflate, cage_valid}` implement the automatic shell and edits: push moves vertices within radius of brush points along the low normal by `delta * (1 - d / radius)^2` (quadratic falloff), smooth is a Laplacian pass (default factor 0.5, up to 64 iterations) over the low mesh edge adjacency, inflate/deflate move along low vertex normals. `CageMode::Mesh` (label "Cage mesh") casts the same cone of rays as the offset shell from the interpolated cage vertex and keeps the high hit nearest to the low point; its ray length is `|cage - p| + envelope * 2 + high diagonal`. `CageMode::Ray` ("Cage ray") and `CageMode::Offset` ("Offset shell") stay unchanged; reset clears the stored cage back to automatic. All doc operations are one undo step and are saved. Coverage is reported per map for every mode.

**Consequences.** The cage can be shaped locally without new topology; a cage mesh with the wrong vertex count is rejected with an instruction to reset it. Deep undercuts can still miss because rays still start along the low normal.

## D-114: Cone AO defaults to 32 samples; 64 and 128 are presets; bilateral denoise is the default filter

**Context.** On the benchmark head the quality gain of 64 samples over 32 was small (AO mean 158.01 to 158.01, neighbour roughness 7.97 to 7.96 at 256 px; the earlier v1.8.0 measurement was mean 157.00 to 158.00 at 16 against 64) while the cost grows roughly linearly with samples.

**Decision.** `DEFAULT_AO_SAMPLES = 32`; `AoQualityPreset::{Default, Quality, High}` maps to 32, 64 and 128 samples and is exposed as `--ao-preset` and the editor Samples buttons (a custom `--ao-samples` is still accepted). `AoDenoiseMode::{Blur, Bilateral}` defaults to `Bilateral`: a 5 x 5 range-weighted filter (spatial sigma 1.5 px, range sigma 0.08 in AO units) over covered pixels only; `Blur` keeps the v1.8 3 x 3 4/2/1 weighted average. Both filters run only when cone AO is on, as in v1.8.0, so baseline AO output is unchanged.

**Consequences.** Cone AO is about half the cost of the old 64-sample default with a negligible measured quality change; the docs state that plainly. Bilateral lowers neighbour roughness slightly more than blur at the same sample count (8.00 to 7.97 at 32 samples on the benchmark head) and costs a few milliseconds.

## D-115: EXR compression uses standard ZIP/ZIPS codes with flate2 and one-level tiles

**Context.** Uncompressed 32-bit float EXR files are about 1 MB per 512 px scalar map; Blender and Nuke expect standard OpenEXR compression and accept scanline or tiled files.

**Decision.** `ExrCompression::{None, Zip, Zips}` writes OpenEXR compression codes 0, 3 and 2: scanline ZIP uses 16-line blocks, ZIPS one-line blocks, and with `ExrWriteOptions.tiles = Some(n)` the file is one-level tiled with n x n tiles (16 to 4096) and each tile compressed as one zlib stream for ZIP/ZIPS. zlib comes from the workspace `flate2` dependency already added for WebP-free image work. `encode_exr_f32_with` and `decode_exr_f32` handle all modes; `CageBakeOptions`/`UvBakeOptions` default to `None` with scanlines, so v1.8 output is unchanged. Files were decoded bit-exact with the official OpenEXR 3.5.5 Python module.

**Consequences.** At 512 px on head res 48 (ao and curvature, 2,114,090 B) ZIP is 827,292 B (-60.9%), ZIPS 941,350 B, ZIP with 64 px tiles 839,044 B; ZIP adds about 65 ms to the bake, ZIPS about 600 ms. No mipmaps, alpha or multi-part files; the files were decoded with OpenEXR but not opened inside Blender or Nuke on the VM.

## D-116: WebP stays lossless VP8L and adds LZ77, a colour cache and transforms

**Context.** v1.8 WebP used literal-only VP8L frames and was 10 to 12 times the GIF size; the target is under 3 times GIF at equal frames without adding a C dependency.

**Decision.** `gouge_core::webp::encode_webp_anim` keeps the pure-Rust VP8L container and adds LZ77 backward references with lazy matching, a 256-entry hash colour cache, and the subtract-green and spatial predictor transforms on 16 x 16 tiles (the cheapest transform is chosen per tile by estimating encoded cost). No lossy VP8 path is added. Tests decode frames with Pillow and compare pixels exactly.

**Consequences.** Measured WebP is 2.50x to 2.89x GIF at equal frames (12-frame 256 px spin 2.62x, per-frame GIF palette 2.50x, orbit 2.74x, 24-frame 512 px spin 2.89x), under the 3x target, but still larger than GIF and slower to encode than the v1.8 encoder.

## D-117: Lossy WebP is a pure-Rust intra-only VP8 encoder; lossless stays the default

**Context.** v1.9.0 WebP is lossless VP8L and still 2.50x to 2.89x GIF at equal frames. A lossy path should bring animated exports below GIF without adding a C dependency or changing existing defaults.

**Decision.** `crates/gouge-core/src/vp8.rs` implements a from-scratch intra-only VP8 keyframe encoder: 16 x 16 intra DC/V/H/TM luma blocks (no B_PRED), 8 x 8 chroma DC/V/H/TM, default libvpx coefficient probabilities and no loop filter or inter-frame prediction. `webp.rs` writes animated lossy WebP (VP8 chunks with per-frame duration) through `encode_webp_anim_lossy(width, height, frames, delay_ms, quality)` with `WEBP_QUALITY_MIN = 50`, `WEBP_QUALITY_MAX = 95`, `WebpPreset { Small 50, Web 75, Quality 90 }`, `webp_preset(&str)`. Lossless `encode_webp_anim` stays the default for every existing flag; lossy output is opt-in (`--webp-lossy`, `--webp-preset`, `--webp-quality`, `webp_lossy` in batch/MCP/editor) and `--webp-report` / `webp_report` encodes GIF, lossless and the three lossy presets in one run.

**Consequences.** Lossy is the first format under GIF here (12-frame 256 px spin q75 39,538 B against GIF 123,641 B and lossless 323,690 B; q50 19,976 B, q90 67,316 B). Because it is intra-only without B_PRED, loop filter or inter-frame prediction it is larger than libvpx at equal quality; quality was checked by Pillow decode and MAE against the rendered frames, not by a PSNR/SSIM sweep.

## D-118: UV distortion is measured per island and in total, angle and area separately

**Context.** v1.9.0 merges and stitches charts but never reports or lowers their distortion, so a merged chart can silently become worse.

**Decision.** `gouge_mesh::measure_uv_distortion(mesh, uv) -> UvDistortionReport` reports `IslandDistortion { island, triangles, angle_mean, angle_max, area_mean, area_max }` plus totals (`total_angle_mean`, `total_angle_max`, `total_area_mean`, `total_area_max`, `uv_area`, `world_area`). Angle and area are reported separately and never combined into one hidden score for reporting; `gouge uv-resolve`, `uv_info.distortion` (MCP) and the editor panel expose the same fields.

**Consequences.** Users can see which island got worse and by how much; the 448-island limit and the existing island list stay intact.

## D-119: Re-solve runs automatically after merge and stitch, accepts only a better combined island score, and keeps old signatures

**Context.** Auto re-solve must help without breaking callers or leaving layouts worse than the raw merge/stitch.

**Decision.** `resolve_uv_island(mesh, uv, island)` re-flattens the island with LSCM (64 iterations), fits the solved chart back onto the old UVs with an orientation-preserving similarity (Procrustes) and translates it minimally to fit the 10 x 10 grid. `merge_islands_resolved(mesh, uv, a, b, auto_resolve)` and `stitch_edges_resolved(mesh, uv, edge_a, edge_b, auto_resolve)` return `(IslandMergeResult, Option<ResolveStats>)` and run the solve by default in CLI, batch, MCP and the editor. A solve is accepted only when the island's combined angle + area distortion does not get worse (`angle_after + area_after <= angle_before + area_before + 1e-4`); on failure or a worse result the merged/stitched UVs are restored and `None` is reported. Closed or non-disk charts, where LSCM has no valid flattening, skip the solve. The v1.9.0 `merge_islands` and `stitch_edges` signatures are unchanged; `--no-resolve` / `auto_resolve: false` keeps the raw layout; the 448 limit stays.

**Consequences.** On the res-24 head, merge 3+6 improves island 3 (angle 0.0177 -> 0.0174, area 0.0318 -> 0.0299); stitch 0:0 + 29:0 improves the combined island score (0.2074 -> 0.1552) while the island angle rises 0.0194 -> 0.0620 as area falls 0.1880 -> 0.0932. The combined acceptance rule is documented plainly; the editor Revert button restores the pre-merge/stitch layout as one undo step.

## D-120: The strong packer is a separate function with a cost on fill, distortion and seams

**Context.** v1.9.0 cross-tile packing is one shelf pass over the used tile rectangle (fill 0.4535 on the res-48 head). The stronger packer must not change shelf packing or break existing option literals.

**Decision.** New `gouge_mesh::strong_pack_uv(mesh, uv, &StrongPackOptions { margin_px, rotate_to_fit, tile_count (0, 2, 4 or 8), weights: PackCostWeights { fill 1.0, distortion 0.5, seam 0.25 } })` packs with MaxRects over five island orderings, a binary-searched uniform scale and target tile layouts (2 = 2 x 1, 4 = 2 x 2, 8 = 4 x 2), picks the lowest cost, and attaches `PackCost { fill_ratio, distortion, seam_length, seam_ratio, total, weight_fill, weight_distortion, weight_seam }` to `UvPackStats.cost`. Distortion is `0.5 * (total angle mean + total area mean)`; seam length is island boundary length on the outer tile border or crossing internal tile borders. `UvPackOptions` is unchanged, the v1.9.0 shelf `repack_uv` stays the default with `cost: None`, and `tiles = 0` keeps the tiles the layout already uses.

**Consequences.** Strong fill on the res-48 head is 0.6283 / 0.6275 / 0.6308 for 2 / 4 / 8 tiles against shelf 0.4921 per-tile and 0.4535 cross-tile, at 103.8 to 111.2 ms against 33.5 to 36.8 ms. The seam weight is small at 2 px margins on this mesh, so fill and distortion dominate; that is stated in the docs.

## D-121: Mirrored-island bake reuse is pair-based, same-tile, UV-bake only and on by default

**Context.** Symmetric meshes with mirrored UV islands bake the same texels twice.

**Decision.** `detect_mirror_pairs(mesh, uv)` matches island pairs with equal triangle counts whose 3D vertices mirror across X, Y or Z and whose UVs mirror across U or V (`u_a + u_b = const` with equal v, or `v_a + v_b = const` with equal u) in the same single tile, and returns `MirrorPair { source_island, target_island, axis, uv_flip, triangles, same_tile, tri_map }`. `UvBakeOptions.mirror_reuse` defaults to true. The source island is shaded normally; target texels sample the source buffer bilinearly at the mirrored barycentric point. Tangent-space normals flip X for a U mirror and Y for a V mirror; object-space normals flip the mirrored world axis; other maps are copied. `UvBakeResult.mirror` reports `MirrorReuseStats { enabled, pairs, reused_islands, reused_triangles, reused_texels, pair_info }`. Cage bakes report empty stats and `--no-mirror-reuse` / `mirror_reuse: false` restores the direct bake.

**Consequences.** On the mirrored two-island example at 256 px normal + AO, bake time drops from 97.49 ms to 56.33 ms (-42.22%) for 11,704 reused texels, with interior MAE 0.00274 on the normal map and 0.00557 on AO (0..1 units). Only exact mirrored pairs in one tile qualify; auto-unwrapped demo shapes usually have none.

## D-122: Per-material bake names are opt-in and always carry the UDIM suffix

**Context.** Pipelines want `normal_steel_plate_1001.png` style names, while v1.9.0 names must not change for users who do not ask for it.

**Decision.** `gouge_core::bake::material_slug(name)` lowercases, keeps ASCII letters, digits and `-`, collapses other character runs to `_`, trims trailing `_` and falls back to `material`. `UvBakeOptions.material` and `CageBakeOptions.material` (`Option<String>`) switch naming to `{map}_{slug}_{udim}.{ext}`; a single-tile layout still gets `_1001` so the name has both material and tile fields, PNG16 is `{map}_{slug}_{udim}_16.png` and EXR `{map}_{slug}_{udim}.exr`. `None` keeps the v1.9.0 names (`normal.png`, `normal_1001.png`). Exposed as `bake --material`, batch `material` / `material_name`, MCP `bake_maps.material` and the editor Material names toggle and field.

**Consequences.** Maps are byte-identical with and without the flag; only names change. Non-ASCII material names collapse to `material` (or their surviving digits and hyphens).

## D-123: `.gouge` stays format version 12 in v1.10.0

**Context.** v1.10.0 adds re-solve UV edits, bake reuse and material names. None of them needs new persisted state: a re-solve writes ordinary island UVs into the existing v12 UV layout, and mirror reuse and material naming are bake options.

**Decision.** `FORMAT_VERSION` stays 12 and the header and payload are unchanged. No new fields are added to the saved file.

**Consequences.** v1.9.0 and v1.10.0 read and write the same format; older builds that reject v12 still reject files saved by v1.10.0; no migration or version bump is needed and the format documentation in SPEC.md is unchanged apart from notes that v1.10.0 adds no fields.

## D-124: Release defaults and the unverified list stay explicit

**Context.** v1.10.0 adds opt-in behaviour (lossy WebP, strong packer, material names) next to changed defaults (auto re-solve after merge/stitch, mirror reuse on).

**Decision.** Lossless WebP remains the default for existing flags; the v1.9.0 shelf packer remains the default; material naming stays opt-in; auto re-solve is on by default with `--no-resolve` / `auto_resolve: false` control and rollback; mirror reuse is on by default with `--no-mirror-reuse` / `mirror_reuse: false`. Every measured number comes from `scripts/bench-v110.sh` on the named VM with release binaries and 3 runs (median); the docs state what was not verified: live windowed interaction, native file dialogs on a real desktop, hardware GPU timings and the macOS/Windows binaries on real machines.

**Consequences.** No existing script changes behaviour except that `uv-merge` and `uv-stitch` may re-solve their merged chart when that improves the combined island score and report the numbers; callers that need the exact v1.9.0 layout pass `--no-resolve`.


## Visual quality guide (2026-12-28)

The root `design.md` formalises the existing Primer-based editor rules from `docs/BRAND.md`. It adds a mandatory visual inspection checklist without changing the brand, theme, icon source or rendering architecture.
