//! Minimal animated GIF89a encoder for turntable exports: RGBA8 frames in, a looping 256
//! colour GIF out. The palette is built with median cut on the frames, pixels map to the
//! nearest palette entry through a 5-bit colour cache, and the indexed frames are LZW
//! compressed. No external dependency, deterministic for the same frames.

use std::collections::HashMap;

/// Quantise one channel to 5 bits for the nearest-colour cache key.
#[inline]
fn q5(v: u8) -> u32 {
    (v as u32 * 31 + 127) / 255
}

/// Build a 256-colour palette from sampled RGBA pixels with median cut.
fn median_cut(frames: &[&[u8]], channels: usize) -> Vec<[u8; 3]> {
    // Sample at most about 100k pixels evenly across all frames.
    let total_px: usize = frames
        .iter()
        .map(|f| f.len() / channels)
        .sum::<usize>()
        .max(1);
    let stride = (total_px / 100_000).max(1);
    let mut samples: Vec<[u8; 3]> = Vec::with_capacity(total_px / stride + 16);
    let mut counter = 0usize;
    for frame in frames {
        for px in frame.chunks_exact(channels) {
            if counter.is_multiple_of(stride) {
                samples.push([px[0], px[1], px[2]]);
            }
            counter += 1;
        }
    }
    if samples.is_empty() {
        return vec![[0, 0, 0]; 256];
    }
    struct Box {
        lo: usize,
        hi: usize,
    }
    let mut boxes = vec![Box {
        lo: 0,
        hi: samples.len(),
    }];
    let rank = |a: [u8; 3], c: usize| a[c] as u16;
    while boxes.len() < 256 {
        // Pick the box with the largest channel range that still has more than one sample.
        let mut best = None;
        let mut best_range = 0u16;
        for (i, b) in boxes.iter().enumerate() {
            if b.hi - b.lo <= 1 {
                continue;
            }
            let mut range = 0u16;
            for c in 0..3 {
                let mut lo = 255u16;
                let mut hi = 0u16;
                for s in &samples[b.lo..b.hi] {
                    let v = rank(*s, c);
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                range = range.max(hi - lo);
            }
            if range > best_range {
                best_range = range;
                best = Some(i);
            }
        }
        let Some(i) = best else {
            break;
        };
        let b = Box {
            lo: boxes[i].lo,
            hi: boxes[i].hi,
        };
        // Split along the widest channel at the median.
        let mut widest = 0usize;
        let mut widest_range = 0u16;
        for c in 0..3 {
            let mut lo = 255u16;
            let mut hi = 0u16;
            for s in &samples[b.lo..b.hi] {
                let v = rank(*s, c);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if hi - lo > widest_range {
                widest_range = hi - lo;
                widest = c;
            }
        }
        let slice = &mut samples[b.lo..b.hi];
        slice.sort_by_key(|s| rank(*s, widest));
        let mid = b.lo + slice.len() / 2;
        boxes[i].hi = mid;
        boxes.push(Box { lo: mid, hi: b.hi });
    }
    let mut palette = Vec::with_capacity(256);
    for b in &boxes {
        let n = (b.hi - b.lo).max(1) as u64;
        let mut acc = [0u64; 3];
        for s in &samples[b.lo..b.hi] {
            for c in 0..3 {
                acc[c] += s[c] as u64;
            }
        }
        palette.push([
            ((acc[0] as f64 / n as f64).round()) as u8,
            ((acc[1] as f64 / n as f64).round()) as u8,
            ((acc[2] as f64 / n as f64).round()) as u8,
        ]);
    }
    while palette.len() < 256 {
        palette.push([0, 0, 0]);
    }
    palette
}

/// Map every pixel of one RGBA frame to a palette index.
fn index_frame(
    frame: &[u8],
    channels: usize,
    palette: &[[u8; 3]],
    cache: &mut HashMap<u32, u8>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame.len() / channels);
    for px in frame.chunks_exact(channels) {
        let (r, g, b) = (px[0], px[1], px[2]);
        let key = (q5(r) << 10) | (q5(g) << 5) | q5(b);
        let idx = match cache.get(&key) {
            Some(&i) => i,
            None => {
                let mut best = 0u8;
                let mut best_d = u32::MAX;
                for (i, p) in palette.iter().enumerate() {
                    let dr = r as i32 - p[0] as i32;
                    let dg = g as i32 - p[1] as i32;
                    let db = b as i32 - p[2] as i32;
                    let d = (dr * dr + dg * dg + db * db) as u32;
                    if d < best_d {
                        best_d = d;
                        best = i as u8;
                        if d == 0 {
                            break;
                        }
                    }
                }
                cache.insert(key, best);
                best
            }
        };
        out.push(idx);
    }
    out
}

/// Write bits LSB-first into a growing byte buffer.
struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    bits: u32,
}

impl BitWriter {
    fn push(&mut self, code: u32, width: u32) {
        self.acc |= code << self.bits;
        self.bits += width;
        while self.bits >= 8 {
            self.out.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.acc & 0xFF) as u8);
        }
        self.out
    }
}

/// LZW-compress one indexed frame with an 8-bit minimum code size.
fn lzw_encode(indices: &[u8]) -> Vec<u8> {
    const CLEAR: u16 = 256;
    const END: u16 = 257;
    let mut bits = BitWriter {
        out: Vec::with_capacity(indices.len() / 2 + 16),
        acc: 0,
        bits: 0,
    };
    let mut width = 9u32;
    let mut next = 258u16;
    let mut table: HashMap<(u16, u8), u16> = HashMap::new();
    bits.push(CLEAR as u32, width);
    let mut prefix: Option<u16> = None;
    for &b in indices {
        match prefix {
            None => prefix = Some(b as u16),
            Some(p) => {
                if let Some(&code) = table.get(&(p, b)) {
                    prefix = Some(code);
                } else {
                    bits.push(p as u32, width);
                    if next < 4096 {
                        table.insert((p, b), next);
                        next += 1;
                        if next > (1u16 << width) && width < 12 {
                            width += 1;
                        }
                    } else {
                        bits.push(CLEAR as u32, width);
                        table.clear();
                        next = 258;
                        width = 9;
                    }
                    prefix = Some(b as u16);
                }
            }
        }
    }
    if let Some(p) = prefix {
        bits.push(p as u32, width);
    }
    bits.push(END as u32, width);
    bits.finish()
}

/// Append sub-blocks of at most 255 bytes terminated by a zero byte.
fn push_subblocks(out: &mut Vec<u8>, data: &[u8]) {
    for chunk in data.chunks(255) {
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out.push(0);
}

/// Encode RGBA8 frames as an animated, looping GIF89a with one global 256-colour palette.
/// `delay_cs` is the frame delay in hundredths of a second (2 = 50 fps, 4 = 25 fps,
/// 5 = 20 fps).
pub fn encode_gif(
    width: u32,
    height: u32,
    frames: &[Vec<u8>],
    delay_cs: u16,
) -> Result<Vec<u8>, String> {
    encode_gif_with(width, height, frames, delay_cs, false)
}

/// Encode RGBA8 frames as an animated, looping GIF89a. When `per_frame_palette` is true the
/// file has no global colour table: every frame carries its own 256-colour local palette built
/// from that frame alone, which keeps the colours of one frame from being spent on another.
/// When it is false the output is byte-identical to [`encode_gif`].
pub fn encode_gif_with(
    width: u32,
    height: u32,
    frames: &[Vec<u8>],
    delay_cs: u16,
    per_frame_palette: bool,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(format!(
            "GIF dimensions {width} x {height} are outside 1..=4096"
        ));
    }
    if frames.is_empty() {
        return Err("a GIF needs at least one frame".to_owned());
    }
    let want = width as usize * height as usize * 4;
    for (i, f) in frames.iter().enumerate() {
        if f.len() != want {
            return Err(format!(
                "GIF frame {i} has {} bytes, expected {want} (RGBA {width} x {height})",
                f.len()
            ));
        }
    }
    let global_palette = if per_frame_palette {
        None
    } else {
        Some(median_cut(
            &frames.iter().map(|f| f.as_slice()).collect::<Vec<_>>(),
            4,
        ))
    };
    let mut out: Vec<u8> = Vec::with_capacity(want / 2 * frames.len() + 1024);
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&(width as u16).to_le_bytes());
    out.extend_from_slice(&(height as u16).to_le_bytes());
    match &global_palette {
        Some(palette) => {
            // Global colour table, 8-bit resolution, 256 entries.
            out.push(0xF7);
            out.push(0);
            out.push(0);
            for p in palette {
                out.extend_from_slice(p);
            }
        }
        None => {
            // No global colour table; colour resolution 8 bits, no sort, no table.
            out.push(0x70);
            out.push(0);
            out.push(0);
        }
    }
    // NETSCAPE2.0 loop forever.
    out.extend_from_slice(&[0x21, 0xFF, 0x0B]);
    out.extend_from_slice(b"NETSCAPE2.0");
    out.extend_from_slice(&[0x03, 0x01, 0x00, 0x00, 0x00]);
    let mut cache: HashMap<u32, u8> = HashMap::new();
    for frame in frames {
        // Graphic control extension: disposal "do not dispose" (1), delay, no transparency.
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04]);
        out.extend_from_slice(&delay_cs.to_le_bytes());
        out.extend_from_slice(&[0x00, 0x00]);
        // Image descriptor: full frame.
        out.push(0x2C);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(width as u16).to_le_bytes());
        out.extend_from_slice(&(height as u16).to_le_bytes());
        let indices = if let Some(palette) = &global_palette {
            // Global colour table.
            out.push(0);
            index_frame(frame, 4, palette, &mut cache)
        } else {
            // Local colour table: flag set, 8-bit resolution, 256 entries.
            let palette = median_cut(&[frame.as_slice()], 4);
            out.push(0x87);
            for p in &palette {
                out.extend_from_slice(p);
            }
            let mut local_cache: HashMap<u32, u8> = HashMap::new();
            index_frame(frame, 4, &palette, &mut local_cache)
        };
        out.push(8); // LZW minimum code size
        let lzw = lzw_encode(&indices);
        push_subblocks(&mut out, &lzw);
    }
    out.push(0x3B);
    Ok(out)
}
