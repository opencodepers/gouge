# Engineering and agent quality contract

Gouge is a high-performance sculpting and mesh-authoring application. This file governs all work, not only UI changes. Follow it alongside `design.md`, `docs/BRAND.md`, `docs/ROADMAP.md`, `docs/SPEC.md`, `docs/PERFORMANCE.md`, `docs/CLI.md` and `docs/MCP.md`.

## Before changing anything
- Read the relevant implementation, tests, docs, roadmap, decisions, known limitations and recent history. Trace the full operation from editor/CLI/MCP input through geometry processing, persistence and export.
- Define acceptance criteria and identify affected crates, mesh/voxel data, undo history, file formats, bake pipelines, renderer, CLI, batch and MCP surfaces.
- Prefer the smallest complete change. Pull latest `main` before preparing or pushing a branch; never force-push, rewrite history or overwrite commits you did not create. Preserve unrelated work.

## Functional correctness
- Implement complete real workflows. Every brush, toolbar action, dialog, shortcut, CLI command/flag, batch step and MCP tool must work as advertised. No dead controls, fake progress, placeholder success or mock-only production behavior.
- Preserve sculpt semantics: brush radius/strength/falloff, symmetry, masks, polygroups, subtools, multires levels, remesh, retopology, UV editing, baking and export must operate on actual document data.
- Validate inputs and handle empty meshes, invalid indices, degenerate geometry, extreme coordinates, huge documents, missing assets, malformed files and unsupported options safely.
- Keep undo/redo correct and atomic. One logical operation should produce the documented history step; cancellation or failure must not leave half-applied geometry or corrupt selection/document state.
- Preserve deterministic behavior where promised and make numerical tolerances explicit.

## Tests and verification
- Add unit/integration tests for geometry, topology, voxel/SDF operations, brush behavior, symmetry, undo/redo, serialization, import/export and error paths affected by the change.
- Test format round trips and backward compatibility across supported `.gouge` versions. Validate exported geometry, UVs, maps and metadata with independent readers or measurable invariants where appropriate.
- Cover CLI, batch and MCP parity for shared operations; test argument validation, JSON schemas/results and failure reporting.
- Run formatting, clippy with warnings denied, relevant crate/workspace tests and CI. Do not weaken or skip tests to obtain a green result.
- Report exact commands/results and disclose unavailable platforms, real desktop interaction or hardware GPU checks. Never claim they were verified if they were not.

## Geometry, data integrity and safety
- Preserve mesh validity: finite positions/normals/UVs, valid indices, consistent topology, bounded memory use and explicit handling of degenerate or non-manifold cases.
- Treat imported meshes, project files, archives, scripts, batch inputs and MCP arguments as untrusted. Validate sizes, paths, formats and resource limits; prevent path traversal, unsafe extraction, injection, accidental overwrite and secret leakage.
- Preserve document data during save/load, migration, undo/redo and failed operations. Use safe atomic writes and never silently discard unsupported data.
- Ensure GPU buffers, staging resources, workers, temporary files and caches are released on all success/error/cancel paths. Avoid stale async results mutating a newer document.
- Surface errors with actionable context. Never claim a bake/export/save succeeded until the output is complete and validated.

## Performance and quality
- Measure realistic sculpt sizes, triangle counts, voxel resolutions, brush strokes, remesh, subdivision, UV packing, map baking and export. Record hardware, OS, renderer, build mode and methodology.
- Track frame time, stroke latency, extraction time, peak memory, GPU upload/readback, bake throughput and temporary storage. Avoid unbounded allocations and unnecessary mesh copies.
- Keep interactive work responsive; move expensive operations off the UI thread where appropriate, provide progress/cancellation and drop stale results safely.
- Do not claim performance for hardware or platforms that were not tested. Do not sacrifice geometric correctness for an unmeasured optimization.

## User experience and accessibility
- Keep sculpting workflows discoverable and predictable. Provide clear tool feedback, selection/brush state, progress, empty/error states and confirmation for destructive operations.
- Support keyboard operation, visible focus, readable contrast, useful hit targets and sensible narrow-window behavior. Keep numeric mesh data and units legible.
- Make brush and viewport overlays readable against varied studio backgrounds without obscuring geometry or colliding with one another.

## Visual quality
- Follow the existing GitHub Primer-based visual language in `design.md` and `docs/BRAND.md`. Do not migrate Gouge to Spectrum 2 or generic 3D-editor styling.
- Reuse the existing theme helpers, components, Inter/JetBrains Mono typography and bundled Octicons. Keep light/dark themes coherent and preserve the viewport's intentional studio treatment.
- Check icon centering and all four insets, icon/label gaps, panel/control padding, border thickness, corner joins, baselines, numeric alignment, clipping and 1–2 px drift. Check default, hover, active, focus, selected, disabled, error, empty and loading states.
- Run the actual editor and inspect the viewport and affected panels at normal scale and 300–400% close-up, in both themes and practical window sizes. Capture and inspect fresh screenshots; fix defects and recapture.
- A successful compile, test or headless render alone is not visual QA. Disclose any theme/platform that could not be inspected.

## Architecture, documentation and completion
- Keep geometry/document logic in the appropriate core crates; keep UI, CLI and MCP as consumers of shared behavior. Avoid duplicating geometry algorithms across front ends.
- Preserve public API, CLI, MCP, batch and file-format contracts. Update generated documentation from its generator rather than hand-editing generated files.
- Update roadmap, changelog, decisions, format/spec, performance, parity and user documentation when behavior, compatibility, limits or workflows change.
- Done means the real workflow works; tests cover success and failure; geometry and data remain valid; resource cleanup and security are sound; performance claims are measured; relevant visual QA is complete; docs are current; CI is green. Report changes, exact tests, measurements, visual/platform checks, limitations and remaining risks.
