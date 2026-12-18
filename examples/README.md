# Examples

Small, runnable inputs for `gouge`. Run the commands below from the repository root after `cargo build --release -p gouge-cli`.

## Stroke specs (`examples/strokes/`)

A stroke spec is a JSON file that `gouge brush --stroke FILE`, `gouge batch` (step `stroke`), the MCP tool `apply_stroke_spec`, and the editor demo all share.

```json
{
  "brush": "inflate",
  "radius": 0.09,
  "strength": 0.6,
  "falloff": "smooth",
  "spacing": 0.2,
  "symmetry_x": true,
  "strokes": [
    {"points": [[0.17, 0.055, 0.43], [0.18, 0.05, 0.42]]},
    {"brush": "draw", "radius": 0.05, "strength": 0.75, "points": [[0.17, 0.065, 0.425]]}
  ]
}
```

- Top-level fields set defaults for every path. Each entry in `strokes` is one path and one undo step.
- A path can override `brush`, `radius` and `strength`.
- Points are world-space `[x, y, z]`. Points near the surface snap onto it. Points far from the surface are ignored for that dab.
- `symmetry_x` overrides the document symmetry for the spec. Omit it to use the document setting.
- `strength` runs from -1 to 1. Negative strength carves with `inflate`, `flatten`, `pinch` and `smooth`. Positive builds material with `draw` and pushes outward with `inflate`.

### `stone.json`

The showcase sculpt. It starts from the built-in `head` shape and uses symmetric strokes to deepen the eye sockets, add brow ridges, build the cheeks, nose, lips and chin, and smooth the joins. It takes about 0.7 s on the test VM (11 paths, 1,420 blocks changed).

```bash
gouge new /tmp/stone-head.gouge --shape head --res 224
gouge brush /tmp/stone-head.gouge --stroke examples/strokes/stone.json
gouge render /tmp/stone-head.gouge --out /tmp/stone-head.png \
  --width 1200 --height 1200 --material stone --yaw 0.42 --pitch 0.08
```

The `--demo stone` option of `gouge-editor` applies the same file to a 144-voxel head.

## Batch scripts (`examples/batch/`)

A batch script runs several steps in one process. Relative paths resolve from the script's folder. Outputs go to `examples/batch/out/` (ignored by git).

```bash
gouge batch examples/batch/quickstart.json
gouge batch examples/batch/stone-head.json
```

| Script | Steps | Output |
| --- | --- | --- |
| `quickstart.json` | new sphere 96 with X symmetry, draw, inflate, smooth, info, remesh 128, save, export OBJ and PLY, render 640 x 640 clay | `out/quickstart.gouge`, `.obj`, `.ply`, `.png` |
| `stone-head.json` | new head 224, stroke `../strokes/stone.json`, info, remesh 256, save, export OBJ and PLY, render 1200 x 1200 stone and clay | `out/stone-head.gouge`, `.obj`, `.ply`, two `.png` |

Step reference is in [../docs/CLI.md](../docs/CLI.md#batch).

## The 10M+ triangle document

```bash
gouge new /tmp/big.gouge --shape sphere --res 1200 --name "Ten million sphere"
gouge info /tmp/big.gouge --json        # 13,570,716 triangles
gouge brush /tmp/big.gouge --brush draw \
  --points "0.10,0.30,0.38;0.22,0.24,0.36;0.30,0.10,0.33" --radius 0.12 --strength 0.8
gouge render /tmp/big.gouge --out /tmp/big.png --width 1024 --height 1024 \
  --supersample 1 --yaw 0.5 --pitch 0.16
```

This needs about 450 MiB of disk for the document, about 1 GiB of RAM for `info` and about 1.7 GiB of RAM for `render`. Add `--threads N` or set `GOUGE_THREADS` to change the worker count for field edits, remesh and extraction. Measured numbers are in [../docs/PERFORMANCE.md](../docs/PERFORMANCE.md).
