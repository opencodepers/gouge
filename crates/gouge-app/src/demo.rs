//! Built-in demo sculpts for screenshots and quick exploration.
//! The strokes live in `examples/strokes/stone.json` so the CLI and the editor apply the same data.

use crate::app::EditorApp;
use gouge_core::StrokeSpec;
use gouge_render::Material;

/// Demo names accepted by `--demo`.
pub const DEMOS: [&str; 1] = ["stone"];

const STONE_SPEC: &str = include_str!("../../../examples/strokes/stone.json");

/// Load a built-in demo into the editor: the head base plus a symmetric set of strokes.
pub fn run(app: &mut EditorApp, name: &str) -> Result<(), String> {
    match name {
        "stone" => {
            app.create_document("head", 144.0);
            let spec: StrokeSpec =
                serde_json::from_str(STONE_SPEC).map_err(|e| format!("demo spec: {e}"))?;
            app.apply_spec(&spec)?;
            app.set_material(Material::Stone);
            app.set_camera(gouge_render::Camera {
                yaw: 0.42,
                pitch: 0.08,
                distance: 2.9,
                target: glam::Vec3::new(0.0, -0.18, 0.0),
                ..Default::default()
            });
            Ok(())
        }
        other => Err(format!(
            "unknown demo '{other}' (expected one of: {})",
            DEMOS.join(", ")
        )),
    }
}
