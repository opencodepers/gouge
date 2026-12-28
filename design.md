# Gouge design and visual-quality standard

This is the contributor and agent contract for Gouge's native Rust/egui sculpting editor. It supplements `docs/BRAND.md`, which remains the source of truth for the brand mark, colour roles, typography and product voice.

## Visual identity: GitHub Primer

**Preserve Gouge's existing GitHub Primer-based visual language. Do not replace it with Adobe Spectrum 2, another design system, raw egui defaults or a generic 3D-editor theme.**

- The editor's theme and semantic colour roles are implemented in `crates/gouge-app/src/theme.rs`; read `docs/BRAND.md` before changing the visual identity.
- Use the existing Primer-derived palette, bundled Inter and JetBrains Mono fonts, and GitHub Octicons. Do not introduce glyph icons, icon fonts or unrelated typefaces.
- Reuse existing theme helpers, component drawing functions and layout patterns. Avoid duplicating visual rules across panels.
- Keep both dark and light themes first-class and consistent with the existing brand. The viewport's studio look is intentional; do not flatten it into the surrounding panel palette.
- Do not add gradients, glows, glass effects, decorative shadows or arbitrary colour accents. Preserve the restrained functional use of colour documented in the brand guide.

## Precision is part of correctness

- Use the established spacing rhythm and shared dimensions for every panel inset, control gap, row height and hit target. If a reusable value is missing, introduce it centrally rather than adding local magic numbers.
- Repeated controls, brush rows, inspector fields, tabs, toolbar buttons and status elements must have consistent padding and alignment.
- Centre each Octicon optically inside its hit area. Inspect the gap from the icon to all four edges of its button or border. An icon must never touch one edge while having visibly unequal space elsewhere.
- Keep icon-to-label gaps consistent. Align the icon and text as a single unit, with correct text baselines and optical centres.
- Check border thickness, border-to-content insets, corner joins and focus indicators. No clipping, doubled outlines, uneven corners or accidental 1–2 px drift.
- Hover, pressed, selected, disabled and focused states must not move controls or change their geometry unexpectedly.

## Typography and sculpting data

- Use Inter for interface text and headings; use JetBrains Mono for code, data, shortcuts and status metadata, as documented in `docs/BRAND.md`.
- Keep weights, sizes, line heights and baseline alignment consistent across equivalent controls.
- Numeric values, mesh counts, dimensions and performance data must remain legible and aligned. Do not truncate important values without an established tooltip or detail path.
- Avoid text touching borders, clipping at narrow panels, awkward wraps and labels colliding with viewport overlays.

## Component and interaction coverage

Check the top bar, toolbars, brush inspector, numeric fields, sliders, toggles, material controls, dialogs, file pickers, status bar, viewport overlays, selection handles and any newly introduced panel.

For each changed control, verify applicable default, hover, active, keyboard focus, disabled, error, empty and loading states. Check both themes, keyboard operation, hit target size and focus visibility. Keep the viewport renderer's controls visually coherent with the surrounding Primer chrome.

## Required visual QA

1. Run the actual `gouge-editor` application and inspect the real panel and viewport. A successful compile, unit test or headless engine render alone is not a UI review.
2. Capture screenshots using the editor's supported screenshot path and the existing showcase workflow where appropriate. Keep before/after evidence with the relevant UI change.
3. Inspect the full window at normal size, then enlarge changed controls to at least 300%. Check all four icon insets, icon-to-label gaps, control padding, text baselines, border thickness, focus-ring offsets and clipping.
4. Compare repeated controls side by side across panels. Check both dark and light themes and more than one practical window size.
5. Verify viewport overlays against both studio backgrounds and the active theme; make sure labels and handles do not collide with each other or with panel chrome.
6. Fix every visible defect, retake the screenshots and inspect the corrected result. Do not merely document a defect and leave it in place.
7. Update `docs/BRAND.md` only when the brand rules themselves change; otherwise keep this file aligned with it. Record meaningful visual defects and fixes in the relevant design/decision documentation.

Use screenshot comparison or pixel/layout measurements when available. Automated checks support but do not replace inspection of the rendered editor. If a platform or theme cannot be run, state that limitation and do not claim it was verified.

## Definition of done

A UI change is complete only when it follows Gouge's Primer-based theme and icon rules, has consistent icon spacing and border insets, typography and controls are aligned, no visible defects remain, both themes and relevant states have been checked, and fresh screenshots have been inspected. Run the repository's formatting, clippy and tests for the changed scope.
