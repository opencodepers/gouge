//! UV layout types shared by the unwrapper (`gouge-mesh`), the UV-space baker, the document
//! file format, the CLI, MCP and the editor.
//!
//! A layout stores one UV coordinate per triangle corner (three per triangle, in mesh index
//! order), so seams are explicit: corners of the same mesh vertex that sit in different
//! islands carry different UVs. Every island also carries its distortion, texel-density
//! numbers and its UDIM tile, so callers can show them without recomputing anything.
//!
//! UDIM tiles (format version 11): each island lives in one tile in `0..100` and its UVs are
//! stored local to that tile (`[0, 1]^2`). Tile `0` is UDIM 1001, tile 1 is 1002 and so on;
//! tile `n` sits at `(n % 10, n / 10)` in the UDIM grid. A layout without UDIM islands has
//! every island in tile 0 and behaves exactly like a single-tile layout.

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
/// First UDIM tile number (tile index 0).
pub const UDIM_BASE: u32 = 1001;
/// Largest number of UDIM tiles in one UV set (`1001` to `1100`, a 10 x 10 grid).
pub const MAX_UDIM_TILES: u32 = 100;
/// Width and height of the UDIM tile grid.
pub const UDIM_GRID: u32 = 10;
/// Island-count limit of a UV set: hand chart merging and stitching keep the count at or
/// below this limit, and the editor shows the count next to it.
pub const UV_ISLAND_LIMIT: usize = 448;

/// UDIM number of a tile index (`0` gives `1001`, `99` gives `1100`).
pub fn udim_label(tile: u32) -> u32 {
    UDIM_BASE + tile.min(MAX_UDIM_TILES - 1)
}

/// Tile index of a UDIM number (`1001` gives `0`); `None` outside `1001..=1100`.
pub fn parse_udim(label: u32) -> Option<u32> {
    if (UDIM_BASE..UDIM_BASE + MAX_UDIM_TILES).contains(&label) {
        Some(label - UDIM_BASE)
    } else {
        None
    }
}

/// Column and row of a tile in the 10 x 10 UDIM grid.
pub fn udim_cell(tile: u32) -> (u32, u32) {
    (tile % UDIM_GRID, tile / UDIM_GRID)
}

/// Settings for one automatic unwrap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvOptions {
    /// Dihedral angle in degrees above which an edge becomes a seam (15 to 170).
    pub angle_deg: f32,
    /// Atlas size in pixels used for the texel-density readout (64 to 8192).
    pub atlas_size: u32,
    /// Island padding (packing margin) in atlas pixels (0 to 32).
    pub padding_px: f32,
    /// Iteration cap of the conformal solve (50 to 20000).
    pub iterations: u32,
    /// Rotate islands to their minimum-area rectangle and turn tall islands sideways while
    /// packing (true, the original behaviour); false packs islands in their solved
    /// orientation.
    pub rotate_to_fit: bool,
}

impl Default for UvOptions {
    fn default() -> Self {
        Self {
            angle_deg: DEFAULT_ANGLE_DEG,
            atlas_size: DEFAULT_ATLAS,
            padding_px: DEFAULT_PADDING,
            iterations: DEFAULT_ITERATIONS,
            rotate_to_fit: true,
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

/// One UV island (one flattened chart) with its measurements and its UDIM tile.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UvIsland {
    pub index: usize,
    pub triangles: usize,
    /// Surface area of the island in world units squared.
    pub world_area: f32,
    /// Area of the island in tile units (`[0, 1]^2`).
    pub uv_area: f32,
    /// Island bounds in tile units: `[u0, v0, u1, v1]`.
    pub bbox: [f32; 4],
    /// Mean quasi-conformal distortion of the island: `(s1 / s2) - 1` where `s1 >= s2` are the
    /// singular values of the UV map. 0 is conformal (angle preserving).
    pub angle_distortion: f32,
    /// Texel density at the layout's atlas size: pixels per world unit.
    pub texel_density: f32,
    /// True when the island used the planar projection fallback instead of the solve.
    pub fallback: bool,
    /// Primary UDIM tile index of the island (`0` = UDIM 1001). For a single-tile island this
    /// is the only tile; for an island that spans tiles it is the lowest tile index.
    #[serde(default)]
    pub tile: u32,
    /// Every UDIM tile the island touches, sorted (format version 12). Empty on older files,
    /// where it defaults to `[tile]`.
    #[serde(default)]
    pub tiles: Vec<u32>,
}

impl UvIsland {
    /// Tiles the island touches; falls back to `[tile]` for layouts read from format v11.
    pub fn island_tiles(&self) -> Vec<u32> {
        if self.tiles.is_empty() {
            vec![self.tile]
        } else {
            self.tiles.clone()
        }
    }

    /// True when the island touches more than one UDIM tile.
    pub fn spans_tiles(&self) -> bool {
        if self.tiles.is_empty() {
            false
        } else {
            self.tiles.len() > 1 || self.tiles[0] != self.tile
        }
    }
}

/// A complete UV layout for one extracted mesh.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct UvLayout {
    /// UV coordinate per triangle corner, three per triangle, in mesh index order, in global
    /// UDIM coordinates (format version 12: tile offset included, range `0..UDIM_GRID`). An
    /// island may span several tiles. Layouts read from v11 files are shifted into global
    /// coordinates by adding their tile offset.
    pub uvs: Vec<[f32; 2]>,
    /// One entry per island.
    pub islands: Vec<UvIsland>,
    /// Island index of every triangle (format version 11). Empty on older layouts until a
    /// mesh-aware caller derives it from UV connectivity.
    #[serde(default)]
    pub tri_island: Vec<u32>,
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
    /// Fraction of the active tile covered by islands (`0..1`), or the mean over the tiles
    /// used when the layout spans several UDIM tiles.
    pub coverage: f32,
    /// Mesh vertex count the layout was built for.
    pub vertices: usize,
    /// Mesh triangle count the layout was built for.
    pub triangles: usize,
    /// Number of islands that used the planar fallback.
    pub fallback_islands: usize,
    /// Wall time of the unwrap in milliseconds.
    pub ms: f64,
    /// Tile shown and edited by default in the editor and used for single-tile operations.
    #[serde(default)]
    pub active_tile: u32,
    /// Rotate-to-fit used by the last pack (informational, format version 11).
    #[serde(default = "default_true")]
    pub rotate_to_fit: bool,
}

fn default_true() -> bool {
    true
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

    /// Island index of a triangle when the map is present and valid.
    pub fn triangle_island(&self, tri: usize) -> Option<usize> {
        let i = *self.tri_island.get(tri)? as usize;
        (i < self.islands.len()).then_some(i)
    }

    /// Primary UDIM tile of a triangle (`0` when the map is missing or out of range).
    pub fn triangle_tile(&self, tri: usize) -> u32 {
        self.triangle_island(tri)
            .map(|i| self.islands[i].tile)
            .unwrap_or(0)
    }

    /// Sorted UDIM tile indices touched by any island (an island that spans tiles contributes
    /// every tile it touches).
    pub fn tiles_used(&self) -> Vec<u32> {
        let mut tiles: Vec<u32> = self.islands.iter().flat_map(|i| i.island_tiles()).collect();
        if tiles.is_empty() && !self.uvs.is_empty() {
            return vec![0];
        }
        tiles.sort_unstable();
        tiles.dedup();
        tiles
    }

    /// True when at least one island touches a tile other than tile 0.
    pub fn is_udim(&self) -> bool {
        self.tiles_used().iter().any(|&t| t != 0)
    }

    /// Highest tile index used (0 when none).
    pub fn max_tile(&self) -> u32 {
        self.tiles_used().into_iter().max().unwrap_or(0)
    }

    /// UV of one triangle corner in global UDIM coordinates. Since format version 12 the
    /// stored corner UVs are global already.
    pub fn udim_uv(&self, corner: usize) -> [f32; 2] {
        self.uvs.get(corner).copied().unwrap_or([0.0, 0.0])
    }
}
