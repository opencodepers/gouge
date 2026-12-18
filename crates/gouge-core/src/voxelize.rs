//! Voxelize a triangle mesh (world-space positions and indices) into a sparse signed-distance
//! volume. Unsigned distance comes from exact point-triangle tests over the band; inside and
//! outside come from an even/odd ray parity test along +X through a 2D (Y, Z) grid of triangles.

use crate::threads;
use crate::volume::{classify, li, Block, Volume, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;
use std::collections::HashMap;

#[inline]
fn point_triangle_dist2(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
    // Ericson, Real-Time Collision Detection: closest point on triangle.
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ap.length_squared();
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return bp.length_squared();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = a + ab * v;
        return (p - q).length_squared();
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return cp.length_squared();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = a + ac * w;
        return (p - q).length_squared();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = b + (c - b) * w;
        return (p - q).length_squared();
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = a + ab * v + ac * w;
    (p - q).length_squared()
}

struct Tri {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    lo: Vec3,
    hi: Vec3,
}

/// Voxelize a triangle mesh into a sparse SDF volume at `res` voxels per world unit.
/// The volume keeps world coordinates (origin at zero).
pub fn voxelize_mesh(positions: &[[f32; 3]], indices: &[u32], res: f32) -> Result<Volume, String> {
    let res = res.clamp(8.0, 4096.0);
    if indices.len() < 3 || !indices.len().is_multiple_of(3) {
        return Err("mesh has no triangles".to_owned());
    }
    let mut tris: Vec<Tri> = Vec::with_capacity(indices.len() / 3);
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for tri in indices.as_chunks::<3>().0 {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if ia >= positions.len() || ib >= positions.len() || ic >= positions.len() {
            return Err("mesh index out of range".to_owned());
        }
        let a = Vec3::from_array(positions[ia]);
        let b = Vec3::from_array(positions[ib]);
        let c = Vec3::from_array(positions[ic]);
        let tlo = a.min(b).min(c);
        let thi = a.max(b).max(c);
        lo = lo.min(tlo);
        hi = hi.max(thi);
        tris.push(Tri {
            a,
            b,
            c,
            lo: tlo,
            hi: thi,
        });
    }
    let mut vol = Volume::new(res, Vec3::ZERO);
    if tris.is_empty() {
        return Ok(vol);
    }

    // Grid-unit triangle data.
    let mut gtris: Vec<Tri> = Vec::with_capacity(tris.len());
    for t in &tris {
        gtris.push(Tri {
            a: t.a * res,
            b: t.b * res,
            c: t.c * res,
            lo: t.lo * res,
            hi: t.hi * res,
        });
    }
    // BAND is enough: values farther than BAND clamp to the same constant.
    let band = BAND;
    let lo_g = lo * res - band;
    let hi_g = hi * res + band;
    let bmin = [
        (lo_g.x / BLOCK as f32).floor() as i32,
        (lo_g.y / BLOCK as f32).floor() as i32,
        (lo_g.z / BLOCK as f32).floor() as i32,
    ];
    let bmax = [
        (hi_g.x / BLOCK as f32).floor() as i32,
        (hi_g.y / BLOCK as f32).floor() as i32,
        (hi_g.z / BLOCK as f32).floor() as i32,
    ];

    // Pass 1: rasterize triangles into a map of band grid points -> squared unsigned distance.
    // Work is split across threads per triangle; partial maps are merged in triangle order with
    // a min, so the result is identical for any thread count.
    let partials: Vec<([i32; 3], f32)> = threads::map_chunks(&gtris, |chunk| {
        let mut out: Vec<([i32; 3], f32)> = Vec::with_capacity(chunk.len() * 24);
        for t in chunk {
            let x0 = (t.lo.x - band).floor() as i32;
            let y0 = (t.lo.y - band).floor() as i32;
            let z0 = (t.lo.z - band).floor() as i32;
            let x1 = (t.hi.x + band).ceil() as i32;
            let y1 = (t.hi.y + band).ceil() as i32;
            let z1 = (t.hi.z + band).ceil() as i32;
            for x in x0..=x1 {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        let p = Vec3::new(x as f32, y as f32, z as f32);
                        let d2 = point_triangle_dist2(p, t.a, t.b, t.c);
                        if d2 <= band * band {
                            out.push(([x, y, z], d2));
                        }
                    }
                }
            }
        }
        out
    });
    let mut band_map: HashMap<[i32; 3], f32> = HashMap::new();
    for (key, d2) in partials {
        let e = band_map.entry(key).or_insert(f32::INFINITY);
        if d2 < *e {
            *e = d2;
        }
    }

    // 2D (Y, Z) index of triangles for +X parity ray tests. Cell size 16 voxels.
    const CELL: f32 = 16.0;
    let mut yz_index: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    for (i, t) in gtris.iter().enumerate() {
        let cy0 = (t.lo.y / CELL).floor() as i32;
        let cz0 = (t.lo.z / CELL).floor() as i32;
        let cy1 = (t.hi.y / CELL).floor() as i32;
        let cz1 = (t.hi.z / CELL).floor() as i32;
        for cy in cy0..=cy1 {
            for cz in cz0..=cz1 {
                yz_index.entry((cy, cz)).or_default().push(i as u32);
            }
        }
    }
    let inside = |p: Vec3| -> bool {
        // Even/odd parity along +X with a small YZ jitter to avoid exact edge hits.
        let q = Vec3::new(p.x, p.y + 1.3e-3, p.z + 2.1e-3);
        let cy = (q.y / CELL).floor() as i32;
        let cz = (q.z / CELL).floor() as i32;
        let Some(list) = yz_index.get(&(cy, cz)) else {
            return false;
        };
        let mut hits = 0u32;
        for &ti in list {
            let t = &gtris[ti as usize];
            // Ray along +X: (q.y, q.z) barycentric test in the YZ projection.
            let y0 = t.a.y;
            let z0 = t.a.z;
            let y1 = t.b.y - y0;
            let z1 = t.b.z - z0;
            let y2 = t.c.y - y0;
            let z2 = t.c.z - z0;
            let det = y1 * z2 - y2 * z1;
            if det.abs() < 1e-12 {
                continue;
            }
            let py = q.y - y0;
            let pz = q.z - z0;
            let u = (py * z2 - y2 * pz) / det;
            let v = (y1 * pz - py * z1) / det;
            if u < 0.0 || v < 0.0 || u + v > 1.0 {
                continue;
            }
            let x = t.a.x + u * (t.b.x - t.a.x) + v * (t.c.x - t.a.x);
            if x > q.x {
                hits += 1;
            }
        }
        hits % 2 == 1
    };

    // Build blocks.
    for bx in bmin[0]..=bmax[0] {
        for by in bmin[1]..=bmax[1] {
            for bz in bmin[2]..=bmax[2] {
                let b = [bx, by, bz];
                let base = [bx * BLOCK, by * BLOCK, bz * BLOCK];
                let mut any_band = false;
                for lx in 0..9 {
                    for ly in 0..9 {
                        for lz in 0..9 {
                            if band_map.contains_key(&[base[0] + lx, base[1] + ly, base[2] + lz]) {
                                any_band = true;
                            }
                        }
                    }
                }
                if !any_band {
                    // Classify far blocks by their centre.
                    let c = Vec3::new(
                        (base[0] + 4) as f32,
                        (base[1] + 4) as f32,
                        (base[2] + 4) as f32,
                    );
                    if inside(c) {
                        vol.mark_solid(b);
                    }
                    continue;
                }
                let mut arr = [0.0f32; BLOCK_POINTS];
                for lx in 0..9 {
                    for ly in 0..9 {
                        for lz in 0..9 {
                            let key = [base[0] + lx, base[1] + ly, base[2] + lz];
                            let p = Vec3::new(key[0] as f32, key[1] as f32, key[2] as f32);
                            let v = if let Some(&d2) = band_map.get(&key) {
                                let d = d2.sqrt();
                                if inside(p) {
                                    -d
                                } else {
                                    d
                                }
                            } else if inside(p) {
                                -band
                            } else {
                                band
                            };
                            arr[li(lx, ly, lz)] = v.clamp(-BAND, BAND);
                        }
                    }
                }
                match classify(&arr) {
                    Block::Active(data) => {
                        vol.insert_active_block(b, data);
                    }
                    Block::Solid => vol.mark_solid(b),
                    Block::Empty => {}
                }
            }
        }
    }
    Ok(vol)
}
