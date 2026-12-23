//! Pure-Rust animated WebP encoder for turntable exports: RGBA8 frames in, a looping
//! animated WebP file out. Every frame is an independent lossless VP8L image inside a RIFF
//! container (VP8X, ANIM, one ANMF per frame). No external dependency, deterministic for the
//! same frames.
//!
//! v1.9.0 encoder work: the VP8L bitstream now uses the real lossless features from RFC 9649:
//! the **subtract-green transform**, the **predictor transform** (a single prediction mode per
//! frame, chosen from modes 1, 2, 4, 6, 7, 8, 11, 12 and 13 by residual entropy), a **colour
//! cache** (256 entries, 8 bits), **LZ77 backward
//! references** with a hash-chain match finder (length prefix codes 0 to 23, 1 to 4096 pixels;
//! distances encoded as the linear distance plus 120, which the decoder maps back to the same
//! scan-line distance), and complete canonical Huffman prefix codes for the green+length+cache,
//! red, blue, alpha and distance alphabets. Single-symbol prefix codes are written as simple
//! codes and consume no bits. There are no meta prefix codes (one prefix code group per frame).
//!
//! The container layout follows the WebP container specification: the VP8X chunk carries the
//! animation and alpha flags and the canvas size, ANIM carries the loop count, and each ANMF
//! chunk carries the frame rectangle, duration in milliseconds and a VP8L sub-chunk. Every
//! RIFF chunk is padded to an even byte count.

/// Number of colour cache entries: `1 << CACHE_BITS`.
const CACHE_BITS: u32 = 8;
const CACHE_SIZE: usize = 1 << CACHE_BITS;
/// Green alphabet: 256 literals, 24 length prefix codes, `CACHE_SIZE` cache codes.
const GREEN_ALPHABET: usize = 256 + 24 + CACHE_SIZE;
const MAX_COPY_LEN: usize = 4096;
/// Largest linear distance that still fits the 24-bit distance value limit (2^20 - 1 - 120).
const MAX_COPY_DIST: usize = (1 << 20) - 1 - 120;
const MIN_MATCH: usize = 4;
const MAX_CHAIN: usize = 64;
const HASH_BITS: usize = 16;
const HASH_SIZE: usize = 1 << HASH_BITS;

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
/// MSB-first, so the bit writer gets them bit-reversed). A single-symbol tree has `single`
/// set and consumes no bits per symbol.
#[derive(Clone)]
struct Huff {
    lens: Vec<u8>,
    codes: Vec<u16>,
    single: bool,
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

/// Build a complete prefix code from symbol frequencies. Zero used symbols picks symbol 0; one
/// used symbol makes a single-symbol tree (no bits per symbol). Code lengths are limited to
/// `limit` bits by halving the frequencies until they fit.
fn build_huff(mut freqs: Vec<u32>, limit: u8) -> Huff {
    let mut used = freqs.iter().filter(|&&f| f > 0).count();
    if used == 0 {
        freqs[0] = 1;
        used = 1;
    }
    if used == 1 {
        let sym = freqs
            .iter()
            .position(|&f| f > 0)
            .expect("one used symbol exists");
        let mut lens = vec![0u8; freqs.len()];
        lens[sym] = 1;
        return Huff {
            lens,
            codes: vec![0u16; freqs.len()],
            single: true,
        };
    }
    for _ in 0..64 {
        let lens = huffman_lengths(&freqs);
        if lens
            .iter()
            .zip(freqs.iter())
            .all(|(&l, &f)| f == 0 || l <= limit)
        {
            let codes = canonical_codes(&lens);
            return Huff {
                lens,
                codes,
                single: false,
            };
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
    Huff {
        lens,
        codes,
        single: false,
    }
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
/// A single-symbol tree consumes no bits.
fn emit(bw: &mut BitWriter, huff: &Huff, sym: usize) {
    if huff.single {
        return;
    }
    let len = huff.lens[sym] as u32;
    debug_assert!(len > 0);
    let code = reverse_bits(huff.codes[sym] as u32, len);
    bw.put(code, len);
}

/// Write one prefix code definition (simple code for one or two symbols with code length 1,
/// normal code otherwise).
fn write_prefix_code(bw: &mut BitWriter, huff: &Huff) {
    let used: Vec<usize> = huff
        .lens
        .iter()
        .enumerate()
        .filter(|(_, &l)| l > 0)
        .map(|(i, _)| i)
        .collect();
    let simple_two =
        used.len() == 2 && used[1] <= 255 && huff.lens[used[0]] == 1 && huff.lens[used[1]] == 1;
    let simple_one = huff.single && used.len() == 1 && used[0] <= 255;
    if simple_one || simple_two {
        // Simple code length code: one or two symbols, each with code length 1.
        bw.put(1, 1); // simple
        if simple_one {
            bw.put(0, 1); // one symbol
            let first = used[0];
            if first <= 1 {
                bw.put(0, 1); // first symbol uses 1 bit
                bw.put(first as u32, 1);
            } else {
                bw.put(1, 1); // first symbol uses 8 bits
                bw.put(first as u32, 8);
            }
            return;
        }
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

/// Encode a value with the VP8L length/distance prefix code (RFC 9649 section 3.6.2.2).
/// Returns `(prefix_code, extra_bit_count, extra_bits_value)`.
fn prefix_encode(value: u32) -> (u32, u32, u32) {
    debug_assert!(value >= 1);
    if value <= 4 {
        return (value - 1, 0, 0);
    }
    let v = value - 1;
    let mut eb = 1u32;
    loop {
        let hi = 4u32 << eb;
        if v < hi {
            let lo = 2u32 << eb;
            let mid = 3u32 << eb;
            if v < mid {
                return (2 * eb + 2, eb, v - lo);
            }
            return (2 * eb + 3, eb, v - mid);
        }
        eb += 1;
    }
}

/// Colour cache index of an ARGB pixel: `(0x1e35a7bd * argb) >> (32 - bits)`.
fn cache_index(argb: u32) -> usize {
    (0x1e35a7bd_u32.wrapping_mul(argb) >> (32 - CACHE_BITS)) as usize
}

/// One raw tokenization decision over the transformed pixel stream.
enum Op {
    Pixel,
    Copy { len: usize, dist: usize },
}

/// A final entropy token with its symbol information.
enum Token {
    Lit { g: u8, r: u8, b: u8, a: u8 },
    Cache { idx: usize },
    Copy { len: usize, dist: usize },
}

/// Hash of four consecutive pixels for the LZ77 match finder.
fn match_hash(pixels: &[u32], i: usize) -> usize {
    let h = pixels[i].wrapping_mul(0x9E37_79B1)
        ^ pixels[i + 1].rotate_left(13).wrapping_mul(0x85EB_CA6B)
        ^ pixels[i + 2].rotate_left(7).wrapping_mul(0xC2B2_AE35)
        ^ pixels[i + 3].wrapping_mul(0x27D4_EB2F);
    (h >> (32 - HASH_BITS)) as usize
}

/// Longest match for position `i`: `(length, distance)`; `(0, 0)` when none is at least
/// `MIN_MATCH` pixels long.
fn best_match_at(
    pixels: &[u32],
    i: usize,
    head: &[u32],
    prev: &[u32],
    chain_limit: usize,
) -> (usize, usize) {
    let n = pixels.len();
    if i + MIN_MATCH > n {
        return (0, 0);
    }
    let h = match_hash(pixels, i);
    let mut cand = head[h];
    let mut best_len = 0usize;
    let mut best_dist = 0usize;
    let mut chain = 0usize;
    let limit = MAX_COPY_LEN.min(n - i);
    while cand != u32::MAX && chain < chain_limit {
        let j = cand as usize;
        let dist = i - j;
        if dist > MAX_COPY_DIST {
            break;
        }
        if pixels[j] == pixels[i]
            && pixels[j + best_len.min(limit - 1)] == pixels[i + best_len.min(limit - 1)]
        {
            let mut l = 0usize;
            while l < limit && pixels[j + l] == pixels[i + l] {
                l += 1;
            }
            if l > best_len {
                best_len = l;
                best_dist = dist;
                if l == limit {
                    break;
                }
            }
        }
        cand = prev[j];
        chain += 1;
    }
    (best_len, best_dist)
}

/// Tokenize the pixel stream with a hash-chain LZ77 match finder and one-step lazy matching.
fn tokenize_ops(pixels: &[u32]) -> Vec<Op> {
    let n = pixels.len();
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; n];
    let mut ops = Vec::with_capacity(n / 2 + 1);
    let mut i = 0usize;
    let insert = |pos: usize, head: &mut Vec<u32>, prev: &mut Vec<u32>| {
        if pos + 3 < n {
            let h = match_hash(pixels, pos);
            prev[pos] = head[h];
            head[h] = pos as u32;
        }
    };
    while i < n {
        let (best_len, best_dist) = best_match_at(pixels, i, &head, &prev, MAX_CHAIN);
        insert(i, &mut head, &mut prev);
        if best_len >= MIN_MATCH {
            // Lazy step: when the next position has a clearly longer match, emit this pixel
            // as a literal and take the longer copy on the next iteration.
            let (next_len, _) = best_match_at(pixels, i + 1, &head, &prev, MAX_CHAIN / 2);
            if next_len > best_len + 1 {
                ops.push(Op::Pixel);
                i += 1;
                continue;
            }
            ops.push(Op::Copy {
                len: best_len,
                dist: best_dist,
            });
            for k in 1..best_len {
                insert(i + k, &mut head, &mut prev);
            }
            i += best_len;
        } else {
            ops.push(Op::Pixel);
            i += 1;
        }
    }
    ops
}

/// Per-channel average of two ARGB pixels: `(a + b) / 2` for each of the four channels.
fn avg2(a: u32, b: u32) -> u32 {
    let mut out = 0u32;
    for shift in [0u32, 8, 16, 24] {
        let ca = (a >> shift) & 0xFF;
        let cb = (b >> shift) & 0xFF;
        out |= ((ca + cb) / 2) << shift;
    }
    out
}

/// Per-channel clamp to 0..=255 of `a + b - c` (predictor mode 12).
fn clamp_add_sub_full(a: u32, b: u32, c: u32) -> u32 {
    let mut out = 0u32;
    for shift in [0u32, 8, 16, 24] {
        let ca = ((a >> shift) & 0xFF) as i32;
        let cb = ((b >> shift) & 0xFF) as i32;
        let cc = ((c >> shift) & 0xFF) as i32;
        let v = (ca + cb - cc).clamp(0, 255) as u32;
        out |= v << shift;
    }
    out
}

/// Per-channel clamp of `ave + (ave - tl) / 2` where `ave = (l + t) / 2` (predictor mode 13).
fn clamp_add_sub_half(l: u32, t: u32, tl: u32) -> u32 {
    let ave = avg2(l, t);
    let mut out = 0u32;
    for shift in [0u32, 8, 16, 24] {
        let ca = ((ave >> shift) & 0xFF) as i32;
        let cb = ((tl >> shift) & 0xFF) as i32;
        let v = (ca + (ca - cb) / 2).clamp(0, 255) as u32;
        out |= v << shift;
    }
    out
}

/// Select predictor (mode 11): L or T, whichever is closer to the gradient estimate L + T - TL.
fn select_pred(l: u32, t: u32, tl: u32) -> u32 {
    let mut p_l = 0i32;
    let mut p_t = 0i32;
    for shift in [0u32, 8, 16, 24] {
        let cl = ((l >> shift) & 0xFF) as i32;
        let ct = ((t >> shift) & 0xFF) as i32;
        let ctl = ((tl >> shift) & 0xFF) as i32;
        let p = cl + ct - ctl;
        p_l += (p - cl).abs();
        p_t += (p - ct).abs();
    }
    if p_l < p_t {
        l
    } else {
        t
    }
}

/// Predicted ARGB value of pixel `(x, y)` for one predictor mode, using already known pixels
/// (left `l`, top `t`, top-left `tl`) and the border rules of RFC 9649 section 3.5.1.
fn predict(mode: u8, x: usize, y: usize, l: u32, t: u32, tl: u32) -> u32 {
    if x == 0 && y == 0 {
        return 0xFF00_0000;
    }
    if y == 0 {
        return l;
    }
    if x == 0 {
        return t;
    }
    match mode {
        1 => l,
        2 => t,
        4 => tl,
        6 => avg2(l, tl),
        7 => avg2(l, t),
        8 => avg2(tl, t),
        11 => select_pred(l, t, tl),
        12 => clamp_add_sub_full(l, t, tl),
        13 => clamp_add_sub_half(l, t, tl),
        _ => t,
    }
}

/// Apply the forward predictor transform with one mode to an ARGB image: residual =
/// actual - prediction per channel (mod 256).
fn apply_predictor(pixels: &[u32], width: usize, height: usize, mode: u8) -> Vec<u32> {
    let mut out = vec![0u32; pixels.len()];
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let l = if x > 0 { pixels[i - 1] } else { 0 };
            let t = if y > 0 { pixels[i - width] } else { 0 };
            let tl = if x > 0 && y > 0 {
                pixels[i - width - 1]
            } else {
                0
            };
            let p = predict(mode, x, y, l, t, tl);
            let a = pixels[i];
            let mut r = 0u32;
            for shift in [0u32, 8, 16, 24] {
                let ca = (a >> shift) & 0xFF;
                let cp = (p >> shift) & 0xFF;
                r |= (ca.wrapping_sub(cp) & 0xFF) << shift;
            }
            out[i] = r;
        }
    }
    out
}

/// Order-0 entropy estimate (bits) of the four channels of an ARGB image, used only to choose
/// the predictor mode.
fn entropy_estimate(pixels: &[u32]) -> f64 {
    let n = pixels.len() as f64;
    if n == 0.0 {
        return 0.0;
    }
    let mut total = 0.0f64;
    for shift in [0u32, 8, 16, 24] {
        let mut hist = [0u32; 256];
        for p in pixels {
            hist[((p >> shift) & 0xFF) as usize] += 1;
        }
        for &c in &hist {
            if c > 0 {
                let p = c as f64 / n;
                total -= c as f64 * p.log2();
            }
        }
    }
    total
}

/// Pick the predictor mode with the lowest residual entropy; `None` when no mode beats the
/// plain subtract-green image by at least 8%.
fn choose_predictor_mode(pixels: &[u32], width: usize, height: usize) -> Option<u8> {
    let base = entropy_estimate(pixels);
    let mut best: Option<(u8, f64)> = None;
    for mode in [1u8, 2, 4, 6, 7, 8, 11, 12, 13] {
        let res = apply_predictor(pixels, width, height, mode);
        let e = entropy_estimate(&res);
        if best.is_none_or(|(_, be)| e < be) {
            best = Some((mode, e));
        }
    }
    match best {
        Some((mode, e)) if e < base * 0.92 => Some(mode),
        _ => None,
    }
}

/// Write one single-colour entropy-coded image (the predictor image): no colour cache, one
/// prefix-code group with single-symbol codes, and no pixel bits. All pixels carry `argb`.
fn write_uniform_entropy_image(bw: &mut BitWriter, argb: u32) {
    // colour-cache-info: no cache.
    bw.put(0, 1);
    // Five prefix codes: green+length (no cache), red, blue, alpha, distance.
    let green = build_huff(vec![0u32; 280], 15);
    let mut r_freqs = vec![0u32; 256];
    let mut b_freqs = vec![0u32; 256];
    let mut a_freqs = vec![0u32; 256];
    let mut g_freqs = vec![0u32; 280];
    let _ = &mut r_freqs;
    let _ = &mut b_freqs;
    let _ = &mut a_freqs;
    let _ = &mut g_freqs;
    let _ = green;
    // Build the actual single-symbol codes from the pixel.
    let g = ((argb >> 8) & 0xFF) as usize;
    let r = ((argb >> 16) & 0xFF) as usize;
    let b = (argb & 0xFF) as usize;
    let a = ((argb >> 24) & 0xFF) as usize;
    let mut gf = vec![0u32; 280];
    let mut rf = vec![0u32; 256];
    let mut bf = vec![0u32; 256];
    let mut af = vec![0u32; 256];
    gf[g] = 1;
    rf[r] = 1;
    bf[b] = 1;
    af[a] = 1;
    let gh = build_huff(gf, 15);
    let rh = build_huff(rf, 15);
    let bh = build_huff(bf, 15);
    let ah = build_huff(af, 15);
    let dh = build_huff(vec![0u32; 40], 15);
    write_prefix_code(bw, &gh);
    write_prefix_code(bw, &rh);
    write_prefix_code(bw, &bh);
    write_prefix_code(bw, &ah);
    write_prefix_code(bw, &dh);
    // Every pixel is a literal whose four single-symbol codes consume no bits.
}

/// Transform RGBA8 pixels into ARGB `u32` values after the forward subtract-green transform.
fn transform_pixels(frame: &[u8]) -> Vec<u32> {
    let mut pixels = Vec::with_capacity(frame.len() / 4);
    for px in frame.as_chunks::<4>().0 {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        let r2 = r.wrapping_sub(g);
        let b2 = b.wrapping_sub(g);
        pixels.push(((a as u32) << 24) | ((r2 as u32) << 16) | ((g as u32) << 8) | b2 as u32);
    }
    pixels
}

/// Encode one RGBA8 frame as a VP8L lossless bitstream using LZ77, a colour cache, the
/// subtract-green transform and one prefix-code group.
fn encode_vp8l(width: u32, height: u32, frame: &[u8], alpha_used: bool) -> Vec<u8> {
    let base_pixels = transform_pixels(frame);
    let pred_mode = choose_predictor_mode(&base_pixels, width as usize, height as usize);
    let pixels = match pred_mode {
        Some(mode) => apply_predictor(&base_pixels, width as usize, height as usize, mode),
        None => base_pixels,
    };
    let ops = tokenize_ops(&pixels);

    // Simulate the decoder's colour cache to pick literal against cache tokens.
    let mut cache = vec![0u32; CACHE_SIZE];
    let mut tokens: Vec<Token> = Vec::with_capacity(ops.len());
    let mut pos = 0usize;
    for op in ops {
        match op {
            Op::Pixel => {
                let c = pixels[pos];
                let idx = cache_index(c);
                if cache[idx] == c {
                    tokens.push(Token::Cache { idx });
                } else {
                    tokens.push(Token::Lit {
                        g: ((c >> 8) & 0xFF) as u8,
                        r: ((c >> 16) & 0xFF) as u8,
                        b: (c & 0xFF) as u8,
                        a: ((c >> 24) & 0xFF) as u8,
                    });
                }
                cache[idx] = c;
                pos += 1;
            }
            Op::Copy { len, dist } => {
                tokens.push(Token::Copy { len, dist });
                for k in 0..len {
                    let c = pixels[pos + k];
                    cache[cache_index(c)] = c;
                }
                pos += len;
            }
        }
    }

    // Symbol frequencies for the five prefix codes.
    let mut g_freqs = vec![0u32; GREEN_ALPHABET];
    let mut r_freqs = vec![0u32; 256];
    let mut b_freqs = vec![0u32; 256];
    let mut a_freqs = vec![0u32; 256];
    let mut d_freqs = vec![0u32; 40];
    for t in &tokens {
        match t {
            Token::Lit { g, r, b, a } => {
                g_freqs[*g as usize] += 1;
                r_freqs[*r as usize] += 1;
                b_freqs[*b as usize] += 1;
                a_freqs[*a as usize] += 1;
            }
            Token::Cache { idx } => {
                g_freqs[280 + *idx] += 1;
            }
            Token::Copy { len, dist } => {
                let (lp, _, _) = prefix_encode(*len as u32);
                g_freqs[256 + lp as usize] += 1;
                let (dp, _, _) = prefix_encode((*dist as u32) + 120);
                d_freqs[dp as usize] += 1;
            }
        }
    }
    let green = build_huff(g_freqs, 15);
    let red = build_huff(r_freqs, 15);
    let blue = build_huff(b_freqs, 15);
    let alpha = build_huff(a_freqs, 15);
    let dist = build_huff(d_freqs, 15);

    let mut bw = BitWriter::new(pixels.len() + 512);
    bw.put(0x2F, 8); // VP8L signature
    bw.put(width - 1, 14);
    bw.put(height - 1, 14);
    bw.put(if alpha_used { 1 } else { 0 }, 1);
    bw.put(0, 3); // version 0
    bw.put(1, 1); // transform present
    bw.put(2, 2); // SUBTRACT_GREEN_TRANSFORM
    if let Some(mode) = pred_mode {
        // Predictor transform with 16 x 16 pixel blocks (size_bits = 4), all blocks using the
        // chosen mode, stored as a uniform subresolution image.
        bw.put(1, 1); // transform present
        bw.put(0, 2); // PREDICTOR_TRANSFORM
        bw.put(4 - 2, 3); // size_bits = ReadBits(3) + 2 = 4
        write_uniform_entropy_image(&mut bw, ((mode as u32) << 8) | 0xFF00_0000);
    }
    bw.put(0, 1); // end of transforms
    bw.put(1, 1); // colour cache used
    bw.put(CACHE_BITS, 4);
    bw.put(0, 1); // single prefix code group (no meta prefix codes)
    write_prefix_code(&mut bw, &green);
    write_prefix_code(&mut bw, &red);
    write_prefix_code(&mut bw, &blue);
    write_prefix_code(&mut bw, &alpha);
    write_prefix_code(&mut bw, &dist);

    for t in &tokens {
        match t {
            Token::Lit { g, r, b, a } => {
                emit(&mut bw, &green, *g as usize);
                emit(&mut bw, &red, *r as usize);
                emit(&mut bw, &blue, *b as usize);
                emit(&mut bw, &alpha, *a as usize);
            }
            Token::Cache { idx } => {
                emit(&mut bw, &green, 280 + *idx);
            }
            Token::Copy { len, dist: d } => {
                let (lp, leb, lextra) = prefix_encode(*len as u32);
                emit(&mut bw, &green, 256 + lp as usize);
                if leb > 0 {
                    bw.put(lextra, leb);
                }
                let dval = (*d as u32) + 120;
                let (dp, deb, dextra) = prefix_encode(dval);
                emit(&mut bw, &dist, dp as usize);
                if deb > 0 {
                    bw.put(dextra, deb);
                }
            }
        }
    }
    bw.finish()
}

/// Quality range accepted by the lossy WebP path (presets and the quality slider).
pub const WEBP_QUALITY_MIN: u8 = 50;
/// Upper end of the lossy WebP quality range.
pub const WEBP_QUALITY_MAX: u8 = 95;

/// Named lossy WebP quality presets (v1.10.0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebpPreset {
    /// Small files: quality 50.
    Small,
    /// Balanced web export: quality 75.
    Web,
    /// Higher quality: quality 90.
    Quality,
}

impl WebpPreset {
    /// VP8 quality value of the preset (50, 75 or 90).
    pub fn quality(self) -> u8 {
        match self {
            WebpPreset::Small => 50,
            WebpPreset::Web => 75,
            WebpPreset::Quality => 90,
        }
    }

    /// Lower-case preset name (`small`, `web`, `quality`).
    pub fn name(self) -> &'static str {
        match self {
            WebpPreset::Small => "small",
            WebpPreset::Web => "web",
            WebpPreset::Quality => "quality",
        }
    }
}

/// Parse a preset name (`small`, `web` or `quality`, case-insensitive).
pub fn webp_preset(name: &str) -> Option<WebpPreset> {
    match name.trim().to_ascii_lowercase().as_str() {
        "small" => Some(WebpPreset::Small),
        "web" => Some(WebpPreset::Web),
        "quality" => Some(WebpPreset::Quality),
        _ => None,
    }
}

/// Encode an animated lossy WebP (v1.10.0): every frame is an independent VP8 keyframe
/// (intra-only, quality 0..=100, the export range is 50..=95) inside a RIFF container with
/// `VP8X` (animation flag), `ANIM` and one `ANMF` per frame. `frames` are RGB8
/// (`width * height * 3` bytes each). The lossless `encode_webp_anim` stays the default
/// export path; this function is the optional lossy path.
pub fn encode_webp_anim_lossy(
    width: u32,
    height: u32,
    frames: &[Vec<u8>],
    delay_ms: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("WebP animation needs at least one frame".to_owned());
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
    if width == 0 || height == 0 {
        return Err("WebP frame dimensions must be positive".to_owned());
    }
    let want = width as usize * height as usize * 3;
    for (i, f) in frames.iter().enumerate() {
        if f.len() != want {
            return Err(format!(
                "WebP frame {i} has {} bytes, expected {want} (RGB {width} x {height})",
                f.len()
            ));
        }
    }
    let quality = quality.clamp(0, 100);
    let mut body: Vec<u8> = Vec::new();
    // VP8X: animation flag 0x02, no alpha, reserved 0, canvas size - 1.
    let mut vp8x = [0u8; 10];
    vp8x[0] = 0x02;
    vp8x[4..7].copy_from_slice(&u24(width - 1));
    vp8x[7..10].copy_from_slice(&u24(height - 1));
    push_chunk(&mut body, b"VP8X", &vp8x);
    // ANIM: background colour and loop count 0 (loop forever).
    let mut anim = [0u8; 6];
    anim[4..6].copy_from_slice(&0u16.to_le_bytes());
    push_chunk(&mut body, b"ANIM", &anim);
    for frame in frames {
        let vp8 = crate::vp8::encode_vp8_keyframe(width, height, frame, quality)?;
        let mut payload = Vec::with_capacity(16 + 8 + vp8.len() + 1);
        payload.extend_from_slice(&u24(0)); // frame X
        payload.extend_from_slice(&u24(0)); // frame Y
        payload.extend_from_slice(&u24(width - 1));
        payload.extend_from_slice(&u24(height - 1));
        payload.extend_from_slice(&u24(delay_ms));
        payload.push(0x02); // do not blend, no disposal
        payload.extend_from_slice(b"VP8 ");
        payload.extend_from_slice(&(vp8.len() as u32).to_le_bytes());
        payload.extend_from_slice(&vp8);
        if vp8.len() % 2 == 1 {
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
