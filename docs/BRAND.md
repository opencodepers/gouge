# Gouge brand guide (GitHub Primer, dark and light)

Gouge is a carving tool: it removes material to make a form. The name and the mark follow that idea. Since v1.3.0 the editor interface, its screenshots and the showcase assets follow **GitHub Primer**: a calm, systematic interface built from Primer's colour tokens for a **dark** and a **light** theme, 4 px spacing and Primer component shapes. Colour is reserved for meaning and for the one green primary action.

**Source note.** The tokens below are the ones implemented in `crates/gouge-app/src/theme.rs` (as functions: `bg()`, `surface()`, `text()`, ... selected by `ThemeMode::{Dark, Light}`) and used by the editor and the screenshots in `assets/`. They are a curated port of the `@primer/primitives` colour scales for dark and light. The headless renderer uses the same values for the light backdrop (`RenderSettings.light_background`); 3D renders keep the dark studio backdrop unless `--theme light` is requested for screenshots.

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
- **In the app:** `theme::draw_mark` draws the mark in the top bar in `brand()` on the current theme background (blue `#2F81F7` dark, `#0969DA` light), with the surface colour for the cut.
- **Rules:**
  - Clear space: half the mark's diameter on every side.
  - Minimum symbol size: 16 px.
  - Keep the scoop at the upper right. Do not rotate or mirror the mark.
  - Do not outline it, tint it, add gradients or shadows, or stretch it.
  - On light or busy backgrounds, place the mark on a solid `bg()` or `surface()` tile.

## Palette (Primer tokens)

Implemented in `crates/gouge-app/src/theme.rs` after the `@primer/primitives` scales:

| Token (function) | Dark | Light | Primer source | Use |
| --- | --- | --- | --- | --- |
| `bg()` | `#0D1117` | `#FFFFFF` | `canvas.default` | App background, viewport surround (dark), panels' base |
| `surface()` | `#151B23` | `#F6F8FA` | `canvas.subtle` | Panels, cards, top bar, inspector |
| `surface_2()` | `#1F2630` | `#EAEEF2` | `neutral.muted` | Inputs, hover rows, inactive buttons |
| `surface_3()` | `#262C36` | `#DDE3EA` | `neutral.subtle` | Active and selected fills |
| `line()` | `#21262D` | `#D8DEE4` | `border.muted` | Hairline borders and dividers |
| `line_strong()` | `#30363D` | `#B7C0CA` | `border.default` | Control and panel borders, selected controls |
| `text()` | `#E6EDF3` | `#1F2328` | `fg.default` | Primary text |
| `muted()` | `#9198A1` | `#59636E` | `fg.muted` | Secondary text, labels |
| `faint()` | `#6E7681` | `#6E7781` | `fg.subtle` | Section labels, hints, status meta |
| `brand()` | `#2F81F7` | `#0969DA` | `accent.fg` | Links, focus rings, selected outlines, mark |
| `on_brand()` | `#FFFFFF` | `#FFFFFF` | `fg.onEmphasis` | Text on an accent fill |
| `success()` | `#3FB950` | `#1A7F37` | `success.fg` | Saved, applied, ready |
| `warning()` | `#D29922` | `#9A6700` | `attention.fg` | Nothing to act on, no surface under the cursor |
| `danger()` | `#F85149` | `#CF222E` | `danger.fg` | Errors |
| `info()` | same as `brand()` | same as `brand()` | `accent.fg` | Neutral progress and informational states |
| `primary()` | `#238636` | `#1F883D` | `btn-primary-bg` | Primary action buttons (Unwrap, Bake maps, Export colour map) |
| `primary_hover()` | `#2EA043` | `#1A7F37` | `btn-primary-bg` hover | Primary button hover |
| `on_danger()` | `#FFFFFF` | `#FFFFFF` | `fg.onEmphasis` | Error text on a danger fill |

Rules:

- Both themes are first-class: the top-bar sun/moon button toggles `theme::toggle()` and repaints; `gouge-editor --theme dark|light` selects the mode at start and for screenshots.
- The canvas carries the interface. Functional colours appear only on status dots, alerts, validation and the one green primary button; `brand()` blue marks selection and focus.
- Never rely on colour alone for status: the status bar pairs the dot with a sentence.
- Dark surfaces use Primer value steps; light surfaces use Primer's white/subtle/muted steps, never a dimmed dark theme.
- Body text at least 4.5:1 contrast; large text and UI at least 3:1. Do not put muted text below 12 px in the UI.
- The UV canvas checker, island tints, wireframe and blue seam lines are part of the UI: the checker and wireframe follow the active theme (`uv_view::UvCanvas::image`).

## Typography

- **UI, headings, body:** Inter (SIL Open Font License), bundled in `crates/gouge-app/assets/fonts/Inter.ttf` and installed at runtime by `theme::setup`.
- **Code, data, shortcuts, status meta:** JetBrains Mono (SIL Open Font License), bundled in `crates/gouge-app/assets/fonts/JetBrainsMono.ttf`.
- **Hierarchy in the app:** top-bar wordmark 15 px, section labels 10.5 px uppercase with wide tracking, body 13 px, small 11 px, monospace 12 px. Metrics are right-aligned with units.
- **SVG preview assets:** font stack `Inter, Helvetica Neue, Arial, sans-serif` and `JetBrains Mono, SFMono-Regular, Consolas, monospace`. The app bundles the real fonts, so screenshots render with Inter and JetBrains Mono.

## Layout and components

- **Grid:** 4 px base; spacing steps 4, 8, 12, 16, 24, 32, 48. Radii: Primer-style 4 to 8 px for buttons, inputs, cards and the UV canvas (6 px), 12 px for the dialog panel, pills fully rounded.
- **Borders:** 1 px `line()` or `line_strong()`. Elevation comes from value steps (`bg()` -> `surface()` -> `surface_2()` -> `surface_3()`), not heavy shadows or glass effects.
- **Canvas-first:** the 3D viewport is the largest surface. Chrome is compact and low contrast: 48 px top bar, 52 px left brush rail, 300 px right inspector, 28 px status bar.
- **Inspector tabs:** a six-tab grid in two rows of three buttons — **Sculpt**, **Paint**, **UV** / **Topology**, **Subtools**, **Export** — so every tab stays one click away at 1440 x 900. The selected tab uses the `brand()` outline and `surface_3()` fill.
- **Buttons:** primary is `primary()` fill with white text; secondary is `surface_2()` with a `line_strong()` border and `text()`; active tool buttons use `surface_3()` with a `line_strong()` border or `brand()` outline; disabled controls use `faint()` text. Segment rows (Space, Format, Atlas, Resolution, falloff) share one pill-shaped component.
- **Cards:** sculpt layers are Primer-style cards (`surface_2()` fill, `line()` border, `brand()` outline when selected) with an Octicon action row, inline name field and opacity slider.
- **Icons:** GitHub **Octicons only** — 44 unmodified 16 px SVGs from <https://github.com/primer/octicons> (MIT, licence in `crates/gouge-app/assets/octicons/LICENSE.txt`), rasterized to white 64x64 RGBA masks by `scripts/gen-octicons.py` (`--check` verifies), embedded in `crates/gouge-app/src/icons.rs` and drawn tinted at 16 to 20 px. Every icon-only button has a tooltip. No typed glyphs or emoji anywhere in the UI. Legacy call-site names (`brush`, `eraser`, `layers`, `folder-open`, `trash-2`, `crop`, `palette`, ...) resolve through an alias table to shipped Octicons.
- **Empty state:** one Octicon, one sentence, one primary action. No cartoons.
- **No fake controls:** unbuilt features are not shown behind dead buttons.

## Copy examples

- Empty editor: "No sculpt open. Create a new sculpt or open a `.gouge` file." Actions: New, Open.
- Status after a stroke: "draw stroke applied. 237,580 triangles, 12 undo steps."
- No surface under the cursor: "No surface under the cursor."
- Remesh done: "Remeshed 144 -> 192 voxels per unit in 320 ms (9,812 active blocks)."
- Unwrap done: "Unwrapped UVs: 56 islands, 0 fallback, mean distortion 0.008, max 0.196, coverage 52.3%."
- Bake done: "Baked 6 map(s) in 679 ms: UV layout, png8, coverage 52.3% -> bake/".
- MCP error: "No document is open. Call create_document or open_document first."

## Preview and showcase style

- Showcase images in `assets/showcase/` come from the real app UI through `gouge-editor --screenshot` (egui-wgpu offscreen on llvmpipe) or from the real wgpu viewport renderer through `gouge render`. They are not mockups. `scripts/build-v13-showcase.sh` regenerates the v1.3.0 screenshots in both themes; the `Showcase` workflow runs the full showcase script and commits the images.
- Captions state how each image was produced and that the cloud VM has no display server.
- Editor screenshots since v1.3.0 are labelled `v13-...-dark.png` and `v13-...-light.png`; the dark theme uses the Primer dark tokens (`bg()` `#0D1117`), the light theme the Primer light tokens (`#FFFFFF`), and the light screenshot uses the light viewport backdrop.
- 3D renders keep the dark studio backdrop (`#0B0B0C`), a faint floor grid, soft key and fill light, and the four material palettes in `gouge-render`: clay, stone, terracotta, graphite.

## Checklist for new assets or UI

- [ ] Uses only Primer tokens from `theme.rs` (or extends this guide first).
- [ ] Works in both dark and light themes; no hard-coded colours outside `theme.rs` / `uv_view.rs` / `icons.rs`.
- [ ] No emoji or typed glyphs; Octicons only in the UI.
- [ ] Text is real copy; no lorem ipsum; no claims that were not measured.
- [ ] Dark surfaces use Primer dark steps, light surfaces Primer light steps.
- [ ] Functional colours used only for status, selection and the primary action.
- [ ] Mark clear space, orientation and minimum size respected.
- [ ] Every screenshot or render is real output and its caption says how it was made (theme, binary, machine, llvmpipe).
