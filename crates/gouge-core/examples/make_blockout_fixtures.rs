//! Generates the small checked-in blockout test images under `examples/blockout/`.
//! Run with: `cargo run -p gouge-core --example make_blockout_fixtures`.

use std::fs;
use std::path::Path;

fn write_png(path: &Path, w: usize, h: usize, rgba: &[u8]) {
    let file = fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}

fn main() {
    let dir = Path::new("examples/blockout");
    fs::create_dir_all(dir).expect("create examples/blockout");

    // 64 x 64 RGB mushroom silhouette on a light grey background.
    let (w, h) = (64usize, 64usize);
    let mut rgba = vec![235u8; w * h * 4];
    for i in 0..w * h {
        rgba[i * 4 + 3] = 255;
    }
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            // Stem rectangle and cap ellipse.
            let stem = (fx - 32.0).abs() < 6.0 && fy > 34.0 && fy < 57.0;
            let cap = ((fx - 32.0) / 22.0).powi(2) + ((fy - 30.0) / 12.0).powi(2) < 1.0;
            let door = (fx - 32.0).abs() < 3.0 && fy > 46.0 && fy < 57.0;
            let i = (y * w + x) * 4;
            let g = if door {
                120
            } else if stem || cap {
                35
            } else {
                235
            };
            rgba[i] = g;
            rgba[i + 1] = g;
            rgba[i + 2] = g;
            rgba[i + 3] = 255;
        }
    }
    write_png(&dir.join("mushroom.png"), w, h, &rgba);

    // 48 x 48 RGBA asymmetric arrow silhouette (transparent background, grey fill).
    let (aw, ah) = (48usize, 48usize);
    let mut arrow = vec![0u8; aw * ah * 4];
    for y in 0..ah {
        for x in 0..aw {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let shaft = fx > 4.0 && fx < 24.0 && (fy - 24.0).abs() < 5.0;
            let head = fx >= 24.0 && fx < 34.0 - (fy - 24.0).abs() * 0.9;
            if shaft || head {
                let i = (y * aw + x) * 4;
                let g = (70.0 + (fx - 4.0) * 4.0).min(220.0) as u8;
                arrow[i] = g;
                arrow[i + 1] = g;
                arrow[i + 2] = g;
                arrow[i + 3] = 255;
            }
        }
    }
    write_png(&dir.join("arrow.png"), aw, ah, &arrow);

    // 48 x 64 PGM P5 tower silhouette, placed slightly left of centre.
    let (pw, ph) = (48usize, 64usize);
    let mut pgm = Vec::with_capacity(pw * ph);
    for y in 0..ph {
        for x in 0..pw {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let body = (fx - 20.0).abs() < 6.0 && (18.0..60.0).contains(&fy);
            let roof = (fx - 20.0).abs() < 12.0 && (8.0..18.0).contains(&fy);
            let base = (fx - 20.0).abs() < 14.0 && (54.0..60.0).contains(&fy);
            pgm.push(if body || roof || base { 20 } else { 230 });
        }
    }
    let mut out = format!("P5\n{pw} {ph}\n255\n").into_bytes();
    out.extend_from_slice(&pgm);
    fs::write(dir.join("tower.pgm"), out).expect("write pgm");

    // 40 x 40 24-bit BMP diamond silhouette, bottom-up rows.
    let (bw, bh) = (40usize, 40usize);
    let stride = (bw * 3).div_ceil(4) * 4;
    let mut bmp = Vec::new();
    bmp.extend_from_slice(b"BM");
    let data_off = 54u32;
    let size = data_off + (stride * bh) as u32;
    bmp.extend_from_slice(&size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&data_off.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&(bw as i32).to_le_bytes());
    bmp.extend_from_slice(&(bh as i32).to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&((stride * bh) as u32).to_le_bytes());
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    for row in 0..bh {
        let fy = (bh - 1 - row) as f32 + 0.5;
        for x in 0..bw {
            let fx = x as f32 + 0.5;
            let g = if (fx - 20.0).abs() + (fy - 20.0).abs() < 14.0 {
                30u8
            } else {
                240u8
            };
            bmp.extend_from_slice(&[g, g, g]);
        }
        while bmp.len() % 4 != 0 {
            bmp.push(0);
        }
    }
    fs::write(dir.join("diamond.bmp"), bmp).expect("write bmp");

    println!("wrote fixtures to {}", dir.display());
}
