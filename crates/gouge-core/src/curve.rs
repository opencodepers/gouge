//! Surface curves (splines): draw a curve on the surface, sculpt along it with any brush and
//! edit its control points and tangent handles.
//!
//! A curve is a list of control points. Each point has a position and two optional tangent
//! handles (`in_handle`, `out_handle`, relative to the position). A zero handle means an
//! automatic Catmull-Rom tangent, so a plain point list gives a smooth spline and dragging a
//! handle bends the curve at that point. Each segment between two points is a cubic Hermite
//! curve evaluated at `samples` steps. Curves live on the active subtool and are saved in
//! `.gouge` format version 8.

use crate::brush::{BrushKind, BrushParams, Falloff, FalloffCurve};
use crate::doc::{SculptDoc, StrokeStats};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Largest number of control points in one curve.
pub const CURVE_MAX_POINTS: usize = 64;
/// Smallest number of control points in one curve.
pub const CURVE_MIN_POINTS: usize = 2;
/// Smallest number of samples per segment.
pub const CURVE_MIN_SAMPLES: u32 = 1;
/// Largest number of samples per segment.
pub const CURVE_MAX_SAMPLES: u32 = 64;
/// Default number of samples per segment.
pub const CURVE_DEFAULT_SAMPLES: u32 = 12;

/// One control point of a surface curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    /// World position of the control point.
    pub pos: [f32; 3],
    /// Tangent handle before the point, relative to `pos`. Zero means an automatic tangent.
    #[serde(default)]
    pub in_handle: [f32; 3],
    /// Tangent handle after the point, relative to `pos`. Zero means an automatic tangent.
    #[serde(default)]
    pub out_handle: [f32; 3],
}

impl CurvePoint {
    /// A point with automatic tangents (zero handles).
    pub fn new(pos: Vec3) -> Self {
        Self {
            pos: pos.to_array(),
            in_handle: [0.0; 3],
            out_handle: [0.0; 3],
        }
    }

    /// Position as a vector.
    pub fn position(&self) -> Vec3 {
        Vec3::from_array(self.pos)
    }

    /// In-handle end point in world space.
    pub fn in_world(&self) -> Vec3 {
        self.position() + Vec3::from_array(self.in_handle)
    }

    /// Out-handle end point in world space.
    pub fn out_world(&self) -> Vec3 {
        self.position() + Vec3::from_array(self.out_handle)
    }

    /// True when the point has an explicit in-handle.
    pub fn has_in(&self) -> bool {
        Vec3::from_array(self.in_handle).length_squared() > 1e-12
    }

    /// True when the point has an explicit out-handle.
    pub fn has_out(&self) -> bool {
        Vec3::from_array(self.out_handle).length_squared() > 1e-12
    }

    /// Point with an explicit in-handle (relative to the position).
    pub fn with_in_handle(mut self, rel: Vec3) -> Self {
        self.in_handle = rel.to_array();
        self
    }

    /// Point with an explicit out-handle (relative to the position).
    pub fn with_out_handle(mut self, rel: Vec3) -> Self {
        self.out_handle = rel.to_array();
        self
    }
}

/// A spline curve with the brush settings used to sculpt along it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplineCurve {
    /// Curve name.
    pub name: String,
    /// Closed curves connect the last point back to the first.
    pub closed: bool,
    /// Control points (2 to 64).
    pub points: Vec<CurvePoint>,
    /// Brush name (see [`BrushKind::parse`]).
    pub brush: String,
    /// Brush radius in world units.
    pub radius: f32,
    /// Brush strength.
    pub strength: f32,
    /// Falloff preset name (see [`Falloff::parse`]).
    pub falloff: String,
    /// Dab spacing as a fraction of the radius.
    pub spacing: f32,
    /// Samples along each segment between two points (1 to 64).
    pub samples: u32,
}

impl Default for SplineCurve {
    fn default() -> Self {
        Self {
            name: "curve".to_owned(),
            closed: false,
            points: Vec::new(),
            brush: "draw".to_owned(),
            radius: 0.1,
            strength: 0.5,
            falloff: "smooth".to_owned(),
            spacing: 0.25,
            samples: CURVE_DEFAULT_SAMPLES,
        }
    }
}

impl SplineCurve {
    /// Build a curve through `points` with the given brush settings and automatic tangents.
    pub fn through(points: &[Vec3], brush: BrushKind, radius: f32, strength: f32) -> Self {
        Self {
            points: points.iter().map(|&p| CurvePoint::new(p)).collect(),
            brush: brush.name().to_owned(),
            radius,
            strength,
            ..Self::default()
        }
    }

    /// Check names, ranges and point count.
    pub fn validate(&self) -> Result<(), String> {
        let n = self.points.len();
        if !(CURVE_MIN_POINTS..=CURVE_MAX_POINTS).contains(&n) {
            return Err(format!(
                "a curve needs {CURVE_MIN_POINTS} to {CURVE_MAX_POINTS} control points (got {n})"
            ));
        }
        for (i, p) in self.points.iter().enumerate() {
            for v in [p.pos, p.in_handle, p.out_handle].concat() {
                if !v.is_finite() {
                    return Err(format!("curve point {i} has a non-finite coordinate"));
                }
            }
        }
        BrushKind::parse(&self.brush).ok_or_else(|| format!("unknown brush '{}'", self.brush))?;
        Falloff::parse(&self.falloff)
            .ok_or_else(|| format!("unknown falloff '{}'", self.falloff))?;
        if !(self.radius.is_finite() && self.radius > 0.0) {
            return Err("curve radius must be positive".to_owned());
        }
        if !(self.strength.is_finite() && (-1.0..=1.0).contains(&self.strength)) {
            return Err("curve strength must be between -1.0 and 1.0".to_owned());
        }
        if !(self.spacing.is_finite() && (0.02..=1.0).contains(&self.spacing)) {
            return Err("curve spacing must be between 0.02 and 1.0".to_owned());
        }
        if !(CURVE_MIN_SAMPLES..=CURVE_MAX_SAMPLES).contains(&self.samples) {
            return Err(format!(
                "curve samples must be between {CURVE_MIN_SAMPLES} and {CURVE_MAX_SAMPLES}"
            ));
        }
        Ok(())
    }

    /// Brush kind of this curve.
    pub fn brush_kind(&self) -> Result<BrushKind, String> {
        BrushKind::parse(&self.brush).ok_or_else(|| format!("unknown brush '{}'", self.brush))
    }

    /// Falloff of this curve.
    pub fn falloff_kind(&self) -> Result<Falloff, String> {
        Falloff::parse(&self.falloff).ok_or_else(|| format!("unknown falloff '{}'", self.falloff))
    }

    /// Brush parameters for sculpting along this curve, with the document symmetry folded in
    /// by the caller through [`BrushParams::symmetry`] fields.
    pub fn brush_params(&self) -> Result<BrushParams, String> {
        let kind = self.brush_kind()?;
        let falloff = self.falloff_kind()?;
        Ok(BrushParams {
            kind,
            radius: self.radius,
            strength: self.strength,
            falloff,
            spacing: self.spacing,
            curve: FalloffCurve::default(),
            ..BrushParams::default()
        })
    }
}

/// Summary of one curve for JSON outputs and the editor.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CurveInfo {
    pub index: usize,
    pub name: String,
    pub closed: bool,
    pub points: usize,
    pub brush: String,
    pub radius: f32,
    pub strength: f32,
    pub falloff: String,
    pub spacing: f32,
    pub samples: u32,
    /// Number of points in the sampled polyline.
    pub sample_points: usize,
    /// Length of the sampled polyline in world units.
    pub length: f32,
}

/// An edit of one curve. Every `Some` field is applied; unset fields stay unchanged.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CurveEdit {
    /// Index of the control point that `pos`, `in_handle` and `out_handle` apply to.
    pub point: Option<usize>,
    /// New position of `point`.
    pub pos: Option<[f32; 3]>,
    /// New in-handle of `point` (relative to the position).
    pub in_handle: Option<[f32; 3]>,
    /// New out-handle of `point` (relative to the position).
    pub out_handle: Option<[f32; 3]>,
    /// Open or close the curve.
    pub closed: Option<bool>,
    /// Rename the curve (empty names are rejected).
    pub name: Option<String>,
    /// Change the brush by name.
    pub brush: Option<String>,
    /// Change the brush radius.
    pub radius: Option<f32>,
    /// Change the brush strength.
    pub strength: Option<f32>,
    /// Change the falloff preset by name.
    pub falloff: Option<String>,
    /// Change the dab spacing.
    pub spacing: Option<f32>,
    /// Change the samples per segment.
    pub samples: Option<u32>,
    /// Insert a new point (position) before this index; append when the index is >= the point
    /// count.
    pub add_point: Option<(usize, [f32; 3])>,
    /// Remove the point at this index (at least two points must remain).
    pub remove_point: Option<usize>,
}

impl CurveEdit {
    /// True when the edit changes nothing.
    pub fn is_empty(&self) -> bool {
        self.point.is_none()
            && self.pos.is_none()
            && self.in_handle.is_none()
            && self.out_handle.is_none()
            && self.closed.is_none()
            && self.name.is_none()
            && self.brush.is_none()
            && self.radius.is_none()
            && self.strength.is_none()
            && self.falloff.is_none()
            && self.spacing.is_none()
            && self.samples.is_none()
            && self.add_point.is_none()
            && self.remove_point.is_none()
    }
}

/// Sample a curve into a world-space polyline. Every segment between two control points is a
/// cubic Hermite curve: an explicit handle gives a tangent of three times the handle vector,
/// otherwise the tangent is the Catmull-Rom average of the neighbouring points. An open curve
/// with `n` points returns `(n - 1) * samples + 1` points; a closed curve returns `n * samples`.
pub fn sample_curve(curve: &SplineCurve) -> Result<Vec<Vec3>, String> {
    curve.validate()?;
    let pts: Vec<Vec3> = curve.points.iter().map(|p| p.position()).collect();
    let n = pts.len();
    let segs = if curve.closed { n } else { n - 1 };
    let sub = curve.samples.clamp(CURVE_MIN_SAMPLES, CURVE_MAX_SAMPLES) as usize;
    let mut out: Vec<Vec3> = Vec::with_capacity(segs * sub + 1);
    for i in 0..segs {
        let i1 = i % n;
        let i2 = (i + 1) % n;
        let p1 = pts[i1];
        let p2 = pts[i2];
        // Outgoing tangent at p1.
        let m1 = if curve.points[i1].has_out() {
            Vec3::from_array(curve.points[i1].out_handle) * 3.0
        } else if curve.closed {
            (pts[(i1 + 1) % n] - pts[(i1 + n - 1) % n]) * 0.5
        } else if i1 == 0 {
            p2 - p1
        } else {
            (pts[i2] - pts[i1 - 1]) * 0.5
        };
        // Incoming tangent at p2.
        let m2 = if curve.points[i2].has_in() {
            Vec3::from_array(curve.points[i2].in_handle) * 3.0
        } else if curve.closed {
            (pts[(i2 + 1) % n] - pts[(i2 + n - 1) % n]) * 0.5
        } else if i2 == n - 1 {
            p2 - p1
        } else {
            (pts[i2 + 1] - pts[i1]) * 0.5
        };
        for j in 0..sub {
            let t = j as f32 / sub as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            out.push(p1 * h00 + m1 * h10 + p2 * h01 + m2 * h11);
        }
    }
    if !curve.closed {
        out.push(pts[n - 1]);
    }
    Ok(out)
}

/// Length of a polyline in world units.
pub fn polyline_length(points: &[Vec3]) -> f32 {
    points
        .windows(2)
        .map(|w| (w[1] - w[0]).length())
        .sum::<f32>()
}

fn curve_info(index: usize, curve: &SplineCurve) -> Result<CurveInfo, String> {
    let sampled = sample_curve(curve)?;
    Ok(CurveInfo {
        index,
        name: curve.name.clone(),
        closed: curve.closed,
        points: curve.points.len(),
        brush: curve.brush.clone(),
        radius: curve.radius,
        strength: curve.strength,
        falloff: curve.falloff.clone(),
        spacing: curve.spacing,
        samples: curve.samples,
        sample_points: sampled.len(),
        length: polyline_length(&sampled),
    })
}

impl SculptDoc {
    /// Curves of the active subtool.
    pub fn curves(&self) -> &[SplineCurve] {
        &self.active_subtool_ref().curves
    }

    /// Summaries of the curves of the active subtool.
    pub fn curves_info(&self) -> Result<Vec<CurveInfo>, String> {
        self.curves()
            .iter()
            .enumerate()
            .map(|(i, c)| curve_info(i, c))
            .collect()
    }

    /// Add a curve to the active subtool. An empty name gets `curve N`. Undoable.
    pub fn add_curve(&mut self, mut curve: SplineCurve) -> Result<CurveInfo, String> {
        curve.validate()?;
        if curve.name.trim().is_empty() {
            curve.name = format!("curve {}", self.curves().len() + 1);
        } else {
            curve.name = curve.name.trim().to_owned();
        }
        let before = self.curves().to_vec();
        let index = before.len();
        let info = curve_info(index, &curve)?;
        self.active_subtool_mut().curves.push(curve);
        let after = self.curves().to_vec();
        self.push_curve_entry(&format!("add {}", info.name), before, after);
        Ok(info)
    }

    /// Edit curve `index`: move a control point, change its tangent handles, insert or remove
    /// a point, open or close the curve, or change its brush settings. Undoable.
    pub fn edit_curve(&mut self, index: usize, edit: &CurveEdit) -> Result<CurveInfo, String> {
        let n = self.curves().len();
        if index >= n {
            return Err(format!(
                "curve {index} does not exist (curves 0..{})",
                n.saturating_sub(1)
            ));
        }
        if edit.is_empty() {
            return curve_info(index, &self.curves()[index]);
        }
        let before = self.curves().to_vec();
        let mut curve = before[index].clone();
        if let Some(pi) = edit.point {
            if pi >= curve.points.len() {
                return Err(format!(
                    "curve {index} has no point {pi} (points 0..{})",
                    curve.points.len().saturating_sub(1)
                ));
            }
        }
        let changed_point =
            edit.pos.is_some() || edit.in_handle.is_some() || edit.out_handle.is_some();
        if changed_point && edit.point.is_none() {
            return Err("moving a point or a handle needs a point index".to_owned());
        }
        if let Some(pi) = edit.point {
            let p = &mut curve.points[pi];
            if let Some(pos) = edit.pos {
                p.pos = pos;
            }
            if let Some(h) = edit.in_handle {
                p.in_handle = h;
            }
            if let Some(h) = edit.out_handle {
                p.out_handle = h;
            }
        }
        if let Some((at, pos)) = edit.add_point {
            if curve.points.len() >= CURVE_MAX_POINTS {
                return Err(format!(
                    "a curve holds at most {CURVE_MAX_POINTS} control points"
                ));
            }
            curve.points.insert(
                at.min(curve.points.len()),
                CurvePoint::new(Vec3::from_array(pos)),
            );
        }
        if let Some(pi) = edit.remove_point {
            if pi >= curve.points.len() {
                return Err(format!(
                    "curve {index} has no point {pi} (points 0..{})",
                    curve.points.len().saturating_sub(1)
                ));
            }
            if curve.points.len() <= CURVE_MIN_POINTS {
                return Err(format!(
                    "a curve needs at least {CURVE_MIN_POINTS} control points"
                ));
            }
            curve.points.remove(pi);
        }
        if let Some(closed) = edit.closed {
            curve.closed = closed;
        }
        if let Some(name) = &edit.name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("curve name must not be empty".to_owned());
            }
            curve.name = trimmed.to_owned();
        }
        if let Some(brush) = &edit.brush {
            curve.brush = brush.clone();
        }
        if let Some(radius) = edit.radius {
            curve.radius = radius;
        }
        if let Some(strength) = edit.strength {
            curve.strength = strength;
        }
        if let Some(falloff) = &edit.falloff {
            curve.falloff = falloff.clone();
        }
        if let Some(spacing) = edit.spacing {
            curve.spacing = spacing;
        }
        if let Some(samples) = edit.samples {
            curve.samples = samples;
        }
        curve.validate()?;
        let info = curve_info(index, &curve)?;
        self.active_subtool_mut().curves[index] = curve;
        let after = self.curves().to_vec();
        self.push_curve_entry(&format!("edit {}", info.name), before, after);
        Ok(info)
    }

    /// Remove curve `index` from the active subtool. Undoable.
    pub fn remove_curve(&mut self, index: usize) -> Result<CurveInfo, String> {
        let before = self.curves().to_vec();
        if index >= before.len() {
            return Err(format!(
                "curve {index} does not exist (curves 0..{})",
                before.len().saturating_sub(1)
            ));
        }
        let info = curve_info(index, &before[index])?;
        let mut after = before.clone();
        after.remove(index);
        self.active_subtool_mut().curves = after.clone();
        self.push_curve_entry(&format!("remove {}", info.name), before, after);
        Ok(info)
    }

    /// Sampled world points of curve `index`, snapped to the surface where a surface is close.
    pub fn curve_samples(&self, index: usize) -> Result<Vec<Vec3>, String> {
        let curve = self.curves().get(index).ok_or_else(|| {
            format!(
                "curve {index} does not exist (curves 0..{})",
                self.curves().len().saturating_sub(1)
            )
        })?;
        Ok(sample_curve(curve)?
            .into_iter()
            .map(|p| self.snap(p))
            .collect())
    }

    /// Sculpt along curve `index`: sample the spline, snap every sample to the surface and
    /// apply the curve's brush along the whole path as one undo step. Returns the stroke
    /// statistics.
    pub fn apply_curve(&mut self, index: usize) -> Result<StrokeStats, String> {
        let curve = self.curves().get(index).cloned().ok_or_else(|| {
            format!(
                "curve {index} does not exist (curves 0..{})",
                self.curves().len().saturating_sub(1)
            )
        })?;
        let mut params = curve.brush_params()?;
        let sym = self.symmetry();
        params.symmetry_x = sym.x;
        params.symmetry_y = sym.y;
        params.symmetry_z = sym.z;
        params.radial = sym.radial;
        let points = self.curve_samples(index)?;
        let mut stats = self.apply_stroke(&params, &points)?;
        stats.brush = format!("curve {}", curve.brush);
        Ok(stats)
    }
}
