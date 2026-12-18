# Gouge brand guide (Meridian)

Gouge is a carving tool: it removes material to make a form. The name and the mark follow that idea. The visual system follows Meridian: a calm, dark studio with charcoal and white carrying the interface, and colour reserved for meaning.

**Source note.** The tokens below are the ones implemented in `crates/gouge-app/src/theme.rs` and used by the editor, the viewport renders and the assets in `assets/`. They follow the Meridian v1.1 dark studio palette used by the other opencodepers tools.

## Name and voice

- **Name:** Gouge (capital G in prose; `gouge` in commands and code; `gouge-editor` for the desktop app).
- **Tagline:** "Sculpt with tens of millions of polygons."
- **Short description:** "Free, MIT-licensed sculpting engine for tens of millions of polygons. Rust and wgpu. Native on Linux, macOS and Windows, with a headless CLI and a built-in MCP server."
- **Voice:** calm, precise, direct. Short sentences. Active voice. Say what exists and what does not. No hype. No emoji. No typed glyph icons.
- **Numbers:** name the machine and the method. "13,570,716 triangles, 907.7 MiB peak RSS on the 2 vCPU llvmpipe VM" is a claim. "Blazing fast" is not.

## The mark

The Gouge mark is a stone with one scoop taken out of it, plus the chip that flew off.

- **Geometry:** a filled circle, a second circle the colour of the background that cuts a scoop out of its upper right, and a small filled chip circle below the scoop. It is drawn in code by `theme::draw_mark` with three circles:
  - stone: centre `(-0.14 r, +0.10 r)`, radius `0.80 r`
  - scoop cut: centre `(+0.62 r, -0.56 r)`, radius `0.70 r`
  - chip: centre `(+0.66 r, +0.42 r)`, radius `0.17 r`
  where `r` is the mark radius.
- **Files:** `assets/brand/gouge-mark.svg` (64 x 64 viewBox, `currentColor`, scoop cut with an SVG mask), `assets/brand/gouge-wordmark.svg` (mark plus "Gouge" in Inter SemiBold), `assets/brand/social-card.svg` (1280 x 640).
- **In the app:** `theme::draw_mark` draws the mark in the top bar and on the social card. One colour (white on dark) plus the surface colour for the cut.
- **Rules:**
  - Clear space: half the mark's diameter on every side.
  - Minimum symbol size: 16 px.
  - Keep the scoop at the upper right. Do not rotate or mirror the mark.
  - Do not outline it, tint it, add gradients or shadows, or stretch it.
  - On light or busy backgrounds, place the mark on a solid `BG` or `SURFACE` tile.

## Palette (Meridian dark studio)

Implemented in `crates/gouge-app/src/theme.rs`:

| Token | Hex | Use |
| --- | --- | --- |
| `BG` | `#0B0B0C` | App background, viewport surround, render backdrop |
| `SURFACE` | `#141415` | Panels, cards, top bar, inspector |
| `SURFACE_2` | `#1C1C1E` | Inputs, hover rows, inactive buttons |
| `SURFACE_3` | `#232326` | Active and selected fills |
| `LINE` | `#26262A` | Hairline borders and dividers |
| `LINE_STRONG` | `#3A3A40` | Emphasised borders, selected controls, window frames |
| `TEXT` | `#F4F4F5` | Primary text, `BRAND` fills |
| `MUTED` | `#A1A1A9` | Secondary text, labels, values |
| `FAINT` | `#76767E` | Section labels, hints, status bar meta |
| `BRAND` | `#F4F4F5` | Primary buttons, mark, wordmark |
| `ON_BRAND` | `#0B0B0C` | Text on `BRAND` |
| `SUCCESS` | `#1E9E6A` | Saved, applied, ready |
| `WARNING` | `#C98A1B` | Nothing to act on, no surface under the cursor |
| `DANGER` | `#D64545` | Errors |
| `INFO` | `#4F7CFF` | Neutral progress and informational states |

Rules:

- Dark studio only in v0.1.0.
- Charcoal and white carry the brand. Functional colours appear only on status dots, alerts and validation, never on primary buttons, the mark or decoration.
- Never rely on colour alone for status: the status bar pairs the dot with a sentence.
- No pure black `#000000` or pure white `#FFFFFF` for large surfaces.
- Body text at least 4.5:1 contrast; large text and UI at least 3:1. Do not put muted text below 12 px in the UI.

## Typography

- **UI, headings, body:** Inter (SIL Open Font License), bundled in `crates/gouge-app/assets/fonts/Inter.ttf` and installed at runtime by `theme::setup`.
- **Code, data, shortcuts, status meta:** JetBrains Mono (SIL Open Font License), bundled in `crates/gouge-app/assets/fonts/JetBrainsMono.ttf`.
- **Hierarchy in the app:** top-bar wordmark 15 px, section labels 10.5 px uppercase with wide tracking, body 13 px, small 11 px, monospace 12 px. Metrics are right-aligned with units.
- **SVG preview assets:** font stack `Inter, Helvetica Neue, Arial, sans-serif` and `JetBrains Mono, SFMono-Regular, Consolas, monospace`. The app bundles the real fonts, so screenshots render with Inter and JetBrains Mono.

## Layout and components

- **Grid:** 4 px base; spacing steps 4, 8, 12, 16, 24, 32, 48. Radii: 8 px for buttons, inputs and swatches; 12 px for windows and the dialog panel; 10 px for pills.
- **Borders:** 1 px `LINE` or `LINE_STRONG`. Elevation comes from value steps (`BG` -> `SURFACE` -> `SURFACE_2` -> `SURFACE_3`), not heavy shadows or glass effects.
- **Canvas-first:** the 3D viewport is the largest surface. Chrome is compact, dark and low contrast: 48 px top bar, 52 px left brush rail, 300 px right inspector, 28 px status bar.
- **Icons:** Lucide only, 16 to 20 px, 1.5 to 1.8 px stroke. Every icon-only button has a tooltip. Icon SVG files live in `crates/gouge-app/assets/icons/` and are parsed at build time into `crates/gouge-app/src/icons.rs`. Brush icons: draw = brush, inflate = expand, smooth = waves, flatten = slice, pinch = shrink, grab = move, mask = shield, unmask = shield-off.
- **Buttons:** primary is `BRAND` fill with `ON_BRAND` text. Secondary is `SURFACE_2` with a `LINE` border and `TEXT`. Active tool buttons use `SURFACE_3` with a `LINE_STRONG` border. Disabled controls use `FAINT` text.
- **Empty state:** one Lucide icon, one sentence, one primary action. No cartoons.
- **No fake controls:** unbuilt features are not shown behind dead buttons.

## Copy examples

- Empty editor: "No sculpt open. Create a new sculpt or open a `.gouge` file." Actions: New, Open.
- Status after a stroke: "draw stroke applied. 237,580 triangles, 12 undo steps."
- No surface under the cursor: "No surface under the cursor."
- Remesh done: "Remeshed 144 -> 192 voxels per unit in 320 ms (9,812 active blocks)."
- MCP error: "No document is open. Call create_document or open_document first."

## Preview and showcase style

- Showcase images in `assets/showcase/` come from the real app UI through `gouge-editor --screenshot` (egui-wgpu offscreen on llvmpipe) or from the real wgpu viewport renderer through `gouge render`. They are not mockups. `scripts/build-showcase.sh` regenerates all of them; the `Showcase` workflow runs it and commits the images.
- Captions state how each image was produced and that the cloud VM has no display server.
- 3D renders use the Meridian dark studio backdrop (`#0B0B0C`), a faint floor grid, soft key and fill light, and the four material palettes in `gouge-render`: clay, stone, terracotta, graphite.

## Checklist for new assets or UI

- [ ] Uses only Meridian tokens (or an extension documented here first).
- [ ] No emoji or glyph icons; Lucide only in the UI.
- [ ] Text is real copy; no lorem ipsum; no claims that were not measured.
- [ ] Dark surfaces use Meridian value steps; no pure black.
- [ ] Functional colours used only for status.
- [ ] Mark clear space, orientation and minimum size respected.
- [ ] Every screenshot or render is real output and its caption says how it was made.
