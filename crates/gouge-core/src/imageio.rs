//! Image encoders for the bakers: 8-bit and 16-bit PNG plus uncompressed half-float OpenEXR.
//!
//! The EXR writer emits one scanline block per row with three half-float channels (B, G, R) in
//! the order the OpenEXR specification requires. Compression is NO_COMPRESSION, so the file is
//! lossless and readable by every EXR reader without a codec.

use std::io::Cursor;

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
    if width == 0 || height == 0 {
        return Err("EXR dimensions must be positive".to_owned());
    }
    if channels != 1 && channels != 3 {
        return Err(format!("EXR channels must be 1 or 3 (got {channels})"));
    }
    let n = width as usize * height as usize * channels as usize;
    if data.len() != n {
        return Err("EXR float data does not match its dimensions".to_owned());
    }
    let ch_count = channels as usize;
    let mut out = Vec::with_capacity(512 + height as usize * (16 + width as usize * ch_count * 4));
    out.extend_from_slice(&[0x76, 0x2F, 0x31, 0x01]);
    out.extend_from_slice(&2u32.to_le_bytes());
    // Channel list: alphabetical (B, G, R or a single Y), FLOAT (pixel type 2).
    let names: &[&str] = if ch_count == 3 {
        &["B", "G", "R"]
    } else {
        &["Y"]
    };
    let mut ch = Vec::new();
    for name in names {
        ch.extend_from_slice(name.as_bytes());
        ch.push(0);
        ch.extend_from_slice(&2i32.to_le_bytes()); // FLOAT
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

    let row_bytes = width as usize * ch_count * 4;
    let data_start = out.len() + height as usize * 8;
    let mut offset = data_start as u64;
    for _ in 0..height {
        out.extend_from_slice(&offset.to_le_bytes());
        offset += 8 + row_bytes as u64;
    }
    for y in 0..height as usize {
        out.extend_from_slice(&(y as i32).to_le_bytes());
        out.extend_from_slice(&(row_bytes as i32).to_le_bytes());
        let row = &data[y * width as usize * ch_count..(y + 1) * width as usize * ch_count];
        for c in 0..ch_count {
            // Channel order B, G, R (slots 2, 1, 0); the single Y channel is slot 0.
            let slot = if ch_count == 3 { 2 - c } else { 0 };
            for x in 0..width as usize {
                out.extend_from_slice(&row[x * ch_count + slot].to_le_bytes());
            }
        }
    }
    Ok(out)
}

/// Decode an uncompressed 32-bit float OpenEXR written by [`encode_exr_f32`]: 1 channel
/// (`Y`) or 3 channels (`B`, `G`, `R`). Returns width, height, channels and the samples in
/// pixel order (RGB for 3 channels, one value per pixel for 1).
pub fn decode_exr_f32(bytes: &[u8]) -> Result<(u32, u32, u32, Vec<f32>), String> {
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
    let ch_count = channels.len();
    if ch_count != 1 && ch_count != 3 {
        return Err(format!(
            "expected one or three EXR channels, found {ch_count}"
        ));
    }
    if channels.iter().any(|(_, t)| *t != 2) {
        return Err("only 32-bit float EXR channels are supported".to_owned());
    }
    let mut out = vec![0.0f32; width as usize * height as usize * ch_count];
    let row_bytes = width as usize * ch_count * 4;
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
                "Y" => 0,
                _ => ci.min(ch_count - 1),
            };
            for x in 0..width as usize {
                let v = f32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]);
                p += 4;
                out[(yy as usize * width as usize + x) * ch_count + slot] = v;
            }
        }
    }
    Ok((width, height, ch_count as u32, out))
}
