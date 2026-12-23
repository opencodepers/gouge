//! Gouge core: headless sparse-voxel sculpt engine.
//!
//! The surface is stored as a signed distance field in 8x8x8 cell blocks that exist only near
//! the surface. Brushes edit the field directly, remesh resamples it onto a new resolution, and
//! `gouge-mesh` extracts the triangle surface with dual contouring.

pub mod bake;
pub mod blockout;
pub mod brush;
pub mod curve;
pub mod deform;
pub mod doc;
pub mod fileio;
pub mod gif;
pub mod imageio;
pub mod paint;
pub mod provider;
pub mod remesh;
pub mod select;
pub mod shapes;
pub mod shell;
pub mod threads;
pub mod uv;
pub mod volume;
pub mod voxelize;
pub mod vp8;
pub mod webp;

pub use bake::{
    bake_maps, write_bake_files, AoDenoiseMode, AoQualityPreset, BakeFile, BakeFormat, BakeOptions,
    BakeResult, BakeView, CageBakeOptions, CageMode, FieldSampler, MapCoverage, NormalSpace,
    UvBakeOptions, UvBakeResult, AO_DENOISE_NAMES, CAGE_MAP_NAMES, DEFAULT_AO_SAMPLES,
    UV_MAP_NAMES,
};
pub use blockout::{
    decode_blockout_image, image_blockout, load_blockout_image, preset_names, prompt_blockout,
    tight_solid_bounds, BlockoutImage, BlockoutInfo, PROMPT_PRESETS,
};
pub use brush::{BrushKind, BrushParams, ClipMode, Falloff, FalloffCurve, Symmetry};
pub use curve::{
    polyline_length, sample_curve, CurveEdit, CurveInfo, CurvePoint, SplineCurve,
    CURVE_DEFAULT_SAMPLES, CURVE_MAX_POINTS, CURVE_MAX_SAMPLES, CURVE_MIN_POINTS,
    CURVE_MIN_SAMPLES,
};
pub use deform::{
    deform_point, deformers_are_identity, inverse_deform_point, DeformAxis, DeformFrame, Deformer,
    DeformerKind, DEFORM_MAX_STRENGTH,
};
pub use doc::{
    union_volumes, BakeMarginInfo, BakeMarginPaint, CageInfo, DynamicTopology, GroupInfo,
    GroupStats, LevelInfo, LevelsInfo, MaskStats, MergeStats, RemeshOptions, RemeshStats,
    SculptDoc, SeamStats, StrokePath, StrokeSession, StrokeSpec, StrokeStats, SubTool, SubToolInfo,
    SubdivideStats, SubtoolsInfo, UvSetInfo, UvSetsInfo, MM_PER_UNIT,
};
pub use fileio::{load_doc, save_doc};
pub use gif::{encode_gif, encode_gif_with};
pub use imageio::{
    decode_exr_f32, decode_exr_rgb, encode_exr_f32, encode_exr_f32_with, encode_exr_rgb,
    encode_png_gray16, encode_png_gray8, encode_png_rgb16, encode_png_rgb8, ExrCompression,
    ExrWriteOptions, MAX_EXR_TILE,
};
pub use paint::{ColorInfo, ColorStats, InsertStats, PAINT_BASE};
pub use provider::{hosted_image, provider_blockout, PROVIDER_KEY_ENV, PROVIDER_URL_ENV};
pub use select::{SeamInfo, SelectMode, SelectStats, SelectionInfo};
pub use shapes::{build_shape, shape_sdf, SHAPE_NAMES};
pub use shell::{
    build_shell, build_shell_full, check_thickness, ShellOptions, ShellSource, ShellStats,
    ThicknessOptions, ThicknessReport, ThinRegion,
};
pub use uv::{UvIsland, UvLayout, UvOptions};
pub use volume::{Block, BlockSnapshot, Volume, VolumeStats, BAND, BLOCK, BLOCK_POINTS};
pub use voxelize::voxelize_mesh;
pub use vp8::encode_vp8_keyframe;
pub use webp::{
    encode_webp_anim, encode_webp_anim_lossy, webp_preset, WebpPreset, WEBP_QUALITY_MAX,
    WEBP_QUALITY_MIN,
};

/// Crate version string.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
