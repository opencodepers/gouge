//! v1.10.0 mirrored-island bake reuse benchmark (release build, real bake path).
//! Builds a two-island mesh whose islands are mirrored across X and in U, bakes at 256 px
//! with reuse on and off, and prints timings, reused texels and per-map quality loss.
//! Usage: cargo run --release -p gouge-mesh --example bench_mirror

use gouge_core::bake::{decode_png_map, UvBakeOptions};
use gouge_core::{build_shape, SculptDoc, UvIsland, UvLayout};
use gouge_mesh::{bake_uv_maps, Mesh};
use std::time::Instant;

fn island(index: usize, triangles: usize, bbox: [f32; 4]) -> UvIsland {
    UvIsland {
        index,
        triangles,
        world_area: 0.09,
        uv_area: 0.09,
        bbox,
        angle_distortion: 0.0,
        texel_density: 1.0,
        fallback: false,
        tile: 0,
        tiles: vec![0],
    }
}

fn mirrored_pair() -> (Mesh, UvLayout) {
    let mesh = Mesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [-1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        indices: vec![0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6],
        ..Default::default()
    };
    let uv = UvLayout {
        uvs: vec![
            [0.1, 0.1],
            [0.4, 0.1],
            [0.4, 0.4],
            [0.1, 0.1],
            [0.4, 0.4],
            [0.1, 0.4],
            // Island 1 is mirrored in U (u_a + u_b = 0.9), v equal.
            [0.8, 0.1],
            [0.5, 0.4],
            [0.5, 0.1],
            [0.8, 0.1],
            [0.8, 0.4],
            [0.5, 0.4],
        ],
        islands: vec![
            island(0, 2, [0.1, 0.1, 0.4, 0.4]),
            island(1, 2, [0.5, 0.1, 0.8, 0.4]),
        ],
        tri_island: vec![0, 0, 1, 1],
        atlas_size: 1024,
        angle_deg: 66.0,
        padding_px: 2.0,
        vertices: 8,
        triangles: 4,
        coverage: 0.18,
        rotate_to_fit: true,
        ..Default::default()
    };
    (mesh, uv)
}

fn mae(a: &[u8], b: &[u8], res: usize, ch: usize) -> (f64, usize) {
    let mut sum = 0u64;
    let mut n = 0usize;
    for y in 0..res {
        for x in 0..res {
            let u = (x as f32 + 0.5) / res as f32;
            let v = 1.0 - (y as f32 + 0.5) / res as f32;
            if !(0.52..=0.78).contains(&u) || !(0.12..=0.38).contains(&v) {
                continue;
            }
            let i = (y * res + x) * ch;
            for c in 0..ch {
                sum += (a[i + c] as i32 - b[i + c] as i32).unsigned_abs() as u64;
            }
            n += ch;
        }
    }
    (sum as f64 / n as f64 / 255.0, n / 3)
}

fn main() {
    let res = 256u32;
    let doc = SculptDoc::new("v110-mirror", build_shape("sphere", 24.0).unwrap());
    let (mesh, uv) = mirrored_pair();
    let base = UvBakeOptions {
        resolution: res,
        normal: true,
        ao: true,
        cavity: false,
        curvature: false,
        thickness: false,
        color: false,
        mirror_reuse: true,
        ..UvBakeOptions::default()
    };
    let run = |reuse: bool| -> (f64, gouge_core::bake::UvBakeResult) {
        let mut opts = base.clone();
        opts.mirror_reuse = reuse;
        let mut times = Vec::new();
        let mut last = None;
        for _ in 0..3 {
            let t0 = Instant::now();
            let r = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &|_| {}).unwrap();
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
            last = Some(r);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (times[1], last.unwrap())
    };
    let (t_direct, direct) = run(false);
    let (t_reuse, reuse) = run(true);
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"resolution\": {res},\n"));
    out.push_str(&format!("  \"direct_ms_median\": {t_direct:.3},\n"));
    out.push_str(&format!("  \"reuse_ms_median\": {t_reuse:.3},\n"));
    out.push_str(&format!(
        "  \"time_saved_ms\": {:.3},\n  \"time_saved_pct\": {:.2},\n",
        t_direct - t_reuse,
        (t_direct - t_reuse) / t_direct * 100.0
    ));
    out.push_str(&format!(
        "  \"pairs\": {},\n  \"reused_islands\": {:?},\n  \"reused_triangles\": {},\n  \"reused_texels\": {},\n",
        reuse.mirror.pairs,
        reuse.mirror.reused_islands,
        reuse.mirror.reused_triangles,
        reuse.mirror.reused_texels
    ));
    let mut maps = Vec::new();
    for (dr, rr) in direct.files.iter().zip(reuse.files.iter()) {
        let (_, _, _, dp) = decode_png_map(&dr.data).unwrap();
        let (_, _, _, rp) = decode_png_map(&rr.data).unwrap();
        let ch = if dr.map == "normal" { 3 } else { 1 };
        let (m, n) = mae(&dp, &rp, res as usize, ch);
        maps.push(format!(
            "    {{\"map\": \"{}\", \"mae\": {:.5}, \"texels\": {}}}",
            dr.map, m, n
        ));
    }
    out.push_str("  \"quality\": [\n");
    out.push_str(&maps.join(",\n"));
    out.push_str("\n  ]\n}\n");
    print!("{out}");
}
