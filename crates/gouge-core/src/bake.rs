//! Bake maps from a sculpt volume: world-space normal, ambient occlusion and cavity.
//!
//! The sculpt has no UVs, so each map is an orthographic projection of the active level in one
//! of six axis-aligned views. For every output pixel a ray is traced against the signed distance
//! field (sphere tracing on the sparse volume, started at the bounding box entry), the hit point
//! is refined with one Newton step, and the map value is computed there from the field:
//!
//! - `normal.png`: world-space surface normal, encoded `n * 0.5 + 0.5` into RGB.
//! - `ao.png`: ambient occlusion, 8-bit grey. Rays over the hemisphere around the normal are
//!   tested against the field; 255 is fully open, 0 is fully occluded.
//! - `cavity.png`: 8-bit grey from the Laplacian of the field at the hit point, normalised by
//!   the sample radius. Flat is 128, convex ridges are brighter and concave cavities are darker.
//!
//! Rows are independent, so they are split across worker threads (`crate::threads`). Every
//! pixel is a pure function of the volume and the options, so the maps are bit-identical for
//! one thread and for many.

use crate::imageio::{ExrCompression, ExrWriteOptions, MAX_EXR_TILE};
use crate::threads;
use crate::volume::{block_of, li, local_of, BCoord, Block, Volume, BAND};
use glam::Vec3;
use serde::Serialize;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Map names in output order.
pub const MAP_NAMES: [&str; 3] = ["normal", "ao", "cavity"];

/// View names in the order used by the CLI, MCP and editor selectors.
pub const VIEW_NAMES: [&str; 6] = ["front", "back", "right", "left", "top", "bottom"];

/// Smallest and largest bake resolution (pixels per side).
pub const MIN_RESOLUTION: u32 = 16;
pub const MAX_RESOLUTION: u32 = 4096;

/// Orthographic view direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BakeView {
    /// Camera looks along -Z, up is +Y.
    Front,
    /// Camera looks along +Z, up is +Y.
    Back,
    /// Camera on +X looks along -X, up is +Y.
    Right,
    /// Camera on -X looks along +X, up is +Y.
    Left,
    /// Camera on +Y looks along -Y.
    Top,
    /// Camera on -Y looks along +Y.
    Bottom,
}

impl BakeView {
    pub fn name(self) -> &'static str {
        match self {
            BakeView::Front => "front",
            BakeView::Back => "back",
            BakeView::Right => "right",
            BakeView::Left => "left",
            BakeView::Top => "top",
            BakeView::Bottom => "bottom",
        }
    }

    pub fn parse(s: &str) -> Option<BakeView> {
        VIEW_NAMES.iter().position(|n| *n == s).map(|i| {
            [
                BakeView::Front,
                BakeView::Back,
                BakeView::Right,
                BakeView::Left,
                BakeView::Top,
                BakeView::Bottom,
            ][i]
        })
    }

    /// Ray direction (into the screen) and screen-up vector.
    pub fn basis(self) -> (Vec3, Vec3) {
        match self {
            BakeView::Front => (Vec3::new(0.0, 0.0, -1.0), Vec3::Y),
            BakeView::Back => (Vec3::new(0.0, 0.0, 1.0), Vec3::Y),
            BakeView::Right => (Vec3::new(-1.0, 0.0, 0.0), Vec3::Y),
            BakeView::Left => (Vec3::new(1.0, 0.0, 0.0), Vec3::Y),
            BakeView::Top => (Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 0.0, -1.0)),
            BakeView::Bottom => (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
        }
    }
}

impl std::fmt::Display for BakeView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Bake settings.
#[derive(Clone, Debug)]
pub struct BakeOptions {
    /// Square output size in pixels (16 to 4096).
    pub resolution: u32,
    pub view: BakeView,
    pub normal: bool,
    pub ao: bool,
    pub cavity: bool,
    /// Hemisphere directions sampled for ambient occlusion (1 to 64).
    pub ao_directions: u32,
    /// Distance samples along each AO direction (1 to 16).
    pub ao_steps: u32,
    /// AO trace length in voxels of the active level.
    pub ao_radius_voxels: f32,
    /// Sphere radius of the cavity Laplacian, in voxels.
    pub cavity_radius_voxels: f32,
}

impl Default for BakeOptions {
    fn default() -> Self {
        Self {
            resolution: 1024,
            view: BakeView::Front,
            normal: true,
            ao: true,
            cavity: true,
            ao_directions: 12,
            ao_steps: 6,
            ao_radius_voxels: 16.0,
            cavity_radius_voxels: 4.0,
        }
    }
}

impl BakeOptions {
    /// True when no map is selected.
    pub fn no_maps(&self) -> bool {
        !self.normal && !self.ao && !self.cavity
    }

    /// Validate the options against the supported ranges.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&self.resolution) {
            return Err(format!(
                "bake resolution {} is outside {MIN_RESOLUTION}..={MAX_RESOLUTION}",
                self.resolution
            ));
        }
        if self.no_maps() {
            return Err("no maps selected: enable at least one of normal, ao, cavity".to_owned());
        }
        if !(1..=64).contains(&self.ao_directions) {
            return Err("ao_directions must be in 1..=64".to_owned());
        }
        if !(1..=16).contains(&self.ao_steps) {
            return Err("ao_steps must be in 1..=16".to_owned());
        }
        if !(self.ao_radius_voxels.is_finite() && self.ao_radius_voxels > 0.0) {
            return Err("ao_radius_voxels must be positive".to_owned());
        }
        if !(self.cavity_radius_voxels.is_finite() && self.cavity_radius_voxels > 0.0) {
            return Err("cavity_radius_voxels must be positive".to_owned());
        }
        Ok(())
    }
}

/// One baked PNG file.
#[derive(Clone, Debug, Serialize)]
pub struct BakeFile {
    pub map: String,
    pub file_name: String,
    pub width: u32,
    pub height: u32,
    /// File size in bytes.
    pub bytes: u64,
    /// Output format: `png8`, `png16` or `exr`.
    pub format: String,
    /// File contents (not part of the JSON output).
    #[serde(skip)]
    pub data: Vec<u8>,
}

/// Result of one bake.
#[derive(Clone, Debug, Serialize)]
pub struct BakeResult {
    pub resolution: u32,
    pub view: String,
    pub files: Vec<BakeFile>,
    /// Pixels that hit the surface.
    pub hits: u64,
    /// Fraction of pixels that hit the surface (0..1).
    pub coverage: f32,
    /// Wall time of the bake in milliseconds (excluding file writes).
    pub ms: f64,
}

/// Map names of a UV-space bake, in output order. The last two are the multi-scale maps
/// (v1.7.0): `ao_wide` and `curvature_wide` use wider sample radii than `ao` and `curvature`.
pub const UV_MAP_NAMES: [&str; 8] = [
    "normal",
    "ao",
    "cavity",
    "curvature",
    "thickness",
    "color",
    "ao_wide",
    "curvature_wide",
];
/// Default wide AO radius in voxels of the active level (four times the default AO radius).
pub const DEFAULT_AO_WIDE_RADIUS_VOXELS: f32 = 64.0;
/// Default wide curvature radius in voxels of the active level (four times the default).
pub const DEFAULT_CURVATURE_WIDE_RADIUS_VOXELS: f32 = 16.0;

/// Output format of baked maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BakeFormat {
    /// 8-bit PNG (RGB for normal and colour, grey for the scalar maps).
    Png8,
    /// 16-bit PNG (RGB16 for normal and colour, grey16 for the scalar maps).
    Png16,
    /// Uncompressed half-float RGB OpenEXR.
    Exr,
    /// Uncompressed 32-bit float OpenEXR (v1.8.0): RGB for normal and colour, one `Y`
    /// channel for AO, curvature and the other scalar maps, unclamped.
    Exr32,
}

impl BakeFormat {
    pub const NAMES: [&str; 4] = ["png", "png16", "exr", "exr32"];

    pub fn name(self) -> &'static str {
        match self {
            BakeFormat::Png8 => "png8",
            BakeFormat::Png16 => "png16",
            BakeFormat::Exr => "exr",
            BakeFormat::Exr32 => "exr32",
        }
    }

    /// Short selector label used by CLI and editor.
    pub fn label(self) -> &'static str {
        match self {
            BakeFormat::Png8 => "png",
            BakeFormat::Png16 => "png16",
            BakeFormat::Exr => "exr",
            BakeFormat::Exr32 => "exr32",
        }
    }

    pub fn parse(s: &str) -> Option<BakeFormat> {
        match s.to_ascii_lowercase().as_str() {
            "png" | "png8" | "png-8" | "8" => Some(BakeFormat::Png8),
            "png16" | "png-16" | "16" => Some(BakeFormat::Png16),
            "exr" | "openexr" | "half" => Some(BakeFormat::Exr),
            "exr32" | "exr-32" | "exr_f32" | "float" | "openexr32" => Some(BakeFormat::Exr32),
            _ => None,
        }
    }

    /// File extension of this format.
    pub fn ext(self) -> &'static str {
        match self {
            BakeFormat::Png8 | BakeFormat::Png16 => "png",
            BakeFormat::Exr | BakeFormat::Exr32 => "exr",
        }
    }
}

impl std::fmt::Display for BakeFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Tangent space of a normal map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NormalSpace {
    /// World-space normals (the existing world-space bake always uses this).
    Object,
    /// Tangent-space normals in the UV tangent frame (per-triangle tangent and bitangent).
    Tangent,
}

impl NormalSpace {
    pub const NAMES: [&str; 2] = ["object", "tangent"];

    pub fn name(self) -> &'static str {
        match self {
            NormalSpace::Object => "object",
            NormalSpace::Tangent => "tangent",
        }
    }

    pub fn parse(s: &str) -> Option<NormalSpace> {
        match s.to_ascii_lowercase().as_str() {
            "object" | "world" => Some(NormalSpace::Object),
            "tangent" => Some(NormalSpace::Tangent),
            _ => None,
        }
    }
}

impl std::fmt::Display for NormalSpace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Settings for a UV-space bake. Every map can be switched on or off and can have its own
/// output resolution; a per-map resolution of 0 means "use `resolution`".
#[derive(Clone, Debug)]
pub struct UvBakeOptions {
    /// Default square output size in pixels for maps without their own resolution.
    pub resolution: u32,
    /// Per-map resolution in `UV_MAP_NAMES` order; 0 uses `resolution`.
    pub map_res: [u32; 8],
    pub normal: bool,
    pub ao: bool,
    pub cavity: bool,
    pub curvature: bool,
    pub thickness: bool,
    /// Per-vertex polypaint colour map (through the UV layout).
    pub color: bool,
    /// Wide-radius ambient occlusion map `ao_wide` (multi-scale AO).
    pub ao_wide: bool,
    /// Wide-radius curvature map `curvature_wide` (multi-scale curvature).
    pub curvature_wide: bool,
    /// AO trace length of `ao_wide` in voxels of the active level.
    pub ao_wide_radius_voxels: f32,
    /// Laplacian radius of `curvature_wide` in voxels of the active level.
    pub curvature_wide_radius_voxels: f32,
    /// Selective bake: AO, cavity and curvature only change texels inside the lasso selection.
    /// Unselected texels keep the neutral value (AO 1.0, cavity and curvature 0.5); soft
    /// selection weights blend between the neutral value and the baked value.
    pub select_only: bool,
    pub format: BakeFormat,
    pub normal_space: NormalSpace,
    /// Hemisphere directions sampled for ambient occlusion (1 to 64).
    pub ao_directions: u32,
    /// Distance samples along each AO direction (1 to 16).
    pub ao_steps: u32,
    /// AO trace length in voxels of the active level.
    pub ao_radius_voxels: f32,
    /// Sphere radius of the cavity and curvature Laplacian, in voxels.
    pub cavity_radius_voxels: f32,
    /// Steps of the inward thickness march (1 to 256).
    pub thickness_steps: u32,
    /// March length of the thickness map in voxels of the active level.
    pub thickness_max_voxels: f32,
    /// Edge bleed in pixels: uncovered pixels within this distance of an island copy the
    /// nearest covered pixel so mip chains do not bleed background colour (0 to 32).
    pub padding: u32,
    /// Cone-traced ambient occlusion (v1.8.0): trace `ao_samples` rays inside a cone of
    /// half-angle `ao_cone_deg` around the surface normal instead of the 12-direction
    /// horizon estimate. Both `ao` and `ao_wide` use it.
    pub ao_cone: bool,
    /// Rays traced per texel in cone-traced AO (1 to 256).
    pub ao_samples: u32,
    /// Half-angle of the AO sample cone in degrees (0 to 90; 90 is the full hemisphere).
    pub ao_cone_deg: f32,
    /// Denoise passes over the AO map (0 to 4). 0 leaves the raw trace. Blur mode averages
    /// over a 3 x 3 neighbourhood; bilateral mode uses a 5 x 5 range-weighted filter (v1.9.0).
    pub ao_denoise: u32,
    /// AO denoise filter (v1.9.0): `Blur` is the v1.8.0 3 x 3 weighted average, `Bilateral`
    /// is a 5 x 5 filter that keeps edges (default).
    pub ao_denoise_mode: AoDenoiseMode,
    /// EXR compression for float EXR outputs (v1.9.0); default none (v1.8.0 behaviour).
    pub exr_compression: ExrCompression,
    /// Optional square EXR tile edge for float EXR outputs (v1.9.0); default scanlines.
    pub exr_tiles: Option<u32>,
    /// Per-tile resolution overrides `(tile, resolution)` for multi-tile bakes (v1.9.0).
    /// Tiles not listed use `res_for(map)`. Resolutions apply to every map of that tile.
    pub tile_res: Vec<(u32, u32)>,
    /// Per-material file naming (v1.10.0): when `Some(material)` every file is named
    /// `{map}_{material}_{udim}.*` (e.g. `normal_clay_1001.png`); `None` keeps the v1.9.0
    /// names (`normal_1001.png`, or `normal.png` for a single-tile layout). The material
    /// name is sanitised with [`material_slug`].
    pub material: Option<String>,
    /// Mirrored-island bake reuse (v1.10.0, UV bake only): detect mirrored UV island pairs,
    /// shade one island of each pair and fill the other from its buffer. Default true; no
    /// effect when the layout has no mirrored pair.
    pub mirror_reuse: bool,
}

impl Default for UvBakeOptions {
    fn default() -> Self {
        Self {
            resolution: 1024,
            map_res: [0; 8],
            normal: true,
            ao: true,
            cavity: true,
            curvature: false,
            thickness: false,
            color: false,
            ao_wide: false,
            curvature_wide: false,
            ao_wide_radius_voxels: DEFAULT_AO_WIDE_RADIUS_VOXELS,
            curvature_wide_radius_voxels: DEFAULT_CURVATURE_WIDE_RADIUS_VOXELS,
            select_only: false,
            format: BakeFormat::Png8,
            normal_space: NormalSpace::Tangent,
            ao_directions: 12,
            ao_steps: 6,
            ao_radius_voxels: 16.0,
            cavity_radius_voxels: 4.0,
            thickness_steps: 64,
            thickness_max_voxels: 48.0,
            padding: 4,
            ao_cone: false,
            ao_samples: DEFAULT_AO_SAMPLES,
            ao_cone_deg: 60.0,
            ao_denoise: 1,
            ao_denoise_mode: AoDenoiseMode::Bilateral,
            exr_compression: ExrCompression::None,
            exr_tiles: None,
            tile_res: Vec::new(),
            material: None,
            mirror_reuse: true,
        }
    }
}

impl UvBakeOptions {
    /// Index of a map name in `UV_MAP_NAMES`.
    pub fn map_index(name: &str) -> Option<usize> {
        UV_MAP_NAMES.iter().position(|n| *n == name)
    }

    /// True when no map is selected.
    pub fn no_maps(&self) -> bool {
        !self.normal
            && !self.ao
            && !self.cavity
            && !self.curvature
            && !self.thickness
            && !self.color
            && !self.ao_wide
            && !self.curvature_wide
    }

    /// True when the named map is selected.
    pub fn enabled(&self, name: &str) -> bool {
        match name {
            "normal" => self.normal,
            "ao" => self.ao,
            "cavity" => self.cavity,
            "curvature" => self.curvature,
            "thickness" => self.thickness,
            "color" => self.color,
            "ao_wide" => self.ao_wide,
            "curvature_wide" => self.curvature_wide,
            _ => false,
        }
    }

    /// Output resolution of the named map.
    pub fn res_for(&self, name: &str) -> u32 {
        match Self::map_index(name) {
            Some(i) if self.map_res[i] != 0 => self.map_res[i],
            _ => self.resolution,
        }
    }

    /// Validate the options against the supported ranges.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&self.resolution) {
            return Err(format!(
                "bake resolution {} is outside {MIN_RESOLUTION}..={MAX_RESOLUTION}",
                self.resolution
            ));
        }
        for (i, name) in UV_MAP_NAMES.iter().enumerate() {
            let r = self.map_res[i];
            if r != 0 && !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&r) {
                return Err(format!(
                    "{name} resolution {r} is outside {MIN_RESOLUTION}..={MAX_RESOLUTION}"
                ));
            }
        }
        if self.no_maps() {
            return Err(
                "no maps selected: enable at least one of normal, ao, cavity, curvature, thickness, color, ao_wide, curvature_wide"
                    .to_owned(),
            );
        }
        validate_exr_and_tiles(self.exr_compression, self.exr_tiles, &self.tile_res)?;
        if !(self.ao_wide_radius_voxels.is_finite() && self.ao_wide_radius_voxels > 0.0) {
            return Err("ao_wide_radius_voxels must be positive".to_owned());
        }
        if !(self.curvature_wide_radius_voxels.is_finite()
            && self.curvature_wide_radius_voxels > 0.0)
        {
            return Err("curvature_wide_radius_voxels must be positive".to_owned());
        }
        if !(1..=64).contains(&self.ao_directions) {
            return Err("ao_directions must be in 1..=64".to_owned());
        }
        if !(1..=16).contains(&self.ao_steps) {
            return Err("ao_steps must be in 1..=16".to_owned());
        }
        if !(self.ao_radius_voxels.is_finite() && self.ao_radius_voxels > 0.0) {
            return Err("ao_radius_voxels must be positive".to_owned());
        }
        if !(self.cavity_radius_voxels.is_finite() && self.cavity_radius_voxels > 0.0) {
            return Err("cavity_radius_voxels must be positive".to_owned());
        }
        if !(1..=256).contains(&self.thickness_steps) {
            return Err("thickness_steps must be in 1..=256".to_owned());
        }
        if !(self.thickness_max_voxels.is_finite() && self.thickness_max_voxels > 0.0) {
            return Err("thickness_max_voxels must be positive".to_owned());
        }
        if self.padding > 32 {
            return Err("padding must be in 0..=32 pixels".to_owned());
        }
        if !(1..=256).contains(&self.ao_samples) {
            return Err("ao_samples must be in 1..=256".to_owned());
        }
        if !(self.ao_cone_deg.is_finite() && (0.0..=90.0).contains(&self.ao_cone_deg)) {
            return Err("ao_cone_deg must be in 0..=90 degrees".to_owned());
        }
        if self.ao_denoise > 4 {
            return Err("ao_denoise must be in 0..=4 passes".to_owned());
        }
        Ok(())
    }

    /// Output resolution of one UDIM tile: its `tile_res` override when present, otherwise
    /// the per-map / default resolution.
    pub fn res_for_tile(&self, map: &str, tile: u32) -> u32 {
        self.tile_res
            .iter()
            .find(|(t, _)| *t == tile)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| self.res_for(map))
    }

    /// EXR writer options for this bake.
    pub fn exr_options(&self) -> ExrWriteOptions {
        ExrWriteOptions {
            compression: self.exr_compression,
            tiles: self.exr_tiles,
        }
    }
}

fn validate_exr_and_tiles(
    _compression: ExrCompression,
    tiles: Option<u32>,
    tile_res: &[(u32, u32)],
) -> Result<(), String> {
    if let Some(t) = tiles {
        if !(1..=MAX_EXR_TILE).contains(&t) {
            return Err(format!("EXR tile size {t} is outside 1..={MAX_EXR_TILE}"));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for &(tile, res) in tile_res {
        if tile >= crate::uv::MAX_UDIM_TILES {
            return Err(format!(
                "per-tile resolution tile {tile} is outside 0..{}",
                crate::uv::MAX_UDIM_TILES - 1
            ));
        }
        if !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&res) {
            return Err(format!(
                "tile {tile} resolution {res} is outside {MIN_RESOLUTION}..={MAX_RESOLUTION}"
            ));
        }
        if !seen.insert(tile) {
            return Err(format!("tile {tile} has more than one resolution entry"));
        }
    }
    Ok(())
}

/// Map names of a high-to-low cage bake, in output order.
pub const CAGE_MAP_NAMES: [&str; 3] = ["normal", "ao", "curvature"];
/// Smallest and largest cage envelope in world units.
pub const MIN_CAGE_ENVELOPE: f32 = 0.0;
pub const MAX_CAGE_ENVELOPE: f32 = 2.0;
/// Smallest and largest per-vertex bake margin in world units.
pub const MIN_CAGE_MARGIN: f32 = -0.5;
pub const MAX_CAGE_MARGIN: f32 = 0.5;
/// Largest secondary ray tilt of the offset-shell cage projection, in degrees.
pub const MAX_CAGE_CONE_DEG: f32 = 60.0;
/// Default cone-traced AO samples per texel (v1.9.0). The measured quality gain from 64
/// samples over 32 was small (AO mean 157.00 -> 158.00), so 32 is the default.
pub const DEFAULT_AO_SAMPLES: u32 = 32;
/// Named cone-traced AO quality presets: default (32), quality (64), high (128).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AoQualityPreset {
    Default,
    Quality,
    High,
}

impl AoQualityPreset {
    pub const ALL: [AoQualityPreset; 3] = [
        AoQualityPreset::Default,
        AoQualityPreset::Quality,
        AoQualityPreset::High,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AoQualityPreset::Default => "default",
            AoQualityPreset::Quality => "quality",
            AoQualityPreset::High => "high",
        }
    }

    /// Selector label with the sample count.
    pub fn label(self) -> &'static str {
        match self {
            AoQualityPreset::Default => "Default (32)",
            AoQualityPreset::Quality => "Quality (64)",
            AoQualityPreset::High => "High (128)",
        }
    }

    pub fn samples(self) -> u32 {
        match self {
            AoQualityPreset::Default => 32,
            AoQualityPreset::Quality => 64,
            AoQualityPreset::High => 128,
        }
    }

    pub fn parse(s: &str) -> Option<AoQualityPreset> {
        match s.to_ascii_lowercase().as_str() {
            "default" | "32" => Some(AoQualityPreset::Default),
            "quality" | "64" => Some(AoQualityPreset::Quality),
            "high" | "128" => Some(AoQualityPreset::High),
            _ => None,
        }
    }
}

/// AO denoise filter (v1.9.0).
pub const AO_DENOISE_NAMES: [&str; 2] = ["blur", "bilateral"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AoDenoiseMode {
    /// v1.8.0 3 x 3 weighted average (centre 4, edges 2, corners 1) over covered neighbours.
    Blur,
    /// 5 x 5 range-weighted bilateral filter over covered neighbours: spatial sigma 1.5 px,
    /// range sigma 0.08 (AO units), so detail edges keep their contrast.
    #[default]
    Bilateral,
}

impl AoDenoiseMode {
    pub fn name(self) -> &'static str {
        match self {
            AoDenoiseMode::Blur => "blur",
            AoDenoiseMode::Bilateral => "bilateral",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AoDenoiseMode::Blur => "Blur",
            AoDenoiseMode::Bilateral => "Bilateral",
        }
    }

    pub fn parse(s: &str) -> Option<AoDenoiseMode> {
        match s.to_ascii_lowercase().as_str() {
            "blur" | "gaussian" => Some(AoDenoiseMode::Blur),
            "bilateral" => Some(AoDenoiseMode::Bilateral),
            _ => None,
        }
    }
}

impl std::fmt::Display for AoDenoiseMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// How a cage bake finds the high surface (v1.8.0; `Mesh` added in v1.9.0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CageMode {
    /// The v1.7.0 cage: one ray per texel from `point + normal * envelope` along `-normal`.
    /// Default, so existing files, CLI calls and tests keep the old behaviour.
    Ray,
    /// Offset-shell projection: the low mesh is pushed out along its vertex normals by
    /// `envelope + margin` (the per-vertex bake margin) to make an outer shell, and pulled
    /// in to `margin - envelope` for an inner bound; several rays inside a cone of half-angle
    /// `cone_deg` are cast from the outer shell inward, and the high hit nearest to the low
    /// point inside the shell wins.
    Offset,
    /// Editable cage mesh (v1.9.0): rays start at the interpolated position of the edited
    /// cage mesh (`CageBakeOptions::cage_mesh`), which the user can push, smooth, inflate,
    /// deflate or reset to auto. Rays are cast inward like the offset shell; the high hit
    /// nearest to the low point wins.
    Mesh,
}

impl CageMode {
    pub const NAMES: [&str; 3] = ["ray", "offset", "mesh"];

    pub fn name(self) -> &'static str {
        match self {
            CageMode::Ray => "ray",
            CageMode::Offset => "offset",
            CageMode::Mesh => "mesh",
        }
    }

    /// Short selector label used by CLI and editor.
    pub fn label(self) -> &'static str {
        match self {
            CageMode::Ray => "Cage ray",
            CageMode::Offset => "Offset shell",
            CageMode::Mesh => "Cage mesh",
        }
    }

    pub fn parse(s: &str) -> Option<CageMode> {
        match s.to_ascii_lowercase().as_str() {
            "ray" | "cage" | "single" => Some(CageMode::Ray),
            "offset" | "shell" | "offset-shell" => Some(CageMode::Offset),
            "mesh" | "cage-mesh" | "editable" => Some(CageMode::Mesh),
            _ => None,
        }
    }
}

impl std::fmt::Display for CageMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Settings for a high-to-low cage bake: cast from a cage around the low mesh (the active
/// level's mesh) inward to the high source and bake the detail into the low mesh's UV layout
/// and smoothed vertex tangent frame.
#[derive(Clone, Debug)]
pub struct CageBakeOptions {
    /// Default square output size in pixels.
    pub resolution: u32,
    /// Per-map resolution in `CAGE_MAP_NAMES` order; 0 uses `resolution`.
    pub map_res: [u32; 3],
    /// Cage envelope in world units: the ray for every low surface point starts at
    /// `point + normal * envelope` and marches inward along `-normal` to the high surface.
    pub envelope: f32,
    pub normal: bool,
    pub ao: bool,
    pub curvature: bool,
    pub format: BakeFormat,
    /// Hemisphere directions sampled for ambient occlusion (1 to 64).
    pub ao_directions: u32,
    /// Distance samples along each AO direction (1 to 16).
    pub ao_steps: u32,
    /// AO trace length in voxels of the high level.
    pub ao_radius_voxels: f32,
    /// Sphere radius of the curvature Laplacian, in voxels of the high level.
    pub curvature_radius_voxels: f32,
    /// Edge bleed in pixels around UV islands (0 to 32).
    pub padding: u32,
    /// Selective bake: AO and curvature only change texels inside the lasso selection.
    pub select_only: bool,
    /// Cage projection mode: `Ray` keeps the v1.7.0 single ray; `Offset` uses the offset
    /// shell; `Mesh` uses the editable cage mesh (v1.9.0).
    pub mode: CageMode,
    /// Fallback per-vertex bake margin in world units (-0.5 to 0.5), used by vertices with no
    /// painted margin: each low vertex of the offset shell is pushed by
    /// `envelope + margin` along its normal. Positive moves the shell outward, negative pulls
    /// it inside the low surface. Offset shell only.
    pub margin: f32,
    /// Painted per-vertex bake margins (v1.9.0), one value per low mesh vertex; `NaN` means
    /// "not painted" and uses `margin`. Clamped to `MIN_CAGE_MARGIN..=MAX_CAGE_MARGIN`.
    /// Interpolated per texel for both the offset-shell bounds and the cone rays.
    pub vertex_margin: Option<Vec<f32>>,
    /// Edited cage mesh positions (v1.9.0), one per low mesh vertex; used by
    /// `CageMode::Mesh`. `None` uses the auto offset shell.
    pub cage_mesh: Option<Vec<[f32; 3]>>,
    /// Number of rays cast from each outer-shell point (1 to 9: one centre ray plus
    /// `rays - 1` tilted rays). Ignored by `CageMode::Ray`.
    pub rays: u32,
    /// Half-angle of the offset-shell ray cone in degrees (0 to 60). Ignored by
    /// `CageMode::Ray`.
    pub cone_deg: f32,
    /// Cone-traced AO on the high field (v1.8.0), same meaning as in `UvBakeOptions`.
    pub ao_cone: bool,
    /// Rays traced per texel in cone-traced AO (1 to 256).
    pub ao_samples: u32,
    /// Half-angle of the AO sample cone in degrees (0 to 90).
    pub ao_cone_deg: f32,
    /// Denoise passes over the AO map (0 to 4).
    pub ao_denoise: u32,
    /// AO denoise filter (v1.9.0); default `Bilateral`.
    pub ao_denoise_mode: AoDenoiseMode,
    /// EXR compression for float EXR outputs (v1.9.0).
    pub exr_compression: ExrCompression,
    /// Optional square EXR tile edge for float EXR outputs (v1.9.0).
    pub exr_tiles: Option<u32>,
    /// Per-tile resolution overrides `(tile, resolution)` (v1.9.0).
    pub tile_res: Vec<(u32, u32)>,
    /// Per-material file naming (v1.10.0), same meaning as in [`UvBakeOptions::material`].
    pub material: Option<String>,
}

impl Default for CageBakeOptions {
    fn default() -> Self {
        Self {
            resolution: 1024,
            map_res: [0; 3],
            envelope: 0.05,
            normal: true,
            ao: true,
            curvature: true,
            format: BakeFormat::Png8,
            ao_directions: 12,
            ao_steps: 6,
            ao_radius_voxels: 16.0,
            curvature_radius_voxels: 4.0,
            padding: 4,
            select_only: false,
            mode: CageMode::Ray,
            margin: 0.0,
            rays: 5,
            cone_deg: 20.0,
            ao_cone: false,
            ao_samples: DEFAULT_AO_SAMPLES,
            ao_cone_deg: 60.0,
            ao_denoise: 1,
            ao_denoise_mode: AoDenoiseMode::Bilateral,
            exr_compression: ExrCompression::None,
            exr_tiles: None,
            tile_res: Vec::new(),
            material: None,
            vertex_margin: None,
            cage_mesh: None,
        }
    }
}

impl CageBakeOptions {
    /// Index of a map name in `CAGE_MAP_NAMES`.
    pub fn map_index(name: &str) -> Option<usize> {
        CAGE_MAP_NAMES.iter().position(|n| *n == name)
    }

    /// True when the named map is selected.
    pub fn enabled(&self, name: &str) -> bool {
        match name {
            "normal" => self.normal,
            "ao" => self.ao,
            "curvature" => self.curvature,
            _ => false,
        }
    }

    /// Output resolution of the named map.
    pub fn res_for(&self, name: &str) -> u32 {
        match Self::map_index(name) {
            Some(i) if self.map_res[i] != 0 => self.map_res[i],
            _ => self.resolution,
        }
    }

    /// Validate the options against the supported ranges.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&self.resolution) {
            return Err(format!(
                "bake resolution {} is outside {MIN_RESOLUTION}..={MAX_RESOLUTION}",
                self.resolution
            ));
        }
        for (i, name) in CAGE_MAP_NAMES.iter().enumerate() {
            let r = self.map_res[i];
            if r != 0 && !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&r) {
                return Err(format!(
                    "{name} resolution {r} is outside {MIN_RESOLUTION}..={MAX_RESOLUTION}"
                ));
            }
        }
        if !(self.envelope.is_finite()
            && (MIN_CAGE_ENVELOPE..=MAX_CAGE_ENVELOPE).contains(&self.envelope))
        {
            return Err(format!(
                "cage envelope {:.3} is outside {MIN_CAGE_ENVELOPE}..={MAX_CAGE_ENVELOPE}",
                self.envelope
            ));
        }
        if !self.normal && !self.ao && !self.curvature {
            return Err(
                "no maps selected: enable at least one of normal, ao, curvature".to_owned(),
            );
        }
        validate_exr_and_tiles(self.exr_compression, self.exr_tiles, &self.tile_res)?;
        if !(1..=64).contains(&self.ao_directions) {
            return Err("ao_directions must be in 1..=64".to_owned());
        }
        if !(1..=16).contains(&self.ao_steps) {
            return Err("ao_steps must be in 1..=16".to_owned());
        }
        if !(self.ao_radius_voxels.is_finite() && self.ao_radius_voxels > 0.0) {
            return Err("ao_radius_voxels must be positive".to_owned());
        }
        if !(self.curvature_radius_voxels.is_finite() && self.curvature_radius_voxels > 0.0) {
            return Err("curvature_radius_voxels must be positive".to_owned());
        }
        if self.padding > 32 {
            return Err("padding must be in 0..=32 pixels".to_owned());
        }
        if !(self.margin.is_finite() && (MIN_CAGE_MARGIN..=MAX_CAGE_MARGIN).contains(&self.margin))
        {
            return Err(format!(
                "bake margin {:.3} is outside {MIN_CAGE_MARGIN}..={MAX_CAGE_MARGIN}",
                self.margin
            ));
        }
        if !(1..=9).contains(&self.rays) {
            return Err("cage rays must be in 1..=9".to_owned());
        }
        if !(self.cone_deg.is_finite() && (0.0..=MAX_CAGE_CONE_DEG).contains(&self.cone_deg)) {
            return Err(format!(
                "cage cone {:.1} is outside 0..={MAX_CAGE_CONE_DEG} degrees",
                self.cone_deg
            ));
        }
        if !(1..=256).contains(&self.ao_samples) {
            return Err("ao_samples must be in 1..=256".to_owned());
        }
        if !(self.ao_cone_deg.is_finite() && (0.0..=90.0).contains(&self.ao_cone_deg)) {
            return Err("ao_cone_deg must be in 0..=90 degrees".to_owned());
        }
        if self.ao_denoise > 4 {
            return Err("ao_denoise must be in 0..=4 passes".to_owned());
        }
        if let Some(margins) = &self.vertex_margin {
            for (i, &m) in margins.iter().enumerate() {
                if !m.is_nan()
                    && !(m.is_finite() && (MIN_CAGE_MARGIN..=MAX_CAGE_MARGIN).contains(&m))
                {
                    return Err(format!(
                        "painted bake margin of vertex {i} ({m:.3}) is outside {MIN_CAGE_MARGIN}..={MAX_CAGE_MARGIN}"
                    ));
                }
            }
        }
        if let Some(cage) = &self.cage_mesh {
            if cage.iter().any(|p| p.iter().any(|c| !c.is_finite())) {
                return Err("cage mesh has a non-finite vertex position".to_owned());
            }
        }
        if self.mode == CageMode::Mesh && self.cage_mesh.is_none() {
            return Err(
                "cage mode mesh needs a cage mesh: edit or reset the cage mesh, or use offset shell"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Output resolution of one UDIM tile (see [`UvBakeOptions::res_for_tile`]).
    pub fn res_for_tile(&self, map: &str, tile: u32) -> u32 {
        self.tile_res
            .iter()
            .find(|(t, _)| *t == tile)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| self.res_for(map))
    }

    /// EXR writer options for this bake.
    pub fn exr_options(&self) -> ExrWriteOptions {
        ExrWriteOptions {
            compression: self.exr_compression,
            tiles: self.exr_tiles,
        }
    }
}

/// Coverage of one output map (one file): how many texels of its raster hit the surface.
#[derive(Clone, Debug, Serialize)]
pub struct MapCoverage {
    /// Map name (`normal`, `ao`, `curvature`, ...).
    pub map: String,
    /// UDIM tile index (0 for single-tile bakes; 0 = UDIM 1001 when the layout uses tiles).
    pub tile: u32,
    /// Texels that hit the surface.
    pub covered: u32,
    /// Total texels in the map (`width * height`).
    pub pixels: u32,
    /// `covered / pixels`.
    pub coverage: f32,
}

/// Mirrored-island bake reuse statistics (v1.10.0).
#[derive(Clone, Debug, Default, Serialize)]
pub struct MirrorReuseStats {
    /// True when mirror reuse was enabled for this bake.
    pub enabled: bool,
    /// Number of mirrored island pairs found.
    pub pairs: usize,
    /// Target islands filled from their mirrored source instead of being shaded.
    pub reused_islands: Vec<usize>,
    /// Triangles of the reused islands.
    pub reused_triangles: usize,
    /// Target texels filled from the source buffer (summed over all maps and tiles).
    pub reused_texels: u64,
    /// World mirror axis and UV flip of every pair, as `[source, target, axis, flip]` names.
    pub pair_info: Vec<String>,
}

/// Result of one UV-space bake.
#[derive(Clone, Debug, Serialize)]
pub struct UvBakeResult {
    /// Always `uv` (distinguishes the result from the world-space projection bake).
    pub space: String,
    /// Default resolution of the bake.
    pub resolution: u32,
    pub normal_space: String,
    pub format: String,
    pub files: Vec<BakeFile>,
    /// Pixels of the largest map that fall inside an island (0..1 coverage).
    pub coverage: f32,
    /// Per-file coverage (v1.8.0): one entry per map, and per map and UDIM tile when the
    /// layout spans tiles.
    pub map_coverage: Vec<MapCoverage>,
    pub islands: usize,
    /// Mirrored-island bake reuse summary (v1.10.0).
    pub mirror: MirrorReuseStats,
    /// Wall time of the bake in milliseconds (excluding file writes).
    pub ms: f64,
}

/// Make a material name safe for a file name (v1.10.0): lower-case ASCII letters, digits,
/// `_` and `-` are kept, spaces and other characters become `_`, runs of `_` collapse, and
/// an empty result falls back to `material`. Example: `"Clay Paint"` -> `"clay_paint"`.
pub fn material_slug(name: &str) -> String {
    let mut out = String::new();
    let mut last_us = false;
    for c in name.trim().chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            out.push(c);
            last_us = false;
        } else if !last_us && !out.is_empty() {
            out.push('_');
            last_us = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "material".to_owned()
    } else {
        out
    }
}

/// Write baked map files into `out_dir`, creating the directory when needed. Returns the
/// paths written, in map order.
pub fn write_bake_files(out_dir: &Path, files: &[BakeFile]) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("cannot create output directory {}: {e}", out_dir.display()))?;
    let mut out = Vec::with_capacity(files.len());
    for f in files {
        let path = out_dir.join(&f.file_name);
        std::fs::write(&path, &f.data)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        out.push(path);
    }
    Ok(out)
}

fn encode_png(width: u32, height: u32, gray: bool, data: &[u8]) -> Result<Vec<u8>, String> {
    if gray {
        crate::imageio::encode_png_gray8(width, height, data)
    } else {
        crate::imageio::encode_png_rgb8(width, height, data)
    }
}

/// Cached field sampler: rays, AO directions and UV-space shading touch the same few blocks
/// many times, so a small direct cache of blocks removes most of the hash lookups.
pub struct FieldSampler<'a> {
    vol: &'a Volume,
    cache: Vec<(BCoord, Block)>,
    voxel: f32,
    res: f32,
}

impl<'a> FieldSampler<'a> {
    pub fn new(vol: &'a Volume) -> Self {
        Self {
            vol,
            cache: Vec::with_capacity(16),
            voxel: vol.voxel_size(),
            res: vol.res,
        }
    }

    #[inline]
    fn point(&mut self, p: [i32; 3]) -> f32 {
        let b = block_of(p);
        let mut slot = None;
        for (i, (c, _)) in self.cache.iter().enumerate() {
            if *c == b {
                slot = Some(i);
                break;
            }
        }
        let i = match slot {
            Some(i) => i,
            None => {
                let block = self.vol.block_at(b);
                if self.cache.len() >= 32 {
                    self.cache.swap_remove(0);
                }
                self.cache.push((b, block));
                self.cache.len() - 1
            }
        };
        match &self.cache[i].1 {
            Block::Active(d) => {
                let l = local_of(p);
                d[li(l[0], l[1], l[2])]
            }
            Block::Solid => -BAND,
            Block::Empty => BAND,
        }
    }

    #[inline]
    fn sample_grid(&mut self, g: Vec3) -> f32 {
        let x0 = g.x.floor();
        let y0 = g.y.floor();
        let z0 = g.z.floor();
        let fx = g.x - x0;
        let fy = g.y - y0;
        let fz = g.z - z0;
        let (xi, yi, zi) = (x0 as i32, y0 as i32, z0 as i32);
        let mut c = [0.0f32; 8];
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    c[(dx + 2 * (dy + 2 * dz)) as usize] = self.point([xi + dx, yi + dy, zi + dz]);
                }
            }
        }
        let c00 = c[0] + (c[1] - c[0]) * fx;
        let c10 = c[2] + (c[3] - c[2]) * fx;
        let c01 = c[4] + (c[5] - c[4]) * fx;
        let c11 = c[6] + (c[7] - c[6]) * fx;
        let c0 = c00 + (c10 - c00) * fy;
        let c1 = c01 + (c11 - c01) * fy;
        c0 + (c1 - c0) * fz
    }

    /// Signed distance at a world position, in world units.
    /// Voxel size of the sampled volume in world units.
    pub fn voxel(&self) -> f32 {
        self.voxel
    }

    /// Signed distance at a world position, in world units.
    #[inline]
    pub fn sample_world(&mut self, w: Vec3) -> f32 {
        self.sample_grid((w - self.vol.origin) * self.res) * self.voxel
    }

    /// Soft lasso selection weight at a world position (nearest cell), in `0..=1`.
    pub fn selection_world(&mut self, w: Vec3) -> f32 {
        let g = self.vol.world_to_grid(w);
        self.vol
            .selection_at([g.x.round() as i32, g.y.round() as i32, g.z.round() as i32])
            as f32
            / 255.0
    }

    /// Gradient at a world position in world units (central differences on the world grid).
    /// Gradient at a world position in world units (central differences on the world grid).
    #[inline]
    pub fn gradient_world(&mut self, w: Vec3) -> Vec3 {
        let h = self.voxel;
        let dx = self.sample_world(w + Vec3::X * h) - self.sample_world(w - Vec3::X * h);
        let dy = self.sample_world(w + Vec3::Y * h) - self.sample_world(w - Vec3::Y * h);
        let dz = self.sample_world(w + Vec3::Z * h) - self.sample_world(w - Vec3::Z * h);
        Vec3::new(dx, dy, dz) / (2.0 * h)
    }
}

/// Ray-box entry distance for an axis-aligned box; `None` when the ray misses.
fn ray_box(origin: Vec3, dir: Vec3, lo: Vec3, hi: Vec3) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = f32::INFINITY;
    for a in 0..3 {
        let o = origin[a];
        let d = dir[a];
        if d.abs() < 1e-12 {
            if o < lo[a] || o > hi[a] {
                return None;
            }
        } else {
            let mut t0 = (lo[a] - o) / d;
            let mut t1 = (hi[a] - o) / d;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

/// Normalised 8-bit quantisation.
#[inline]
fn q8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Triangle-wave interleave to decorrelate quantisation: deterministic per pixel.
#[inline]
fn dither(x: u32, y: u32) -> f32 {
    let h = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B);
    let h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((h >> 8) & 0xFF) as f32 / 255.0 - 0.5
}

/// Bake the selected maps from `vol`. `progress` is called with a value in `0..=1` as rows
/// finish and may be called from worker threads.
pub fn bake_maps(
    vol: &Volume,
    opts: &BakeOptions,
    progress: &(dyn Fn(f32) + Sync),
) -> Result<BakeResult, String> {
    opts.validate()?;
    let (lo, hi) = vol
        .bounds()
        .ok_or_else(|| "cannot bake: the active level has no surface".to_owned())?;
    let res = opts.resolution;
    let voxel = vol.voxel_size();
    let (dir, up) = opts.view.basis();
    let right = dir.cross(up).normalize();
    let center = (lo + hi) * 0.5;
    let diag = (hi - lo).length();
    // Screen extents: project the eight bounding-box corners on the view axes.
    let mut u_min = f32::INFINITY;
    let mut u_max = f32::NEG_INFINITY;
    let mut v_min = f32::INFINITY;
    let mut v_max = f32::NEG_INFINITY;
    for i in 0..8 {
        let c = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let r = c - center;
        let u = r.dot(right);
        let v = r.dot(up);
        u_min = u_min.min(u);
        u_max = u_max.max(u);
        v_min = v_min.min(v);
        v_max = v_max.max(v);
    }
    let span = (u_max - u_min).max(v_max - v_min).max(voxel * 4.0) * 1.04;
    let uc = (u_min + u_max) * 0.5;
    let vc = (v_min + v_max) * 0.5;
    // Ray box: the allocated band plus two voxels of margin.
    let pad = Vec3::splat(voxel * 2.5);
    let (blo, bhi) = (lo - pad, hi + pad);
    let start_dist = diag * 0.5 + span * 0.75 + voxel * 4.0;

    // Light directions over the hemisphere around the normal: golden-angle spiral, from near
    // the normal to near the horizon.
    let n_dirs = opts.ao_directions as usize;
    let n_steps = opts.ao_steps as usize;
    let ao_r = opts.ao_radius_voxels * voxel;
    let cav_r = opts.cavity_radius_voxels * voxel;
    let hit_eps = voxel * 0.35;
    let t_max = start_dist * 2.0 + span;
    let want_n = opts.normal;
    let want_a = opts.ao;
    let want_c = opts.cavity;

    progress(0.0);
    let start = Instant::now();
    let rows: Vec<u32> = (0..res).collect();
    let done = AtomicUsize::new(0);
    struct RowOut {
        normal: Vec<u8>,
        ao: Vec<u8>,
        cavity: Vec<u8>,
        hits: u64,
    }
    let results: Vec<RowOut> = threads::map_chunks(&rows, |chunk| {
        let mut out = Vec::with_capacity(chunk.len());
        let mut axis = [Vec3::ZERO; 6];
        for (a, ax) in axis.iter_mut().enumerate() {
            *ax = match a {
                0 => Vec3::X,
                1 => Vec3::NEG_X,
                2 => Vec3::Y,
                3 => Vec3::NEG_Y,
                4 => Vec3::Z,
                _ => Vec3::NEG_Z,
            };
        }
        for &iy in chunk {
            let mut n_row = if want_n {
                Vec::with_capacity(res as usize * 3)
            } else {
                Vec::new()
            };
            let mut a_row = if want_a {
                Vec::with_capacity(res as usize)
            } else {
                Vec::new()
            };
            let mut c_row = if want_c {
                Vec::with_capacity(res as usize)
            } else {
                Vec::new()
            };
            let mut hits = 0u64;
            let mut samp = FieldSampler::new(vol);
            let v = 0.5 - (iy as f32 + 0.5) / res as f32;
            for ix in 0..res {
                let u = (ix as f32 + 0.5) / res as f32 - 0.5;
                let screen = center + right * (uc + u * span) + up * (vc + v * span);
                let origin = screen - dir * start_dist;
                let dith = dither(ix, iy);
                samp.cache.clear();
                let mut hit: Option<(Vec3, Vec3)> = None;
                if let Some(t0) = ray_box(origin, dir, blo, bhi) {
                    let mut t = t0;
                    for _ in 0..768 {
                        if t > t_max {
                            break;
                        }
                        let p = origin + dir * t;
                        let f = samp.sample_world(p);
                        if !f.is_finite() {
                            break;
                        }
                        if f < hit_eps {
                            // One Newton step onto the zero level set, then the normal there.
                            let g = samp.gradient_world(p);
                            let gl = g.length();
                            if gl > 1e-6 {
                                let n = g / gl;
                                let step = (f / gl).clamp(-voxel * 2.0, voxel * 2.0);
                                let ph = p - n * step;
                                hit = Some((ph, n));
                            } else {
                                hit = Some((p, -dir));
                            }
                            break;
                        }
                        // Outside the stored band the field is clamped at BAND, so a
                        // longer step is safe there; near the surface march finely.
                        let far = f >= BAND * voxel * 0.9;
                        t += if far {
                            (f * 1.8).max(voxel * 2.0)
                        } else {
                            (f * 0.85).max(voxel * 0.25)
                        };
                    }
                }
                match hit {
                    Some((p, n)) => {
                        hits += 1;
                        if want_n {
                            n_row.push(q8(n.x * 0.5 + 0.5));
                            n_row.push(q8(n.y * 0.5 + 0.5));
                            n_row.push(q8(n.z * 0.5 + 0.5));
                        }
                        if want_a {
                            // Tangent basis around the hit normal.
                            let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
                            let t1 = n.cross(helper).normalize_or_zero();
                            let t2 = n.cross(t1);
                            let start = p + n * (voxel * 0.5);
                            let mut acc = 0.0f32;
                            let mut wsum = 0.0f32;
                            for k in 0..n_dirs {
                                let z = 0.12 + 0.86 * (k as f32 + 0.5) / n_dirs as f32;
                                let r = (1.0 - z * z).max(0.0).sqrt();
                                let phi = k as f32 * 2.399_963_2;
                                let (sp, cp) = phi.sin_cos();
                                let ld = t1 * (cp * r) + t2 * (sp * r) + n * z;
                                let mut h = voxel * 1.6;
                                for _ in 0..n_steps {
                                    if h > ao_r {
                                        break;
                                    }
                                    let w = 1.0 - 0.5 * (h / ao_r);
                                    let d = samp.sample_world(start + ld * h);
                                    // A ray at elevation `z` above the surface reaches a
                                    // surface at height `d` after `d / z` along the ray.
                                    // Outside the stored band the field saturates at +BAND
                                    // (far outside the solid: open sky) or -BAND (deep
                                    // inside: fully blocked).
                                    let edge = BAND * voxel * 0.9;
                                    let blocked = if d >= edge {
                                        0.0
                                    } else if d <= -edge {
                                        1.0
                                    } else {
                                        let along = d / z.max(0.05);
                                        ((h - along) / h).clamp(0.0, 1.0)
                                    };
                                    acc += blocked * w;
                                    wsum += w;
                                    h *= 1.65;
                                }
                            }
                            let ao = if wsum > 0.0 { 1.0 - acc / wsum } else { 1.0 };
                            a_row.push(q8(ao + dith * 0.5 / 255.0));
                        }
                        if want_c {
                            // Laplacian of the field at the hit point over the six axis
                            // directions: positive on convex ridges, negative in cavities.
                            let f0 = samp.sample_world(p);
                            let mut sum = 0.0f32;
                            for ax in &axis {
                                sum += samp.sample_world(p + *ax * cav_r)
                                    + samp.sample_world(p - *ax * cav_r);
                            }
                            let lap = (sum - 6.0 * f0) / (6.0 * cav_r);
                            let v = 0.5 + 0.5 * lap * 6.0;
                            c_row.push(q8(v + dith * 0.5 / 255.0));
                        }
                    }
                    None => {
                        if want_n {
                            n_row.extend_from_slice(&[0, 0, 0]);
                        }
                        if want_a {
                            a_row.push(0);
                        }
                        if want_c {
                            c_row.push(0);
                        }
                    }
                }
            }
            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
            progress((d as f32 / res as f32).clamp(0.0, 1.0));
            out.push(RowOut {
                normal: n_row,
                ao: a_row,
                cavity: c_row,
                hits,
            });
        }
        out
    });

    let mut normal_buf = Vec::new();
    let mut ao_buf = Vec::new();
    let mut cav_buf = Vec::new();
    let mut hits = 0u64;
    for row in results {
        normal_buf.extend_from_slice(&row.normal);
        ao_buf.extend_from_slice(&row.ao);
        cav_buf.extend_from_slice(&row.cavity);
        hits += row.hits;
    }
    let mut files = Vec::new();
    if want_n {
        let png = encode_png(res, res, false, &normal_buf)?;
        files.push(BakeFile {
            map: "normal".to_owned(),
            file_name: "normal.png".to_owned(),
            width: res,
            height: res,
            bytes: png.len() as u64,
            format: "png8".to_owned(),
            data: png,
        });
    }
    if want_a {
        let png = encode_png(res, res, true, &ao_buf)?;
        files.push(BakeFile {
            map: "ao".to_owned(),
            file_name: "ao.png".to_owned(),
            width: res,
            height: res,
            bytes: png.len() as u64,
            format: "png8".to_owned(),
            data: png,
        });
    }
    if want_c {
        let png = encode_png(res, res, true, &cav_buf)?;
        files.push(BakeFile {
            map: "cavity".to_owned(),
            file_name: "cavity.png".to_owned(),
            width: res,
            height: res,
            bytes: png.len() as u64,
            format: "png8".to_owned(),
            data: png,
        });
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(BakeResult {
        resolution: res,
        view: opts.view.name().to_owned(),
        files,
        hits,
        coverage: hits as f32 / (res as f32 * res as f32),
        ms,
    })
}

/// Decode a baked PNG back into `(width, height, gray, samples)`. Used by tests and tools to
/// check a map without another image decoder.
pub fn decode_png_map(png: &[u8]) -> Result<(u32, u32, bool, Vec<u8>), String> {
    let decoder = png::Decoder::new(Cursor::new(png));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG decode error: {e}"))?;
    let info = reader.info().clone();
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG frame error: {e}"))?;
    let data = buf[..frame.buffer_size()].to_vec();
    let gray = matches!(info.color_type, png::ColorType::Grayscale);
    Ok((info.width, info.height, gray, data))
}
