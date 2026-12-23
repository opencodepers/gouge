//! Image encoders for the bakers: 8-bit and 16-bit PNG plus OpenEXR (uncompressed half-float
//! RGB and 32-bit float with NO, ZIP or ZIPS compression and optional square tiles).
//!
//! All EXR output is lossless and follows the OpenEXR file layout: half-float RGB is written
//! as uncompressed scanlines; float32 maps are written as scanline blocks (one line for NO and
//! ZIPS, 16 lines for ZIP) or ONE_LEVEL tile blocks, with the standard ZIP predictor and byte
//! interleave followed by a zlib stream. A block that does not shrink is stored raw.

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::{Cursor, Read, Write};

/// Encode 8-bit grey samples as a PNG.
pub fn encode_png_gray8(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() != width as usize * height as usize {
        return Err("grey PNG data does not match its dimensions".to_owned());
    }
    encode_png(
        width,
        height,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
        data,
    )
}

/// Encode 8-bit RGB samples (three bytes per pixel) as a PNG.
pub fn encode_png_rgb8(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() != width as usize * height as usize * 3 {
        return Err("RGB PNG data does not match its dimensions".to_owned());
    }
    encode_png(
        width,
        height,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        data,
    )
}

/// Encode 16-bit grey samples as a PNG.
pub fn encode_png_gray16(width: u32, height: u32, data: &[u16]) -> Result<Vec<u8>, String> {
    if data.len() != width as usize * height as usize {
        return Err("grey 16-bit PNG data does not match its dimensions".to_owned());
    }
    let bytes = to_be16(data);
    encode_png(
        width,
        height,
        png::ColorType::Grayscale,
        png::BitDepth::Sixteen,
        &bytes,
    )
}

/// Encode 16-bit RGB samples (three samples per pixel) as a PNG.
pub fn encode_png_rgb16(width: u32, height: u32, data: &[u16]) -> Result<Vec<u8>, String> {
    if data.len() != width as usize * height as usize * 3 {
        return Err("RGB 16-bit PNG data does not match its dimensions".to_owned());
    }
    let bytes = to_be16(data);
    encode_png(
        width,
        height,
        png::ColorType::Rgb,
        png::BitDepth::Sixteen,
        &bytes,
    )
}

fn to_be16(data: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * 2);
    for &v in data {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

fn encode_png(
    width: u32,
    height: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(Cursor::new(&mut out), width, height);
        enc.set_color(color);
        enc.set_depth(depth);
        let mut writer = enc
            .write_header()
            .map_err(|e| format!("PNG header error: {e}"))?;
        writer
            .write_image_data(data)
            .map_err(|e| format!("PNG write error: {e}"))?;
    }
    Ok(out)
}

/// Round a float to an IEEE 754 binary16 value, round to nearest even.
pub fn f32_to_f16(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;
    if exp == 0xFF {
        // Inf or NaN.
        return sign | 0x7C00 | if mant != 0 { 0x0200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1F {
        return sign | 0x7C00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (14 - e);
        let half = (m + 1) >> 1;
        return sign | half as u16;
    }
    let half_mant = mant + 0x0000_1000;
    let (mant_out, e_out) = if half_mant & 0x0080_0000 != 0 {
        (0u32, e + 1)
    } else {
        (half_mant >> 13, e)
    };
    if e_out >= 0x1F {
        return sign | 0x7C00;
    }
    sign | ((e_out as u16) << 10) | (mant_out as u16)
}

/// Decode an IEEE 754 binary16 value to f32.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h >> 15) & 1) as u32;
    let exp = ((h >> 10) & 0x1F) as u32;
    let mant = (h & 0x3FF) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign << 31
        } else {
            let mut m = mant;
            let mut e = 127 - 15 + 1;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x3FF;
            (sign << 31) | ((e as u32) << 23) | (m << 13)
        }
    } else if exp == 0x1F {
        (sign << 31) | (0xFF << 23) | (mant << 13)
    } else {
        (sign << 31) | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

fn attr(out: &mut Vec<u8>, name: &str, ty: &str, value: &[u8]) {
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(ty.as_bytes());
    out.push(0);
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value);
}

/// Encode RGB float samples (three f32 per pixel, row-major from top to bottom) as an
/// uncompressed half-float OpenEXR image.
pub fn encode_exr_rgb(width: u32, height: u32, data: &[f32]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("EXR dimensions must be positive".to_owned());
    }
    if data.len() != width as usize * height as usize * 3 {
        return Err("EXR RGB data does not match its dimensions".to_owned());
    }
    let mut out = Vec::with_capacity(512 + height as usize * (16 + width as usize * 6));
    out.extend_from_slice(&[0x76, 0x2F, 0x31, 0x01]);
    out.extend_from_slice(&2u32.to_le_bytes());
    // channels: B, G, R (alphabetical, as the format requires).
    let mut ch = Vec::new();
    for name in ["B", "G", "R"] {
        ch.extend_from_slice(name.as_bytes());
        ch.push(0);
        ch.extend_from_slice(&1i32.to_le_bytes()); // HALF
        ch.push(0); // pLinear
        ch.extend_from_slice(&[0, 0, 0]); // reserved
        ch.extend_from_slice(&1i32.to_le_bytes()); // xSampling
        ch.extend_from_slice(&1i32.to_le_bytes()); // ySampling
    }
    ch.push(0);
    attr(&mut out, "channels", "chlist", &ch);
    attr(&mut out, "compression", "compression", &[0u8]);
    let mut box2i = Vec::with_capacity(16);
    box2i.extend_from_slice(&0i32.to_le_bytes());
    box2i.extend_from_slice(&0i32.to_le_bytes());
    box2i.extend_from_slice(&((width - 1) as i32).to_le_bytes());
    box2i.extend_from_slice(&((height - 1) as i32).to_le_bytes());
    attr(&mut out, "dataWindow", "box2i", &box2i);
    attr(&mut out, "displayWindow", "box2i", &box2i);
    attr(&mut out, "lineOrder", "lineOrder", &[0u8]);
    attr(&mut out, "pixelAspectRatio", "float", &1.0f32.to_le_bytes());
    let mut center = Vec::with_capacity(8);
    center.extend_from_slice(&0.0f32.to_le_bytes());
    center.extend_from_slice(&0.0f32.to_le_bytes());
    attr(&mut out, "screenWindowCenter", "v2f", &center);
    attr(
        &mut out,
        "screenWindowWidth",
        "float",
        &1.0f32.to_le_bytes(),
    );
    out.push(0); // end of header

    let row_bytes = width as usize * 3 * 2;
    let data_start = out.len() + height as usize * 8;
    let mut offset = data_start as u64;
    for _ in 0..height {
        out.extend_from_slice(&offset.to_le_bytes());
        offset += 8 + row_bytes as u64;
    }
    for y in 0..height as usize {
        out.extend_from_slice(&(y as i32).to_le_bytes());
        out.extend_from_slice(&(row_bytes as i32).to_le_bytes());
        let row = &data[y * width as usize * 3..(y + 1) * width as usize * 3];
        // Channel order B, G, R: each channel is a full row of half floats.
        for c in [2usize, 1, 0] {
            for x in 0..width as usize {
                let v = row[x * 3 + c];
                out.extend_from_slice(&f32_to_f16(v).to_le_bytes());
            }
        }
    }
    Ok(out)
}

/// Decode an uncompressed half-float RGB EXR written by [`encode_exr_rgb`] (or any writer that
/// uses NO_COMPRESSION and HALF RGB channels). Used by tests and tools to check a map without
/// another EXR decoder.
pub fn decode_exr_rgb(bytes: &[u8]) -> Result<(u32, u32, Vec<f32>), String> {
    if bytes.len() < 8 || bytes[..4] != [0x76, 0x2F, 0x31, 0x01] {
        return Err("not an OpenEXR file (bad magic)".to_owned());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version & 0xFF != 2 {
        return Err(format!("unsupported EXR version {}", version & 0xFF));
    }
    if version & 0x200 != 0 {
        return Err("tiled EXR files are not supported".to_owned());
    }
    let mut pos = 8usize;
    let mut channels: Vec<(String, i32)> = Vec::new();
    let mut compression = 0i32;
    let mut data_window: Option<(i32, i32, i32, i32)> = None;
    loop {
        if pos >= bytes.len() {
            return Err("truncated EXR header".to_owned());
        }
        if bytes[pos] == 0 {
            pos += 1;
            break;
        }
        let read_cstr = |pos: &mut usize| -> Result<String, String> {
            let start = *pos;
            while *pos < bytes.len() && bytes[*pos] != 0 {
                *pos += 1;
            }
            if *pos >= bytes.len() {
                return Err("truncated EXR header string".to_owned());
            }
            let s = String::from_utf8_lossy(&bytes[start..*pos]).into_owned();
            *pos += 1;
            Ok(s)
        };
        let name = read_cstr(&mut pos)?;
        let _ty = read_cstr(&mut pos)?;
        if pos + 4 > bytes.len() {
            return Err("truncated EXR attribute".to_owned());
        }
        let len = u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        pos += 4;
        if pos + len > bytes.len() {
            return Err("truncated EXR attribute value".to_owned());
        }
        let val = &bytes[pos..pos + len];
        pos += len;
        match name.as_str() {
            "channels" => {
                let mut p = 0usize;
                while p < val.len() && val[p] != 0 {
                    let start = p;
                    while p < val.len() && val[p] != 0 {
                        p += 1;
                    }
                    let cname = String::from_utf8_lossy(&val[start..p]).into_owned();
                    p += 1;
                    if p + 16 > val.len() {
                        return Err("truncated EXR channel entry".to_owned());
                    }
                    let ptype = i32::from_le_bytes([val[p], val[p + 1], val[p + 2], val[p + 3]]);
                    p += 16;
                    channels.push((cname, ptype));
                }
            }
            "compression" => {
                if val.len() != 1 {
                    return Err("bad EXR compression attribute".to_owned());
                }
                compression = val[0] as i32;
            }
            "dataWindow" => {
                if val.len() != 16 {
                    return Err("bad EXR dataWindow attribute".to_owned());
                }
                let f = |i: usize| i32::from_le_bytes([val[i], val[i + 1], val[i + 2], val[i + 3]]);
                data_window = Some((f(0), f(4), f(8), f(12)));
            }
            _ => {}
        }
    }
    if compression != 0 {
        return Err(format!(
            "unsupported EXR compression {compression} (only uncompressed is supported)"
        ));
    }
    let (x0, y0, x1, y1) = data_window.ok_or_else(|| "EXR has no dataWindow".to_owned())?;
    if x0 != 0 || y0 != 0 || x1 < 0 || y1 < 0 {
        return Err("EXR dataWindow must start at 0,0".to_owned());
    }
    let width = (x1 + 1) as u32;
    let height = (y1 + 1) as u32;
    if channels.len() != 3 {
        return Err(format!(
            "expected three EXR channels (R, G, B), found {}",
            channels.len()
        ));
    }
    if channels.iter().any(|(_, t)| *t != 1) {
        return Err("only half-float EXR channels are supported".to_owned());
    }
    let mut out = vec![0.0f32; width as usize * height as usize * 3];
    let row_bytes = width as usize * 3 * 2;
    for _y in 0..height as usize {
        if pos + 8 > bytes.len() {
            return Err("truncated EXR scanline table".to_owned());
        }
        let off = u64::from_le_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        if off + 8 + row_bytes > bytes.len() {
            return Err("EXR scanline offset out of range".to_owned());
        }
        let yy = i32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        let size = i32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        if yy < 0 || yy as u32 >= height || size as usize != row_bytes {
            return Err("bad EXR scanline".to_owned());
        }
        let mut p = off + 8;
        for (ci, (cname, _)) in channels.iter().enumerate() {
            let slot = match cname.as_str() {
                "R" => 0,
                "G" => 1,
                "B" => 2,
                _ => ci.min(2),
            };
            for x in 0..width as usize {
                let h = u16::from_le_bytes([bytes[p], bytes[p + 1]]);
                p += 2;
                out[(yy as usize * width as usize + x) * 3 + slot] = f16_to_f32(h);
            }
        }
    }
    Ok((width, height, out))
}

/// Compression modes for [`encode_exr_f32_with`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExrCompression {
    /// `NO_COMPRESSION` (code 0): raw, uncompressed blocks.
    #[default]
    None,
    /// `ZIP_COMPRESSION` (code 3): zlib over blocks of 16 scanlines (scanline files), or over
    /// one whole tile (tiled files).
    Zip,
    /// `ZIPS_COMPRESSION` (code 2): zlib over one scanline at a time (scanline files), or over
    /// one whole tile (tiled files).
    Zips,
}

impl ExrCompression {
    /// The OpenEXR `compression` attribute byte for this mode.
    pub fn code(self) -> u8 {
        match self {
            ExrCompression::None => 0,
            ExrCompression::Zip => 3,
            ExrCompression::Zips => 2,
        }
    }

    /// Short name used in CLI and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            ExrCompression::None => "none",
            ExrCompression::Zip => "zip",
            ExrCompression::Zips => "zips",
        }
    }
}

/// Options for [`encode_exr_f32_with`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExrWriteOptions {
    /// Compression mode (default: uncompressed, the v1.8.0 behaviour).
    pub compression: ExrCompression,
    /// Square tile edge in pixels (1 to 4096). `None` writes scanline blocks.
    pub tiles: Option<u32>,
}

/// Largest supported tile edge in pixels.
pub const MAX_EXR_TILE: u32 = 4096;

/// Channel names in the alphabetical order OpenEXR stores them: `B, G, R` for three channels
/// (returned as RGB) or a single `Y`.
fn exr_channel_names(ch_count: usize) -> &'static [&'static str] {
    if ch_count == 3 {
        &["B", "G", "R"]
    } else {
        &["Y"]
    }
}

/// Raw (uncompressed) bytes of one scanline or tile block: rows from `y0` to `y0 + block_h`,
/// each row planar per channel in alphabetical order (`B, G, R` or `Y`).
fn exr_block_bytes(
    data: &[f32],
    width: usize,
    ch_count: usize,
    x0: usize,
    y0: usize,
    block_w: usize,
    block_h: usize,
) -> Vec<u8> {
    let mut raw = Vec::with_capacity(block_w * block_h * ch_count * 4);
    for y in y0..y0 + block_h {
        let row = &data[(y * width + x0) * ch_count..(y * width + x0 + block_w) * ch_count];
        for c in 0..ch_count {
            // B, G, R on disk when there are three channels; the single Y channel is slot 0.
            let slot = if ch_count == 3 { 2 - c } else { 0 };
            for x in 0..block_w {
                raw.extend_from_slice(&row[x * ch_count + slot].to_le_bytes());
            }
        }
    }
    raw
}

/// OpenEXR ZIP predictor and byte interleave: even bytes first, odd bytes second, then each
/// byte after the first is replaced by `(byte - previous + 128) mod 256`.
fn exr_zip_transform(raw: &[u8]) -> Vec<u8> {
    let n = raw.len();
    let mut t = vec![0u8; n];
    let half = n.div_ceil(2);
    let mut t1 = 0usize;
    let mut t2 = half;
    let mut i = 0usize;
    while i < n {
        t[t1] = raw[i];
        t1 += 1;
        i += 1;
        if i < n {
            t[t2] = raw[i];
            t2 += 1;
            i += 1;
        }
    }
    if n > 1 {
        let mut prev = t[0];
        for v in t.iter_mut().skip(1) {
            let cur = *v;
            *v = cur.wrapping_sub(prev).wrapping_add(128);
            prev = cur;
        }
    }
    t
}

/// Inverse of [`exr_zip_transform`]: cumulative predictor, then de-interleave.
fn exr_zip_untransform(t: &[u8]) -> Vec<u8> {
    let n = t.len();
    let mut p = t.to_vec();
    for i in 1..n {
        p[i] = p[i].wrapping_add(p[i - 1]).wrapping_sub(128);
    }
    let mut out = vec![0u8; n];
    let half = n.div_ceil(2);
    let mut t1 = 0usize;
    let mut t2 = half;
    let mut i = 0usize;
    while i < n {
        out[i] = p[t1];
        t1 += 1;
        i += 1;
        if i < n {
            out[i] = p[t2];
            t2 += 1;
            i += 1;
        }
    }
    out
}

/// Compress one block with zlib after the ZIP transform. If the result is not smaller than the
/// raw bytes, the raw bytes are stored (packed size = raw size), as the OpenEXR format requires.
fn exr_compress_block(raw: &[u8]) -> Vec<u8> {
    let t = exr_zip_transform(raw);
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    if enc.write_all(&t).is_err() {
        return raw.to_vec();
    }
    match enc.finish() {
        Ok(c) if c.len() < raw.len() => c,
        _ => raw.to_vec(),
    }
}

/// Reverse [`exr_compress_block`]: a block as large as the expected raw size is stored raw;
/// a smaller block is a zlib stream with the ZIP transform applied.
fn exr_decompress_block(block: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    if block.len() == expected {
        return Ok(block.to_vec());
    }
    if block.len() > expected {
        return Err(format!(
            "EXR block has {} packed bytes, expected at most {expected}",
            block.len()
        ));
    }
    let mut dec = ZlibDecoder::new(block);
    let mut out = Vec::with_capacity(expected);
    dec.read_to_end(&mut out)
        .map_err(|e| format!("EXR zlib error: {e}"))?;
    if out.len() != expected {
        return Err(format!(
            "EXR block decompressed to {} bytes, expected {expected}",
            out.len()
        ));
    }
    Ok(exr_zip_untransform(&out))
}

/// Write the EXR magic, version field and header attributes (uncompressed channels of the
/// given pixel type), followed by the end-of-header zero byte.
fn exr_write_header(
    out: &mut Vec<u8>,
    width: u32,
    height: u32,
    channels: &[(&str, i32)],
    compression: u8,
    tiled: Option<(u32, u32)>,
) {
    out.extend_from_slice(&[0x76, 0x2F, 0x31, 0x01]);
    let version: u32 = 2 | if tiled.is_some() { 0x200 } else { 0 };
    out.extend_from_slice(&version.to_le_bytes());
    let mut ch = Vec::new();
    for (name, ptype) in channels {
        ch.extend_from_slice(name.as_bytes());
        ch.push(0);
        ch.extend_from_slice(&ptype.to_le_bytes());
        ch.push(0); // pLinear
        ch.extend_from_slice(&[0, 0, 0]); // reserved
        ch.extend_from_slice(&1i32.to_le_bytes()); // xSampling
        ch.extend_from_slice(&1i32.to_le_bytes()); // ySampling
    }
    ch.push(0);
    attr(out, "channels", "chlist", &ch);
    attr(out, "compression", "compression", &[compression]);
    let mut box2i = Vec::with_capacity(16);
    box2i.extend_from_slice(&0i32.to_le_bytes());
    box2i.extend_from_slice(&0i32.to_le_bytes());
    box2i.extend_from_slice(&((width - 1) as i32).to_le_bytes());
    box2i.extend_from_slice(&((height - 1) as i32).to_le_bytes());
    attr(out, "dataWindow", "box2i", &box2i);
    attr(out, "displayWindow", "box2i", &box2i);
    attr(out, "lineOrder", "lineOrder", &[0u8]);
    attr(out, "pixelAspectRatio", "float", &1.0f32.to_le_bytes());
    let mut center = Vec::with_capacity(8);
    center.extend_from_slice(&0.0f32.to_le_bytes());
    center.extend_from_slice(&0.0f32.to_le_bytes());
    attr(out, "screenWindowCenter", "v2f", &center);
    attr(out, "screenWindowWidth", "float", &1.0f32.to_le_bytes());
    if let Some((tw, th)) = tiled {
        let mut td = Vec::with_capacity(9);
        td.extend_from_slice(&tw.to_le_bytes());
        td.extend_from_slice(&th.to_le_bytes());
        td.push(0); // level mode ONE_LEVEL (0), rounding mode ROUND_DOWN (0)
        attr(out, "tiles", "tiledesc", &td);
    }
    out.push(0); // end of header
}

/// Append the chunk offset table and chunk payloads. `blocks` holds the header words of each
/// chunk (the scanline `y`, or `tileX, tileY, levelX, levelY`) and the packed payload; the
/// packed size is written after the header words.
fn exr_write_chunks(out: &mut Vec<u8>, blocks: &[(Vec<i32>, Vec<u8>)]) {
    let mut offset = out.len() as u64 + blocks.len() as u64 * 8;
    for (head, payload) in blocks {
        out.extend_from_slice(&offset.to_le_bytes());
        offset += (head.len() * 4 + 4 + payload.len()) as u64;
    }
    for (head, payload) in blocks {
        for w in head {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend_from_slice(&(payload.len() as i32).to_le_bytes());
        out.extend_from_slice(payload);
    }
}

fn validate_exr_f32_args(
    width: u32,
    height: u32,
    channels: u32,
    data: &[f32],
) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err("EXR dimensions must be positive".to_owned());
    }
    if channels != 1 && channels != 3 {
        return Err(format!("EXR channels must be 1 or 3 (got {channels})"));
    }
    let ch_count = channels as usize;
    let n = width as usize * height as usize * ch_count;
    if data.len() != n {
        return Err("EXR float data does not match its dimensions".to_owned());
    }
    Ok(ch_count)
}

/// Encode 32-bit float samples as an uncompressed OpenEXR image (v1.8.0). `channels` is 1
/// (one `Y` channel, used for AO, curvature and the other scalar maps) or 3 (`B`, `G`, `R`,
/// used for normal and colour maps). Data is row-major from top to bottom, `channels`
/// samples per pixel, and is written unclamped.
pub fn encode_exr_f32(
    width: u32,
    height: u32,
    channels: u32,
    data: &[f32],
) -> Result<Vec<u8>, String> {
    encode_exr_f32_with(width, height, channels, data, &ExrWriteOptions::default())
}

/// Encode 32-bit float samples as an OpenEXR image with ZIP or ZIPS compression and optional
/// square tiles (v1.9.0). Channels are 1 (`Y`) or 3 (`B`, `G`, `R` on disk, data in RGB
/// order), 32-bit float, unclamped. With `tiles: Some(n)` the file is a ONE_LEVEL tiled EXR
/// with `n` x `n` tiles (the right and bottom tiles may be smaller); each tile is one chunk,
/// compressed as a whole block when compression is ZIP or ZIPS (the OpenEXR tiled-file
/// convention). Without tiles, ZIP compresses blocks of 16 scanlines and ZIPS one scanline
/// per block. A block that does not shrink is stored raw.
pub fn encode_exr_f32_with(
    width: u32,
    height: u32,
    channels: u32,
    data: &[f32],
    opts: &ExrWriteOptions,
) -> Result<Vec<u8>, String> {
    let ch_count = validate_exr_f32_args(width, height, channels, data)?;
    if let Some(ts) = opts.tiles {
        if ts == 0 || ts > MAX_EXR_TILE {
            return Err(format!("EXR tile size {ts} is outside 1..={MAX_EXR_TILE}"));
        }
    }
    let names: Vec<(&str, i32)> = exr_channel_names(ch_count)
        .iter()
        .map(|n| (*n, 2i32))
        .collect();
    let mut out = Vec::new();
    let w = width as usize;
    let h = height as usize;
    if let Some(ts) = opts.tiles {
        let tw = ts as usize;
        let th = ts as usize;
        exr_write_header(
            &mut out,
            width,
            height,
            &names,
            opts.compression.code(),
            Some((ts, ts)),
        );
        let nx = w.div_ceil(tw);
        let ny = h.div_ceil(th);
        let mut blocks = Vec::with_capacity(nx * ny);
        for ty in 0..ny {
            for tx in 0..nx {
                let x0 = tx * tw;
                let y0 = ty * th;
                let bw = (w - x0).min(tw);
                let bh = (h - y0).min(th);
                let raw = exr_block_bytes(data, w, ch_count, x0, y0, bw, bh);
                let payload = match opts.compression {
                    ExrCompression::None => raw,
                    _ => exr_compress_block(&raw),
                };
                blocks.push((vec![tx as i32, ty as i32, 0, 0], payload));
            }
        }
        exr_write_chunks(&mut out, &blocks);
    } else {
        let step: usize = match opts.compression {
            ExrCompression::Zip => 16,
            _ => 1,
        };
        exr_write_header(
            &mut out,
            width,
            height,
            &names,
            opts.compression.code(),
            None,
        );
        let mut blocks = Vec::with_capacity(h.div_ceil(step));
        let mut y0 = 0usize;
        while y0 < h {
            let bh = (h - y0).min(step);
            let raw = exr_block_bytes(data, w, ch_count, 0, y0, w, bh);
            let payload = match opts.compression {
                ExrCompression::None => raw,
                _ => exr_compress_block(&raw),
            };
            blocks.push((vec![y0 as i32], payload));
            y0 += step;
        }
        exr_write_chunks(&mut out, &blocks);
    }
    Ok(out)
}

/// Parse one EXR header (channels, compression, dataWindow, optional tiles). Returns the
/// position of the first byte after the header. Shared by the float32 and half-float readers.
struct ExrHeader {
    channels: Vec<(String, i32)>,
    compression: i32,
    data_window: (i32, i32, i32, i32),
    tiles: Option<(u32, u32)>,
    /// Level mode from the `tiles` attribute (low nibble of the mode byte).
    tile_level_mode: u8,
}

fn parse_exr_header(bytes: &[u8], tiled: bool) -> Result<(ExrHeader, usize), String> {
    let mut pos = 8usize;
    let mut channels: Vec<(String, i32)> = Vec::new();
    let mut compression = 0i32;
    let mut data_window: Option<(i32, i32, i32, i32)> = None;
    let mut tiles: Option<(u32, u32)> = None;
    let mut tile_level_mode = 0u8;
    loop {
        if pos >= bytes.len() {
            return Err("truncated EXR header".to_owned());
        }
        if bytes[pos] == 0 {
            pos += 1;
            break;
        }
        let read_cstr = |pos: &mut usize| -> Result<String, String> {
            let start = *pos;
            while *pos < bytes.len() && bytes[*pos] != 0 {
                *pos += 1;
            }
            if *pos >= bytes.len() {
                return Err("truncated EXR header string".to_owned());
            }
            let s = String::from_utf8_lossy(&bytes[start..*pos]).into_owned();
            *pos += 1;
            Ok(s)
        };
        let name = read_cstr(&mut pos)?;
        let _ty = read_cstr(&mut pos)?;
        if pos + 4 > bytes.len() {
            return Err("truncated EXR attribute".to_owned());
        }
        let len = u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        pos += 4;
        if pos + len > bytes.len() {
            return Err("truncated EXR attribute value".to_owned());
        }
        let val = &bytes[pos..pos + len];
        pos += len;
        match name.as_str() {
            "channels" => {
                let mut p = 0usize;
                while p < val.len() && val[p] != 0 {
                    let start = p;
                    while p < val.len() && val[p] != 0 {
                        p += 1;
                    }
                    let cname = String::from_utf8_lossy(&val[start..p]).into_owned();
                    p += 1;
                    if p + 16 > val.len() {
                        return Err("truncated EXR channel entry".to_owned());
                    }
                    let ptype = i32::from_le_bytes([val[p], val[p + 1], val[p + 2], val[p + 3]]);
                    p += 16;
                    channels.push((cname, ptype));
                }
            }
            "compression" => {
                if val.len() != 1 {
                    return Err("bad EXR compression attribute".to_owned());
                }
                compression = val[0] as i32;
            }
            "dataWindow" => {
                if val.len() != 16 {
                    return Err("bad EXR dataWindow attribute".to_owned());
                }
                let f = |i: usize| i32::from_le_bytes([val[i], val[i + 1], val[i + 2], val[i + 3]]);
                data_window = Some((f(0), f(4), f(8), f(12)));
            }
            "tiles" => {
                if val.len() != 9 {
                    return Err("bad EXR tiles attribute".to_owned());
                }
                let tw = u32::from_le_bytes([val[0], val[1], val[2], val[3]]);
                let th = u32::from_le_bytes([val[4], val[5], val[6], val[7]]);
                tile_level_mode = val[8] & 0x0F;
                tiles = Some((tw, th));
            }
            _ => {}
        }
    }
    let (x0, y0, x1, y1) = data_window.ok_or_else(|| "EXR has no dataWindow".to_owned())?;
    if x0 != 0 || y0 != 0 || x1 < 0 || y1 < 0 {
        return Err("EXR dataWindow must start at 0,0".to_owned());
    }
    if tiled {
        let (tw, th) = tiles.ok_or_else(|| "tiled EXR has no tiles attribute".to_owned())?;
        if tw == 0 || th == 0 {
            return Err("EXR tile size must be positive".to_owned());
        }
    }
    Ok((
        ExrHeader {
            channels,
            compression,
            data_window: (x0, y0, x1, y1),
            tiles,
            tile_level_mode,
        },
        pos,
    ))
}

/// Destination of one unpacked EXR block: the output samples, the full image width and the
/// pixel position of the block's top-left corner.
struct ExrBlockTarget<'a> {
    out: &'a mut [f32],
    width: usize,
    x0: usize,
    y0: usize,
}

/// Unpack one raw block (planar per channel, alphabetical channel order) into the target.
fn exr_unpack_block(
    raw: &[u8],
    header_channels: &[(String, i32)],
    ch_count: usize,
    block_w: usize,
    block_h: usize,
    target: &mut ExrBlockTarget<'_>,
) -> Result<(), String> {
    let expected = block_w * block_h * ch_count * 4;
    if raw.len() != expected {
        return Err(format!(
            "EXR block is {} bytes, expected {expected}",
            raw.len()
        ));
    }
    let mut p = 0usize;
    let width = target.width;
    for row in 0..block_h {
        let y = target.y0 + row;
        for (ci, (cname, _)) in header_channels.iter().enumerate() {
            let slot = match cname.as_str() {
                "R" => 0,
                "G" => 1,
                "B" => 2,
                "Y" => 0,
                _ => ci.min(ch_count - 1),
            };
            for col in 0..block_w {
                let v = f32::from_le_bytes([raw[p], raw[p + 1], raw[p + 2], raw[p + 3]]);
                p += 4;
                target.out[(y * width + target.x0 + col) * ch_count + slot] = v;
            }
        }
    }
    Ok(())
}

/// Decode a 32-bit float OpenEXR written by [`encode_exr_f32`] or [`encode_exr_f32_with`]:
/// 1 channel (`Y`) or 3 channels (`B`, `G`, `R`), uncompressed, ZIP or ZIPS, scanline or
/// ONE_LEVEL tiled. Returns width, height, channels and the samples in pixel order (RGB for
/// 3 channels, one value per pixel for 1).
pub fn decode_exr_f32(bytes: &[u8]) -> Result<(u32, u32, u32, Vec<f32>), String> {
    if bytes.len() < 8 || bytes[..4] != [0x76, 0x2F, 0x31, 0x01] {
        return Err("not an OpenEXR file (bad magic)".to_owned());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version & 0xFF != 2 {
        return Err(format!("unsupported EXR version {}", version & 0xFF));
    }
    let tiled = version & 0x200 != 0;
    let (hdr, pos) = parse_exr_header(bytes, tiled)?;
    let (_, _, x1, y1) = hdr.data_window;
    let width = (x1 + 1) as usize;
    let height = (y1 + 1) as usize;
    let ch_count = hdr.channels.len();
    if ch_count != 1 && ch_count != 3 {
        return Err(format!(
            "expected one or three EXR channels, found {ch_count}"
        ));
    }
    if hdr.channels.iter().any(|(_, t)| *t != 2) {
        return Err("only 32-bit float EXR channels are supported".to_owned());
    }
    let mut out = vec![0.0f32; width * height * ch_count];
    match hdr.compression {
        0 | 2 | 3 => {}
        other => {
            return Err(format!(
                "unsupported EXR compression {other} (supported: 0 none, 2 ZIPS, 3 ZIP)"
            ))
        }
    }
    let step: usize = match hdr.compression {
        3 => 16,
        _ => 1,
    };
    if tiled {
        let (tw, th) = hdr
            .tiles
            .ok_or_else(|| "tiled EXR has no tiles attribute".to_owned())?;
        if hdr.tile_level_mode != 0 {
            return Err(format!(
                "unsupported EXR tile level mode {} (only ONE_LEVEL is supported)",
                hdr.tile_level_mode
            ));
        }
        let (tw, th) = (tw as usize, th as usize);
        let nx = width.div_ceil(tw);
        let ny = height.div_ceil(th);
        let n_tiles = nx * ny;
        if pos + n_tiles * 8 > bytes.len() {
            return Err("truncated EXR tile offset table".to_owned());
        }
        for ti in 0..n_tiles {
            let off = u64::from_le_bytes([
                bytes[pos + ti * 8],
                bytes[pos + ti * 8 + 1],
                bytes[pos + ti * 8 + 2],
                bytes[pos + ti * 8 + 3],
                bytes[pos + ti * 8 + 4],
                bytes[pos + ti * 8 + 5],
                bytes[pos + ti * 8 + 6],
                bytes[pos + ti * 8 + 7],
            ]) as usize;
            if off + 20 > bytes.len() {
                return Err("EXR tile offset out of range".to_owned());
            }
            let rd = |i: usize| {
                i32::from_le_bytes([
                    bytes[off + i],
                    bytes[off + i + 1],
                    bytes[off + i + 2],
                    bytes[off + i + 3],
                ])
            };
            let (tx, ty, lx, ly) = (rd(0), rd(4), rd(8), rd(12));
            if tx < 0 || ty < 0 || tx as usize >= nx || ty as usize >= ny {
                return Err("EXR tile coordinate out of range".to_owned());
            }
            if lx != 0 || ly != 0 {
                return Err("EXR tile has a non-zero level".to_owned());
            }
            let packed = rd(16);
            if packed < 0 {
                return Err("bad EXR tile size".to_owned());
            }
            let packed = packed as usize;
            let x0 = tx as usize * tw;
            let y0 = ty as usize * th;
            let bw = (width - x0).min(tw);
            let bh = (height - y0).min(th);
            let expected = bw * bh * ch_count * 4;
            let start = off + 20;
            if start + packed > bytes.len() {
                return Err("EXR tile data out of range".to_owned());
            }
            let raw = if hdr.compression == 0 {
                if packed != expected {
                    return Err("bad uncompressed EXR tile size".to_owned());
                }
                bytes[start..start + packed].to_vec()
            } else {
                exr_decompress_block(&bytes[start..start + packed], expected)?
            };
            let mut target = ExrBlockTarget {
                out: &mut out,
                width,
                x0,
                y0,
            };
            exr_unpack_block(&raw, &hdr.channels, ch_count, bw, bh, &mut target)?;
        }
    } else {
        let n_blocks = height.div_ceil(step);
        if pos + n_blocks * 8 > bytes.len() {
            return Err("truncated EXR scanline table".to_owned());
        }
        for bi in 0..n_blocks {
            let off = u64::from_le_bytes([
                bytes[pos + bi * 8],
                bytes[pos + bi * 8 + 1],
                bytes[pos + bi * 8 + 2],
                bytes[pos + bi * 8 + 3],
                bytes[pos + bi * 8 + 4],
                bytes[pos + bi * 8 + 5],
                bytes[pos + bi * 8 + 6],
                bytes[pos + bi * 8 + 7],
            ]) as usize;
            if off + 8 > bytes.len() {
                return Err("EXR scanline offset out of range".to_owned());
            }
            let yy =
                i32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
            let packed = i32::from_le_bytes([
                bytes[off + 4],
                bytes[off + 5],
                bytes[off + 6],
                bytes[off + 7],
            ]);
            if yy < 0 || packed < 0 {
                return Err("bad EXR scanline header".to_owned());
            }
            let y0 = yy as usize;
            if y0 >= height || !y0.is_multiple_of(step) {
                return Err("bad EXR scanline".to_owned());
            }
            let bh = (height - y0).min(step);
            let packed = packed as usize;
            let start = off + 8;
            if start + packed > bytes.len() {
                return Err("EXR scanline block out of range".to_owned());
            }
            let expected = width * bh * ch_count * 4;
            let raw = if hdr.compression == 0 {
                if packed != expected {
                    return Err("bad uncompressed EXR scanline size".to_owned());
                }
                bytes[start..start + packed].to_vec()
            } else {
                exr_decompress_block(&bytes[start..start + packed], expected)?
            };
            let mut target = ExrBlockTarget {
                out: &mut out,
                width,
                x0: 0,
                y0,
            };
            exr_unpack_block(&raw, &hdr.channels, ch_count, width, bh, &mut target)?;
        }
    }
    Ok((width as u32, height as u32, ch_count as u32, out))
}
