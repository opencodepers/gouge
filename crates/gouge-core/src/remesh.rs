//! Remesh polish helpers and multires delta propagation.
//!
//! - Resampling with an optional grid snap and detail projection.
//! - Filling of small enclosed cavities (holes) on the block grid.
//! - Propagating a lower-level field change onto higher multires levels so that their
//!   high-frequency detail survives.

use crate::threads;
use crate::volume::{li, BCoord, Block, BlockSnapshot, Volume, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;
use std::collections::{HashSet, VecDeque};

/// Sample the old field at one new grid point and convert to new voxel units.
fn resample_point(old: &Volume, g: Vec3, scale: f32, project: bool) -> f32 {
    let f0 = old.sample_trilinear(g);
    let value = if project && f0.abs() < BAND - 0.5 {
        project_distance(old, g, f0)
    } else {
        f0
    };
    (value / scale).clamp(-BAND, BAND)
}

/// Distance from an old-grid point to the old zero level set, found with a few Newton steps
/// along the field gradient. Returns a signed value in old voxel units. This is the projection
/// step of "project detail": it places the new sample at the distance to the old surface
/// instead of the plain trilinear value, which rounds off corners.
fn project_distance(old: &Volume, g: Vec3, f0: f32) -> f32 {
    let mut q = g;
    for _ in 0..4 {
        let f = old.sample_trilinear(q);
        if f.abs() < 1e-3 {
            break;
        }
        let grad = old.gradient_grid(q);
        let d2 = grad.length_squared();
        if d2 < 1e-8 {
            break;
        }
        let step = (f / d2).clamp(-2.0, 2.0);
        q -= grad * step;
    }
    let dist = (q - g).length();
    if !dist.is_finite() || dist > BAND {
        return f0;
    }
    if f0 < 0.0 {
        -dist
    } else {
        dist
    }
}

/// Resample one block of the new grid from the old volume. Pure function of `old` and the
/// arguments. With `offset = [0, 0, 0]` and `project = false` this is bit-identical to the
/// v0.2.0 resampler.
pub fn resample_block(
    old: &Volume,
    b: BCoord,
    scale: f32,
    offset: [f32; 3],
    project: bool,
) -> [f32; BLOCK_POINTS] {
    let mut arr = [0.0f32; BLOCK_POINTS];
    if project {
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let g = Vec3::new(
                        (b[0] * 8 + lx) as f32 * scale + offset[0],
                        (b[1] * 8 + ly) as f32 * scale + offset[1],
                        (b[2] * 8 + lz) as f32 * scale + offset[2],
                    );
                    arr[li(lx, ly, lz)] = resample_point(old, g, scale, true);
                }
            }
        }
        return arr;
    }
    // Old grid patch needed for trilinear samples of all 9^3 new points.
    let mut lo = [0i32; 3];
    let mut hi = [0i32; 3];
    for a in 0..3 {
        let first = (b[a] * 8) as f64 * scale as f64 + offset[a] as f64;
        let last = ((b[a] + 1) * 8) as f64 * scale as f64 + offset[a] as f64;
        lo[a] = first.floor() as i32 - 1;
        hi[a] = last.ceil() as i32 + 1;
    }
    let dims = [
        (hi[0] - lo[0] + 1) as usize,
        (hi[1] - lo[1] + 1) as usize,
        (hi[2] - lo[2] + 1) as usize,
    ];
    let patch_volume = dims[0] * dims[1] * dims[2];
    if patch_volume <= 4_000_000 {
        let mut patch = vec![0.0f32; patch_volume];
        for px in 0..dims[0] {
            for py in 0..dims[1] {
                for pz in 0..dims[2] {
                    patch[(px * dims[1] + py) * dims[2] + pz] = old.sample_grid_f([
                        lo[0] + px as i32,
                        lo[1] + py as i32,
                        lo[2] + pz as i32,
                    ]);
                }
            }
        }
        let at = |px: usize, py: usize, pz: usize| patch[(px * dims[1] + py) * dims[2] + pz];
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let gx = (b[0] * 8 + lx) as f32 * scale + offset[0] - lo[0] as f32;
                    let gy = (b[1] * 8 + ly) as f32 * scale + offset[1] - lo[1] as f32;
                    let gz = (b[2] * 8 + lz) as f32 * scale + offset[2] - lo[2] as f32;
                    let x0 = (gx.floor() as usize).min(dims[0] - 2);
                    let y0 = (gy.floor() as usize).min(dims[1] - 2);
                    let z0 = (gz.floor() as usize).min(dims[2] - 2);
                    let fx = (gx - x0 as f32).clamp(0.0, 1.0);
                    let fy = (gy - y0 as f32).clamp(0.0, 1.0);
                    let fz = (gz - z0 as f32).clamp(0.0, 1.0);
                    let c00 = at(x0, y0, z0) + (at(x0 + 1, y0, z0) - at(x0, y0, z0)) * fx;
                    let c10 =
                        at(x0, y0 + 1, z0) + (at(x0 + 1, y0 + 1, z0) - at(x0, y0 + 1, z0)) * fx;
                    let c01 =
                        at(x0, y0, z0 + 1) + (at(x0 + 1, y0, z0 + 1) - at(x0, y0, z0 + 1)) * fx;
                    let c11 = at(x0, y0 + 1, z0 + 1)
                        + (at(x0 + 1, y0 + 1, z0 + 1) - at(x0, y0 + 1, z0 + 1)) * fx;
                    let c0 = c00 + (c10 - c00) * fy;
                    let c1 = c01 + (c11 - c01) * fy;
                    let v = c0 + (c1 - c0) * fz;
                    arr[li(lx, ly, lz)] = (v / scale).clamp(-BAND, BAND);
                }
            }
        }
    } else {
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let g = Vec3::new(
                        (b[0] * 8 + lx) as f32 * scale + offset[0],
                        (b[1] * 8 + ly) as f32 * scale + offset[1],
                        (b[2] * 8 + lz) as f32 * scale + offset[2],
                    );
                    arr[li(lx, ly, lz)] = (old.sample_trilinear(g) / scale).clamp(-BAND, BAND);
                }
            }
        }
    }
    arr
}

/// Candidate new-grid blocks that can contain surface samples from `old`.
fn candidate_blocks(old: &Volume, scale: f32, offset: [f32; 3]) -> Vec<BCoord> {
    let mut candidates: HashSet<[i32; 3]> = HashSet::new();
    for b in old.active_coords() {
        let mut lo = [0.0f32; 3];
        let mut hi = [0.0f32; 3];
        for a in 0..3 {
            lo[a] = (b[a] as f32 * 8.0 - 1.0 - offset[a]) / scale;
            hi[a] = ((b[a] + 1) as f32 * 8.0 + 1.0 - offset[a]) / scale;
        }
        let b0 = [
            (lo[0] / 8.0).floor() as i32 - 1,
            (lo[1] / 8.0).floor() as i32 - 1,
            (lo[2] / 8.0).floor() as i32 - 1,
        ];
        let b1 = [
            (hi[0] / 8.0).floor() as i32 + 1,
            (hi[1] / 8.0).floor() as i32 + 1,
            (hi[2] / 8.0).floor() as i32 + 1,
        ];
        for bx in b0[0]..=b1[0] {
            for by in b0[1]..=b1[1] {
                for bz in b0[2]..=b1[2] {
                    candidates.insert([bx, by, bz]);
                }
            }
        }
    }
    let mut cand: Vec<[i32; 3]> = candidates.into_iter().collect();
    cand.sort_unstable();
    cand
}

/// Resample a volume onto a new resolution and origin, optionally projecting detail onto the
/// old zero level set. Deterministic for any thread count.
pub fn resample_volume_opts(old: &Volume, new_res: f32, new_origin: Vec3, project: bool) -> Volume {
    let new_res = new_res.clamp(8.0, 8192.0);
    let mut out = Volume::new(new_res, new_origin);
    let scale = old.res / new_res; // old voxels per new voxel
    let off_vec = (new_origin - old.origin) * old.res;
    let offset = [off_vec.x, off_vec.y, off_vec.z];
    let cand = candidate_blocks(old, scale, offset);
    let results: Vec<(BCoord, [f32; BLOCK_POINTS])> = threads::map_chunks(&cand, |chunk| {
        chunk
            .iter()
            .map(|&b| (b, resample_block(old, b, scale, offset, project)))
            .collect()
    });
    for (b, arr) in results {
        out.put_block(b, arr);
    }
    out
}

/// Fill small enclosed holes on the block grid: an Empty block region that cannot be reached
/// from the outside of the volume's bounding box through Empty blocks, and that has at most
/// `limit_blocks` blocks, becomes solid. Holes smaller than one block are not detected.
/// Returns `(holes_filled, blocks_filled)`.
pub fn fill_small_holes(vol: &mut Volume, limit_blocks: usize) -> (usize, usize) {
    let active = vol.active_coords();
    if active.is_empty() {
        return (0, 0);
    }
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for b in &active {
        for a in 0..3 {
            lo[a] = lo[a].min(b[a] - 1);
            hi[a] = hi[a].max(b[a] + 1);
        }
    }
    let dims = [
        (hi[0] - lo[0] + 1) as usize,
        (hi[1] - lo[1] + 1) as usize,
        (hi[2] - lo[2] + 1) as usize,
    ];
    let total = dims[0] * dims[1] * dims[2];
    let idx = |b: [i32; 3]| -> usize {
        let x = (b[0] - lo[0]) as usize;
        let y = (b[1] - lo[1]) as usize;
        let z = (b[2] - lo[2]) as usize;
        (x * dims[1] + y) * dims[2] + z
    };
    // 0 = wall (active or solid), 1 = empty and not yet reached, 2 = outside.
    let mut state = vec![0u8; total];
    for x in 0..dims[0] {
        for y in 0..dims[1] {
            for z in 0..dims[2] {
                let b = [lo[0] + x as i32, lo[1] + y as i32, lo[2] + z as i32];
                let empty = vol.active_block(b).is_none() && !vol.is_solid_block(b);
                state[(x * dims[1] + y) * dims[2] + z] = if empty { 1 } else { 0 };
            }
        }
    }
    // Flood from the padding border of the box.
    let mut queue: VecDeque<[i32; 3]> = VecDeque::new();
    let push = |queue: &mut VecDeque<[i32; 3]>, state: &mut Vec<u8>, b: [i32; 3]| {
        let i = idx(b);
        if state[i] == 1 {
            state[i] = 2;
            queue.push_back(b);
        }
    };
    for x in lo[0]..=hi[0] {
        for y in lo[1]..=hi[1] {
            for z in [lo[2], hi[2]] {
                push(&mut queue, &mut state, [x, y, z]);
            }
        }
    }
    for x in lo[0]..=hi[0] {
        for z in lo[2]..=hi[2] {
            for y in [lo[1], hi[1]] {
                push(&mut queue, &mut state, [x, y, z]);
            }
        }
    }
    for y in lo[1]..=hi[1] {
        for z in lo[2]..=hi[2] {
            for x in [lo[0], hi[0]] {
                push(&mut queue, &mut state, [x, y, z]);
            }
        }
    }
    while let Some(b) = queue.pop_front() {
        for d in 0..6 {
            let mut n = b;
            let axis = d / 2;
            n[axis] += if d % 2 == 0 { 1 } else { -1 };
            if n[0] < lo[0]
                || n[0] > hi[0]
                || n[1] < lo[1]
                || n[1] > hi[1]
                || n[2] < lo[2]
                || n[2] > hi[2]
            {
                continue;
            }
            let i = idx(n);
            if state[i] == 1 {
                state[i] = 2;
                queue.push_back(n);
            }
        }
    }
    let mut holes = 0usize;
    let mut filled = 0usize;
    let mut comp: Vec<[i32; 3]> = Vec::new();
    for x in 0..dims[0] {
        for y in 0..dims[1] {
            for z in 0..dims[2] {
                let i = (x * dims[1] + y) * dims[2] + z;
                if state[i] != 1 {
                    continue;
                }
                comp.clear();
                let start = [lo[0] + x as i32, lo[1] + y as i32, lo[2] + z as i32];
                state[i] = 3; // visited enclosed
                comp.push(start);
                let mut head = 0usize;
                while head < comp.len() {
                    let b = comp[head];
                    head += 1;
                    for d in 0..6 {
                        let mut n = b;
                        let axis = d / 2;
                        n[axis] += if d % 2 == 0 { 1 } else { -1 };
                        if n[0] < lo[0]
                            || n[0] > hi[0]
                            || n[1] < lo[1]
                            || n[1] > hi[1]
                            || n[2] < lo[2]
                            || n[2] > hi[2]
                        {
                            continue;
                        }
                        let ni = idx(n);
                        if state[ni] == 1 {
                            state[ni] = 3;
                            comp.push(n);
                        }
                    }
                }
                if comp.len() > limit_blocks {
                    continue;
                }
                for b in &comp {
                    vol.mark_solid(*b);
                }
                holes += 1;
                filled += comp.len();
            }
        }
    }
    (holes, filled)
}

/// Values of a block as a plain field array (Solid = -BAND, Empty = +BAND).
fn block_values(vol: &Volume, b: BCoord) -> [f32; BLOCK_POINTS] {
    match vol.block_at(b) {
        Block::Active(d) => *d,
        Block::Solid => [-BAND; BLOCK_POINTS],
        Block::Empty => [BAND; BLOCK_POINTS],
    }
}

/// Add the low-frequency change of a lower level to a higher level, keeping the higher
/// level's own detail: for every sample of the higher level, the new value is the old value
/// plus the change of the resampled low field (`clamp(ratio * low_after) - clamp(ratio *
/// low_before)`), clamped to the band. Returns the before-state of every higher-level block
/// that changed, for undo.
pub fn propagate_delta(
    low_before: &Volume,
    low_after: &Volume,
    high: &mut Volume,
) -> BlockSnapshot {
    let scale = low_after.res / high.res; // low voxels per high voxel
    let ratio = high.res / low_after.res; // high voxels per low voxel
    let mut candidates: HashSet<BCoord> = high.active_coords().into_iter().collect();
    let mut seen: HashSet<BCoord> = HashSet::new();
    for b in low_before
        .active_coords()
        .into_iter()
        .chain(low_after.active_coords())
    {
        if !seen.insert(b) {
            continue;
        }
        let mut b0 = [0i32; 3];
        let mut b1 = [0i32; 3];
        for a in 0..3 {
            let lo = ((b[a] as f32 * BLOCK as f32 - 1.0) / scale / BLOCK as f32).floor() as i32 - 1;
            let hi =
                (((b[a] + 1) as f32 * BLOCK as f32 + 1.0) / scale / BLOCK as f32).ceil() as i32 + 1;
            b0[a] = lo;
            b1[a] = hi;
        }
        for bx in b0[0]..=b1[0] {
            for by in b0[1]..=b1[1] {
                for bz in b0[2]..=b1[2] {
                    candidates.insert([bx, by, bz]);
                }
            }
        }
    }
    let mut cand: Vec<BCoord> = candidates.into_iter().collect();
    cand.sort_unstable();
    let high_ref: &Volume = &*high;
    let results: Vec<(BCoord, [f32; BLOCK_POINTS])> = threads::map_chunks(&cand, |chunk| {
        let mut out = Vec::with_capacity(chunk.len());
        for &b in chunk {
            let mut base = block_values(high_ref, b);
            if let Some(own) = high_ref.active_block(b) {
                base.copy_from_slice(own);
            }
            let mut arr = base;
            let mut any = false;
            for lx in 0..9 {
                for ly in 0..9 {
                    for lz in 0..9 {
                        let g_low = Vec3::new(
                            (b[0] * BLOCK + lx) as f32 * scale,
                            (b[1] * BLOCK + ly) as f32 * scale,
                            (b[2] * BLOCK + lz) as f32 * scale,
                        );
                        let new_base =
                            (low_after.sample_trilinear(g_low) * ratio).clamp(-BAND, BAND);
                        let old_base =
                            (low_before.sample_trilinear(g_low) * ratio).clamp(-BAND, BAND);
                        let dv = new_base - old_base;
                        if dv != 0.0 {
                            let i = li(lx, ly, lz);
                            arr[i] = (base[i] + dv).clamp(-BAND, BAND);
                            any = true;
                        }
                    }
                }
            }
            if any && arr != base {
                out.push((b, arr));
            }
        }
        out
    });
    let mut snap = BlockSnapshot::default();
    for (b, arr) in results {
        if !high.block_unchanged(b, &arr) {
            snap.blocks.push((b, high.block_at(b)));
            high.put_block(b, arr);
        }
    }
    snap
}
