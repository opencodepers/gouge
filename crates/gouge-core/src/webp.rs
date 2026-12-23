//! Minimal animated WebP encoder for turntable exports: RGBA8 frames in, a looping animated
//! WebP file out. Every frame is an independent lossless VP8L image (literal-coded pixels with
//! canonical Huffman codes, no transforms, no colour cache, no LZ77 back references) inside a
//! RIFF container (VP8X, ANIM, one ANMF per frame). No external dependency, deterministic for
//! the same frames.
//!
//! The container layout follows the WebP container specification: the VP8X chunk carries the
//! animation and alpha flags and the canvas size, ANIM carries the loop count, and each ANMF
//! chunk carries the frame rectangle, duration in milliseconds and a VP8L sub-chunk. Every
//! RIFF chunk is padded to an even byte count.

/// Write bits LSB-first into a growing byte buffer.
struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    bits: u32,
}

impl BitWriter {
    fn new(capacity: usize) -> Self {
        Self {
            out: Vec::with_capacity(capacity),
            acc: 0,
            bits: 0,
        }
    }

    /// Write the low `n` bits of `value`, least significant bit first (`n <= 24`).
    fn put(&mut self, value: u32, n: u32) {
        debug_assert!(n <= 24);
        let mask = if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
        self.acc |= ((value & mask) as u64) << self.bits;
        self.bits += n;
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

/// A canonical prefix code: code lengths per symbol plus the canonical code values (written
/// MSB-first, so the bit writer gets them bit-reversed).
#[derive(Clone)]
struct Huff {
    lens: Vec<u8>,
    codes: Vec<u16>,
}

/// Huffman code lengths for `freqs` (0 for unused symbols), built deterministically.
fn huffman_lengths(freqs: &[u32]) -> Vec<u8> {
    let n = freqs.len();
    let mut parent = vec![usize::MAX; 2 * n + 1];
    let mut weight = vec![0u64; 2 * n + 1];
    let mut active: Vec<usize> = (0..n).filter(|&i| freqs[i] > 0).collect();
    for &i in &active {
        weight[i] = freqs[i] as u64;
    }
    let mut next = n;
    while active.len() > 1 {
        // Two smallest (weight, id) pairs.
        let mut a = 0usize;
        for k in 1..active.len() {
            if (weight[active[k]], active[k]) < (weight[active[a]], active[a]) {
                a = k;
            }
        }
        let na = active.swap_remove(a);
        let mut b = 0usize;
        for k in 1..active.len() {
            if (weight[active[k]], active[k]) < (weight[active[b]], active[b]) {
                b = k;
            }
        }
        let nb = active.swap_remove(b);
        let id = next;
        next += 1;
        weight[id] = weight[na] + weight[nb];
        parent[na] = id;
        parent[nb] = id;
        active.push(id);
    }
    let mut lens = vec![0u8; n];
    for (i, lens_i) in lens.iter_mut().enumerate() {
        if freqs[i] == 0 {
            continue;
        }
        let mut d = 0u32;
        let mut x = i;
        while parent[x] != usize::MAX {
            x = parent[x];
            d += 1;
        }
        *lens_i = d.min(255) as u8;
    }
    lens
}

/// Canonical codes for a complete tree given by its code lengths (sorted by length, then
/// symbol).
fn canonical_codes(lens: &[u8]) -> Vec<u16> {
    let max_len = lens.iter().copied().max().unwrap_or(0) as usize;
    let mut count = vec![0u32; max_len + 1];
    for &l in lens {
        if l > 0 {
            count[l as usize] += 1;
        }
    }
    let mut next_code = vec![0u32; max_len + 1];
    let mut code = 0u32;
    for bits in 1..=max_len {
        code = (code + count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut codes = vec![0u16; lens.len()];
    for (sym, &l) in lens.iter().enumerate() {
        if l > 0 {
            let c = next_code[l as usize];
            next_code[l as usize] += 1;
            codes[sym] = c as u16;
        }
    }
    codes
}

/// Build a complete prefix code from symbol frequencies. At least two symbols must be used
/// (callers add a dummy symbol with frequency 1 so a one-symbol tree is still a complete tree).
/// Code lengths are limited to `limit` bits by halving the frequencies until they fit.
fn build_huff(mut freqs: Vec<u32>, limit: u8) -> Huff {
    let used = freqs.iter().filter(|&&f| f > 0).count();
    debug_assert!(used >= 2, "a prefix code needs two used symbols");
    let _ = used;
    for _ in 0..64 {
        let lens = huffman_lengths(&freqs);
        if lens
            .iter()
            .zip(freqs.iter())
            .all(|(&l, &f)| f == 0 || l <= limit)
        {
            let codes = canonical_codes(&lens);
            return Huff { lens, codes };
        }
        for f in freqs.iter_mut() {
            if *f > 0 {
                *f = f.div_ceil(2);
            }
        }
    }
    // Equal frequencies give a balanced tree (depth <= ceil(log2(n))) for every alphabet here.
    let lens = huffman_lengths(&freqs);
    let codes = canonical_codes(&lens);
    Huff { lens, codes }
}

/// Reverse the low `len` bits of `code`.
fn reverse_bits(mut code: u32, len: u32) -> u32 {
    let mut r = 0u32;
    for _ in 0..len {
        r = (r << 1) | (code & 1);
        code >>= 1;
    }
    r
}

/// Write one symbol using a canonical prefix code (bit-reversed for the LSB-first writer).
fn emit(bw: &mut BitWriter, huff: &Huff, sym: usize) {
    let len = huff.lens[sym] as u32;
    debug_assert!(len > 0);
    let code = reverse_bits(huff.codes[sym] as u32, len);
    bw.put(code, len);
}

/// Write one prefix code definition (simple code for two 1-bit symbols, normal code
/// otherwise).
fn write_prefix_code(bw: &mut BitWriter, huff: &Huff) {
    let used: Vec<usize> = huff
        .lens
        .iter()
        .enumerate()
        .filter(|(_, &l)| l > 0)
        .map(|(i, _)| i)
        .collect();
    let simple =
        used.len() == 2 && used[1] <= 255 && huff.lens[used[0]] == 1 && huff.lens[used[1]] == 1;
    if simple {
        // Simple code length code: two symbols, both with code length 1.
        bw.put(1, 1); // simple
        bw.put(1, 1); // two symbols
        let first = used[0];
        let second = used[1];
        if first <= 1 {
            bw.put(0, 1); // first symbol uses 1 bit
            bw.put(first as u32, 1);
        } else {
            bw.put(1, 1); // first symbol uses 8 bits
            bw.put(first as u32, 8);
        }
        bw.put(second as u32, 8);
        return;
    }

    // Normal code length code: run-length code the code lengths of the whole alphabet.
    // Sequence entries: (code-length symbol, extra bits value, extra bit count).
    let mut syms: Vec<(usize, u32, u32)> = Vec::new();
    let n = huff.lens.len();
    let mut i = 0usize;
    while i < n {
        let l = huff.lens[i];
        if l == 0 {
            let mut j = i;
            while j < n && huff.lens[j] == 0 {
                j += 1;
            }
            let mut run = j - i;
            while run > 0 {
                if run >= 11 {
                    let take = run.min(138);
                    syms.push((18, (take - 11) as u32, 7));
                    run -= take;
                } else if run >= 3 {
                    let take = run.min(10);
                    syms.push((17, (take - 3) as u32, 3));
                    run -= take;
                } else {
                    syms.push((0, 0, 0));
                    run -= 1;
                }
            }
            i = j;
        } else {
            syms.push((l as usize, 0, 0));
            i += 1;
        }
    }
    let mut cl_freqs = vec![0u32; 19];
    for &(s, _, _) in &syms {
        cl_freqs[s] += 1;
    }
    let used_cl = cl_freqs.iter().filter(|&&f| f > 0).count();
    if used_cl < 2 {
        // Add a dummy code-length symbol so the code-length code is a complete tree.
        if let Some(slot) = cl_freqs.iter_mut().find(|f| **f == 0) {
            *slot = 1;
        }
    }
    let cl = build_huff(cl_freqs, 7);
    const ORDER: [usize; 19] = [
        17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    ];
    bw.put(0, 1); // normal code length code
    bw.put(15, 4); // num_code_lengths = 4 + 15 = 19
    for &s in &ORDER {
        bw.put(cl.lens[s] as u32, 3);
    }
    // Use the whole alphabet (no max_symbol shortening).
    bw.put(0, 1);
    for &(s, extra, extra_bits) in &syms {
        emit(bw, &cl, s);
        if extra_bits > 0 {
            bw.put(extra, extra_bits);
        }
    }
}

/// Build a frequency table over one channel of an RGBA frame and a complete Huffman code.
fn channel_code(frame: &[u8], channel: usize, alphabet: usize) -> Huff {
    let mut freqs = vec![0u32; alphabet];
    for px in frame.as_chunks::<4>().0 {
        freqs[px[channel] as usize] += 1;
    }
    let used = freqs.iter().filter(|&&f| f > 0).count();
    if used < 2 {
        // Add one unused symbol with the smallest possible frequency so the tree is complete.
        if let Some(slot) = freqs.iter_mut().find(|f| **f == 0) {
            *slot = 1;
        }
    }
    build_huff(freqs, 15)
}

/// Encode one RGBA8 frame as a VP8L lossless bitstream (literals only).
fn encode_vp8l(width: u32, height: u32, frame: &[u8], alpha_used: bool) -> Vec<u8> {
    // Prefix code alphabets: green + length (256 + 24), red, blue, alpha, distance (40).
    let green = channel_code(frame, 1, 280);
    let red = channel_code(frame, 0, 256);
    let blue = channel_code(frame, 2, 256);
    let alpha = channel_code(frame, 3, 256);
    // No backward references: the distance tree only needs two dummy symbols.
    let mut dist_freqs = vec![0u32; 40];
    dist_freqs[0] = 1;
    dist_freqs[1] = 1;
    let dist = build_huff(dist_freqs, 15);

    let pixels = width as usize * height as usize;
    let mut bw = BitWriter::new(pixels * 2 + 256);
    bw.put(0x2F, 8); // VP8L signature
    bw.put(width - 1, 14);
    bw.put(height - 1, 14);
    bw.put(if alpha_used { 1 } else { 0 }, 1);
    bw.put(0, 3); // version 0
    bw.put(0, 1); // no transforms
    bw.put(0, 1); // no colour cache
    bw.put(0, 1); // single prefix code group (no meta prefix codes)
    write_prefix_code(&mut bw, &green);
    write_prefix_code(&mut bw, &red);
    write_prefix_code(&mut bw, &blue);
    write_prefix_code(&mut bw, &alpha);
    write_prefix_code(&mut bw, &dist);
    for px in frame.as_chunks::<4>().0 {
        emit(&mut bw, &green, px[1] as usize);
        emit(&mut bw, &red, px[0] as usize);
        emit(&mut bw, &blue, px[2] as usize);
        emit(&mut bw, &alpha, px[3] as usize);
    }
    bw.finish()
}

fn u24(v: u32) -> [u8; 3] {
    [
        (v & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        ((v >> 16) & 0xFF) as u8,
    ]
}

fn push_chunk(out: &mut Vec<u8>, fourcc: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(fourcc);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

/// Encode RGBA8 frames as an animated, looping WebP file of lossless VP8L frames.
/// `delay_ms` is the per-frame duration in milliseconds (24 fps = 42, 12 fps = 83) and
/// `loop_count` is the loop count (0 = loop forever).
pub fn encode_webp_anim(
    width: u32,
    height: u32,
    frames: &[Vec<u8>],
    delay_ms: u32,
    loop_count: u16,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > 16383 || height > 16383 {
        return Err(format!(
            "WebP dimensions {width} x {height} are outside 1..=16383"
        ));
    }
    if frames.is_empty() {
        return Err("a WebP animation needs at least one frame".to_owned());
    }
    if frames.len() > 720 {
        return Err(format!(
            "WebP animation has {} frames (at most 720)",
            frames.len()
        ));
    }
    if delay_ms > 0xFF_FFFF {
        return Err(format!(
            "WebP frame delay {delay_ms} ms does not fit in 24 bits"
        ));
    }
    let want = width as usize * height as usize * 4;
    for (i, f) in frames.iter().enumerate() {
        if f.len() != want {
            return Err(format!(
                "WebP frame {i} has {} bytes, expected {want} (RGBA {width} x {height})",
                f.len()
            ));
        }
    }
    let has_alpha = frames
        .iter()
        .any(|f| f.as_chunks::<4>().0.iter().any(|px| px[3] < 255));

    let mut body: Vec<u8> = Vec::new();
    // VP8X: animation flag 0x02, alpha flag 0x10, reserved 0, canvas size - 1.
    let mut vp8x = [0u8; 10];
    vp8x[0] = 0x02 | if has_alpha { 0x10 } else { 0 };
    vp8x[4..7].copy_from_slice(&u24(width - 1));
    vp8x[7..10].copy_from_slice(&u24(height - 1));
    push_chunk(&mut body, b"VP8X", &vp8x);
    // ANIM: background colour (blue, green, red, alpha) and loop count.
    let mut anim = [0u8; 6];
    anim[4..6].copy_from_slice(&loop_count.to_le_bytes());
    push_chunk(&mut body, b"ANIM", &anim);
    for frame in frames {
        let vp8l = encode_vp8l(width, height, frame, has_alpha);
        let mut payload = Vec::with_capacity(16 + 8 + vp8l.len() + 1);
        payload.extend_from_slice(&u24(0)); // frame X
        payload.extend_from_slice(&u24(0)); // frame Y
        payload.extend_from_slice(&u24(width - 1));
        payload.extend_from_slice(&u24(height - 1));
        payload.extend_from_slice(&u24(delay_ms));
        payload.push(0x02); // do not blend, no disposal
        payload.extend_from_slice(b"VP8L");
        payload.extend_from_slice(&(vp8l.len() as u32).to_le_bytes());
        payload.extend_from_slice(&vp8l);
        if vp8l.len() % 2 == 1 {
            payload.push(0);
        }
        push_chunk(&mut body, b"ANMF", &payload);
    }
    let mut out = Vec::with_capacity(12 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&body);
    Ok(out)
}
