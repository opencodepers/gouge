//! UV layout types shared by the unwrapper (`gouge-mesh`), the UV-space baker, the document
//! file format, the CLI, MCP and the editor.
//!
//! A layout stores one UV coordinate per triangle corner (three per triangle, in mesh index
//! order), so seams are explicit: corners of the same mesh vertex that sit in different
//! islands carry different UVs. Every island also carries its distortion and texel-density
//! numbers so callers can show them without recomputing anything.

use serde::{Deserialize, Serialize};

/// Default seam angle threshold in degrees.
pub const DEFAULT_ANGLE_DEG: f32 = 66.0;
/// Default atlas size, in pixels, used for the texel-density readout.
pub const DEFAULT_ATLAS: u32 = 1024;
/// Default island padding, in atlas pixels.
pub const DEFAULT_PADDING: f32 = 2.0;
/// Smallest and largest supported seam angle.
pub const MIN_ANGLE_DEG: f32 = 15.0;
pub const MAX_ANGLE_DEG: f32 = 170.0;
/// Smallest and largest supported atlas size for the readout.
pub const MIN_ATLAS: u32 = 64;
pub const MAX_ATLAS: u32 = 8192;
/// Largest island padding in atlas pixels.
pub const MAX_PADDING: f32 = 32.0;
/// Default conjugate-gradient iteration cap for the conformal solve.
pub const DEFAULT_ITERATIONS: u32 = 4000;
/// Smallest and largest supported iteration cap.
pub const MIN_ITERATIONS: u32 = 50;
pub const MAX_ITERATIONS: u32 = 20000;

/// Settings for one automatic unwrap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvOptions {
    /// Dihedral angle in degrees above which an edge becomes a seam (15 to 170).
    pub angle_deg: f32,
    /// Atlas size in pixels used for the texel-density readout (64 to 8192).
    pub atlas_size: u32,
    /// Island padding in atlas pixels (0 to 32).
    pub padding_px: f32,
    /// Iteration cap of the conformal solve (50 to 20000).
    pub iterations: u32,
}

impl Default for UvOptions {
    fn default() -> Self {
        Self {
            angle_deg: DEFAULT_ANGLE_DEG,
            atlas_size: DEFAULT_ATLAS,
            padding_px: DEFAULT_PADDING,
            iterations: DEFAULT_ITERATIONS,
        }
    }
}

impl UvOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.angle_deg.is_finite()
            && (MIN_ANGLE_DEG..=MAX_ANGLE_DEG).contains(&self.angle_deg))
        {
            return Err(format!(
                "unwrap angle {:.1} is outside {MIN_ANGLE_DEG}..={MAX_ANGLE_DEG} degrees",
                self.angle_deg
            ));
        }
        if !(MIN_ATLAS..=MAX_ATLAS).contains(&self.atlas_size) {
            return Err(format!(
                "atlas size {} is outside {MIN_ATLAS}..={MAX_ATLAS}",
                self.atlas_size
            ));
        }
        if !(self.padding_px.is_finite() && (0.0..=MAX_PADDING).contains(&self.padding_px)) {
            return Err(format!(
                "unwrap padding {:.1} is outside 0..={MAX_PADDING} pixels",
                self.padding_px
            ));
        }
        if !(MIN_ITERATIONS..=MAX_ITERATIONS).contains(&self.iterations) {
            return Err(format!(
                "unwrap iterations {} is outside {MIN_ITERATIONS}..={MAX_ITERATIONS}",
                self.iterations
            ));
        }
        Ok(())
    }
}

/// One UV island (one flattened chart) with its measurements.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UvIsland {
    pub index: usize,
    pub triangles: usize,
    /// Surface area of the island in world units squared.
    pub world_area: f32,
    /// Area of the island in atlas units (`[0, 1]^2`).
    pub uv_area: f32,
    /// Island bounds in atlas units: `[u0, v0, u1, v1]`.
    pub bbox: [f32; 4],
    /// Mean quasi-conformal distortion of the island: `(s1 / s2) - 1` where `s1 >= s2` are the
    /// singular values of the UV map. 0 is conformal (angle preserving).
    pub angle_distortion: f32,
    /// Texel density at the layout's atlas size: pixels per world unit.
    pub texel_density: f32,
    /// True when the island used the planar projection fallback instead of the solve.
    pub fallback: bool,
}

/// A complete UV layout for one extracted mesh.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct UvLayout {
    /// UV coordinate per triangle corner, three per triangle, in mesh index order.
    pub uvs: Vec<[f32; 2]>,
    /// One entry per island.
    pub islands: Vec<UvIsland>,
    /// Atlas size used for the texel-density numbers, in pixels.
    pub atlas_size: u32,
    /// Seam angle threshold used, in degrees.
    pub angle_deg: f32,
    /// Island padding used, in atlas pixels.
    pub padding_px: f32,
    /// Area-weighted mean angular distortion over all triangles.
    pub angle_distortion: f32,
    /// Largest per-triangle angular distortion.
    pub max_angle_distortion: f32,
    /// Area-weighted mean texel density, pixels per world unit at `atlas_size`.
    pub texel_density: f32,
    pub texel_density_min: f32,
    pub texel_density_max: f32,
    /// Fraction of the atlas covered by islands (`0..1`).
    pub coverage: f32,
    /// Mesh vertex count the layout was built for.
    pub vertices: usize,
    /// Mesh triangle count the layout was built for.
    pub triangles: usize,
    /// Number of islands that used the planar fallback.
    pub fallback_islands: usize,
    /// Wall time of the unwrap in milliseconds.
    pub ms: f64,
}

impl UvLayout {
    /// True when the layout has no UV data.
    pub fn is_empty(&self) -> bool {
        self.uvs.is_empty()
    }

    /// True when the layout was built for a mesh with this many vertices and triangles.
    pub fn matches_mesh(&self, vertices: usize, triangles: usize) -> bool {
        !self.uvs.is_empty()
            && self.uvs.len() == triangles * 3
            && self.vertices == vertices
            && self.triangles == triangles
    }
}
