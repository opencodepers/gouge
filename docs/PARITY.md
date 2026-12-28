# Gouge parity ledger

This is the evidence-based comparison of Gouge's sculpting and mesh-authoring workflows with capabilities users expect from Blender Sculpt Mode, ZBrush and comparable digital sculpting tools. It also records parity between native editor, core crates, CLI, MCP and exported files. It is not a claim of full ZBrush or Blender equivalence.

## 1. Status definitions

| Status | Meaning |
|---|---|
| **Implemented** | Exact behavior exists at stated scope and has code/test/doc evidence. |
| **Partial** | Subset exists; list missing brush semantics, topology rules, surfaces or formats. |
| **Planned** | Roadmap item only. |
| **Not implemented** | Current docs explicitly state feature is absent. |
| **Unverified** | Evidence does not establish claim, especially external app/hardware validation. |
| **Not applicable** | Capability does not belong on that surface. |

A brush is not complete because it appears in a toolbar. Radius, strength, falloff, symmetry, masks, stroke sampling, topology behavior, undo, persistence and export consequences must work.

## 2. Product surfaces

| Surface | Responsibility | Parity standard |
|---|---|---|
| gouge-core/geometry crates | Document, mesh/voxel/SDF data, brushes, topology, remesh, retopology, UV and bake | Canonical geometry semantics, explicit invariants and deterministic fixtures |
| Native desktop | Sculpt viewport, brush controls, object/subtool management, topology tools, UV/bake and project workflow | Real pointer/keyboard interaction, responsive viewport, undo/redo and save/reopen |
| CLI | Headless project, mesh, processing, bake and export | Shared core behavior, explicit flags, structured errors and reproducible output |
| MCP | Agent-accessible geometry/project operations | Schema/default/result/error match shared core/CLI |
| Native project | Editable document/history persistence | Versioned, validated semantic round trip without silent data loss |
| Mesh interchange | OBJ and documented mesh formats | Correct topology, transforms, normals, UVs, materials and independent validation |
| Rendering/baking | Viewport display and texture/map baking | Separate preview from final bake; verify pixel and mesh outputs |

## 3. Sculpting and brush matrix

| Capability | Required behavior | Evidence |
|---|---|---|
| Draw/add | Add material or displace surface in intended direction | Kernel tests for sign, radius, falloff and stroke continuity |
| Inflate | Displace along stable surface normals | Normal validity and closed/open surface fixtures |
| Smooth | Reduce local variation without corrupting boundaries or volume beyond documented behavior | Curvature/volume invariants and degenerate mesh tests |
| Flatten | Move points toward defined plane | Plane-fit fixtures and symmetry tests |
| Pinch | Pull geometry toward stroke/feature center | Radius/falloff and boundary fixtures |
| Grab | Move region with stable falloff and no stale selection | Drag tests, cancellation and atomic undo |
| Mask/unmask | Paint, combine, invert or clear mask values as supported | Range, persistence and interaction tests |
| Radius/strength/falloff | Predictable units, clamping and curve semantics | Parameter-boundary tests and overlay verification |
| Stroke sampling | Consistent spacing/interpolation/surface snapping | Controlled result at different pointer event rates |
| Symmetry | Mirror stroke across declared axes/planes | Point, normal, mask and undo fixtures |
| Viewport feedback | Cursor, radius, falloff, symmetry and active tool visible without obscuring geometry | Screenshots at varied zoom/background |
| Undo/redo | One logical stroke/operation maps to documented history step | Atomic history, cancel/failure rollback and persistence tests |

Only brushes in current registry count as implemented. Planned brushes do not enter Done count until real geometry operation and tests exist.

## 4. Geometry and topology matrix

| Area | Required semantics | Validation |
|---|---|---|
| Mesh document | Stable object/subtool identity, transforms, visibility, selection, metadata | Round trips and stale-ID rejection |
| Vertex/face data | Finite positions, valid indices, consistent winding, valid normals | Mesh validator and malformed-input tests |
| Sparse voxel/SDF | Voxel size, bounds, sign convention, sparse block behavior, conversion accuracy | SDF fixtures, memory bounds and extraction tests |
| Subdivision/multires | Level semantics, topology growth, detail retention, level switching | Expected topology counts and detail preservation |
| Remesh | Target resolution, surface preservation, manifoldness, attribute behavior | Bounds/volume/topology invariants and stress tests |
| Decimation | Error metric, target ratio, boundary preservation, attributes | Hausdorff/error measurements and output validity |
| Retopology | Edge flow, boundary constraints, symmetry, density | Quad quality, edge-loop and non-manifold tests |
| Masks/polygroups | Membership through topology changes where supported | Mapping tests and explicit loss/transfer behavior |
| UVs | Island generation/editing, overlap, bounds, seams, material assignment | UV diagnostics and independent mesh reader |
| Baking | Map type, resolution, projection/cage, antialiasing, channel packing, colour space | Pixel tests and bake-to-mesh validation |
| Import | Supported formats, transforms, normals, UVs, materials, limits | Independent fixtures and malformed/oversized tests |
| Export | Geometry, units, axes, normals, UVs, groups/materials and metadata | Independent parser and semantic comparison |

## 5. End-to-end workflows

| Workflow | Required lifecycle | Completion proof |
|---|---|---|
| Sculpt session | Open/create → object/subtool → brush → stroke → inspect → undo/redo → save/reopen | Real editor test, brush tests and document round trip |
| Symmetric sculpt | Set symmetry → sculpt → compare mirrored regions → save | Numerical symmetry fixture and viewport proof |
| Masked workflow | Paint/invert/clear mask → sculpt through mask → save/reopen | Mask semantics and serialization |
| Topology workflow | Backup → remesh/subdivide/decimate/retopo → inspect → undo → export | Valid topology, attribute preservation and rollback |
| UV workflow | Mark seams/generate islands → pack/edit → inspect overlaps → save/export | UV bounds/overlap and independent inspection |
| Bake workflow | Source/target/maps/resolution/cage → bake → inspect/export | Deterministic image checks and output manifest |
| Automation | Load → CLI/MCP operation → write → reopen in editor | Schema and shared-core equivalence tests |
| Large document | Open high-poly asset → sculpt/transform → save/export/close | Peak memory, stroke latency and cleanup measurements |

## 6. Desktop, CLI and MCP matrix

| Capability | Desktop | CLI | MCP |
|---|---|---|---|
| Project create/open/save | Native editor | Explicit path commands | Document tools where exposed |
| Brush operations | Interactive strokes/overlays | Batch operations only where documented | Operation tools only where documented |
| Mesh validation | Live diagnostics where present | Validation command/output | Structured validation |
| Remesh/topology | Interactive controls/progress | Headless operations | Same core operations if exposed |
| UV/baking | Interactive editing/preview | Bake/export commands | Supported bake/export tools |
| Import/export | Native dialogs/drag-drop | Explicit paths/flags | Bounded file-path tools |
| Undo/redo | Editor history | Not assumed unless documented | Not assumed unless documented |
| Viewport | Native interactive viewport | Render/inspection output | No interactive viewport unless documented |
| Batch | Editor controls where present | Batch commands | Batch tools where present |

Opening the same project is not operation parity. Record support operation by operation.

## 7. Data integrity, numerical correctness and security

- Positions, normals, UVs and transforms must be finite; indices in range; validators distinguish boundary, manifold, non-manifold and degenerate cases.
- Geometry operations define coordinate space, units, normal direction, brush sampling and numeric tolerance.
- Topology-changing operations define effects on masks, polygroups, materials, UVs, vertex attributes and selection. Never silently discard unsupported attributes.
- Undo/redo is atomic. Cancelled/failed operations cannot leave half-modified geometry/history.
- Migrations preserve editable geometry, subtools, transforms, brush settings, masks, history and supported metadata.
- Imported meshes, archives and MCP arguments are untrusted. Bound file size, vertex/face count, decompression, memory and paths; prevent traversal/unsafe extraction.
- GPU buffers, staging allocations, workers and temporary bake files are released on success, failure and cancellation.
- Exported meshes/maps are independently validated; process exit code alone is insufficient.

## 8. Performance and external comparison

Measure stroke latency, frame time, validation, remesh, subdivision, decimation, retopology, UV generation, bake throughput, peak CPU/GPU memory and save/load/export. Record vertex/face/voxel counts, resolution, hardware, OS, GPU/driver, build profile and method. Compare equivalent topology/quality settings, never coarse preview to final mesh.

External rows link official Blender/ZBrush docs, versions and audit date, and state operation semantics. Unknown means not verified, not absent. Avoid percentage scores unless denominator/counting script is reproducible.

## 9. Audit procedure

1. Define sculpt/mesh workflow and expected geometry result.
2. Trace through core, editor, CLI, MCP, persistence and export.
3. Add geometry invariants, negative/boundary tests and end-to-end coverage.
4. Test undo/redo, cancellation, save/reopen and attribute behavior after topology changes.
5. Inspect actual viewport/brush overlays at 1:1 and close-up, themes and window sizes.
6. Validate exported mesh and baked images with independent readers.
7. Update this ledger, SPEC, BRUSHES, BAKING, CLI, MCP, ROADMAP, CHANGELOG and performance evidence.

Done is limited to the exact brush, topology operation, file format, front end and test scope named in its row.
