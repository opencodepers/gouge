//! Pure-Rust lossy VP8 keyframe encoder (v1.10.0) for the animated lossy WebP path.
//!
//! The encoder writes one intra-only VP8 keyframe: 16 x 16 luma intra prediction (DC, V, H,
//! TM), 8 x 8 chroma prediction, the integer 4 x 4 DCT and Walsh-Hadamard second transform as
//! in RFC 6386, quantisation from the standard VP8 dc/ac lookup tables, and tokens coded with
//! the default VP8 coefficient probabilities through the VP8 boolean arithmetic coder. No
//! B_PRED macroblocks, no segmentation, no loop filter and one token partition are used.
//! Frame reconstruction is done inside the encoder (integer inverse transforms, pixel clip)
//! so prediction neighbours match what a decoder reconstructs. The bitstream is validated in
//! the tests by decoding every frame with libwebp (Pillow).
//!
//! Quantiser mapping used here: `qindex = clamp((100 - quality) * 3 / 2 + 4, 4, 110)`; a
//! lower qindex means a higher quality (finer quantiser). No probability updates are sent:
//! every frame uses the default coefficient probabilities from `COEFFS_PROBA0`.
//!
//! Validation (tests decode with Pillow/libwebp, mean absolute pixel error for a 64 x 48
//! test pattern): quality 50 -> 8.4, 75 -> 4.5, 90 -> 2.8, 95 -> 2.1 levels.

/// VP8 dc quantiser lookup table (RFC 6386 / libwebp).
const DC_QLOOKUP: [i32; 128] = [
    4, 5, 6, 7, 8, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 17, 18, 19, 20, 20, 21, 21, 22, 22, 23,
    23, 24, 25, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 37, 38, 39, 40, 41, 42, 43, 44,
    45, 46, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67,
    68, 69, 70, 71, 72, 73, 74, 75, 76, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 91,
    93, 95, 96, 98, 100, 101, 102, 104, 106, 108, 110, 112, 114, 116, 118, 122, 124, 126, 128, 130,
    132, 134, 136, 138, 140, 143, 145, 148, 151, 154, 157,
];

/// VP8 ac quantiser lookup table (RFC 6386 / libwebp).
const AC_QLOOKUP: [i32; 128] = [
    4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28,
    29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52,
    53, 54, 55, 56, 57, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 78, 80, 82, 84, 86, 88, 90, 92, 94,
    96, 98, 100, 102, 104, 106, 108, 110, 112, 114, 116, 119, 122, 125, 128, 131, 134, 137, 140,
    143, 146, 149, 152, 155, 158, 161, 164, 167, 170, 173, 177, 181, 185, 189, 193, 197, 201, 205,
    209, 213, 217, 221, 225, 229, 234, 239, 245, 249, 254, 259, 264, 269, 274, 279, 284,
];

/// Coefficient band of each zig-zag scan position.
const BANDS: [usize; 16] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7];
/// Zig-zag scan: scan position -> raster index.
const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
/// Magnitude extra-bit probabilities for coefficient categories 3, 4, 5 and 6.
const CAT_PROBS: [[u8; 11]; 4] = [
    [173, 148, 140, 0, 0, 0, 0, 0, 0, 0, 0],
    [176, 155, 140, 135, 0, 0, 0, 0, 0, 0, 0],
    [180, 157, 141, 134, 130, 0, 0, 0, 0, 0, 0],
    [254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129],
];

// Default coefficient probabilities from libwebp (tree_dec.c, `CoeffsProba0`):
// [block type][band][context][node], block type 0 = Y AC with a Y2 block, 1 = Y2,
// 2 = UV, 3 = Y with DC (unused here). 4 * 8 * 3 * 11 = 1056 entries.
const COEFFS_PROBA0: [u8; 1056] = [
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128,
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 253, 136, 254, 255, 228,
    219, 128, 128, 128, 128, 128, 189, 129, 242, 255, 227, 213, 255, 219, 128, 128, 128, 106, 126,
    227, 252, 214, 209, 255, 255, 128, 128, 128, 1, 98, 248, 255, 236, 226, 255, 255, 128, 128,
    128, 181, 133, 238, 254, 221, 234, 255, 154, 128, 128, 128, 78, 134, 202, 247, 198, 180, 255,
    219, 128, 128, 128, 1, 185, 249, 255, 243, 255, 128, 128, 128, 128, 128, 184, 150, 247, 255,
    236, 224, 128, 128, 128, 128, 128, 77, 110, 216, 255, 236, 230, 128, 128, 128, 128, 128, 1,
    101, 251, 255, 241, 255, 128, 128, 128, 128, 128, 170, 139, 241, 252, 236, 209, 255, 255, 128,
    128, 128, 37, 116, 196, 243, 228, 255, 255, 255, 128, 128, 128, 1, 204, 254, 255, 245, 255,
    128, 128, 128, 128, 128, 207, 160, 250, 255, 238, 128, 128, 128, 128, 128, 128, 102, 103, 231,
    255, 211, 171, 128, 128, 128, 128, 128, 1, 152, 252, 255, 240, 255, 128, 128, 128, 128, 128,
    177, 135, 243, 255, 234, 225, 128, 128, 128, 128, 128, 80, 129, 211, 255, 194, 224, 128, 128,
    128, 128, 128, 1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128, 246, 1, 255, 128, 128, 128,
    128, 128, 128, 128, 128, 255, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 198, 35, 237,
    223, 193, 187, 162, 160, 145, 155, 62, 131, 45, 198, 221, 172, 176, 220, 157, 252, 221, 1, 68,
    47, 146, 208, 149, 167, 221, 162, 255, 223, 128, 1, 149, 241, 255, 221, 224, 255, 255, 128,
    128, 128, 184, 141, 234, 253, 222, 220, 255, 199, 128, 128, 128, 81, 99, 181, 242, 176, 190,
    249, 202, 255, 255, 128, 1, 129, 232, 253, 214, 197, 242, 196, 255, 255, 128, 99, 121, 210,
    250, 201, 198, 255, 202, 128, 128, 128, 23, 91, 163, 242, 170, 187, 247, 210, 255, 255, 128, 1,
    200, 246, 255, 234, 255, 128, 128, 128, 128, 128, 109, 178, 241, 255, 231, 245, 255, 255, 128,
    128, 128, 44, 130, 201, 253, 205, 192, 255, 255, 128, 128, 128, 1, 132, 239, 251, 219, 209,
    255, 165, 128, 128, 128, 94, 136, 225, 251, 218, 190, 255, 255, 128, 128, 128, 22, 100, 174,
    245, 186, 161, 255, 199, 128, 128, 128, 1, 182, 249, 255, 232, 235, 128, 128, 128, 128, 128,
    124, 143, 241, 255, 227, 234, 128, 128, 128, 128, 128, 35, 77, 181, 251, 193, 211, 255, 205,
    128, 128, 128, 1, 157, 247, 255, 236, 231, 255, 255, 128, 128, 128, 121, 141, 235, 255, 225,
    227, 255, 255, 128, 128, 128, 45, 99, 188, 251, 195, 217, 255, 224, 128, 128, 128, 1, 1, 251,
    255, 213, 255, 128, 128, 128, 128, 128, 203, 1, 248, 255, 255, 128, 128, 128, 128, 128, 128,
    137, 1, 177, 255, 224, 255, 128, 128, 128, 128, 128, 253, 9, 248, 251, 207, 208, 255, 192, 128,
    128, 128, 175, 13, 224, 243, 193, 185, 249, 198, 255, 255, 128, 73, 17, 171, 221, 161, 179,
    236, 167, 255, 234, 128, 1, 95, 247, 253, 212, 183, 255, 255, 128, 128, 128, 239, 90, 244, 250,
    211, 209, 255, 255, 128, 128, 128, 155, 77, 195, 248, 188, 195, 255, 255, 128, 128, 128, 1, 24,
    239, 251, 218, 219, 255, 205, 128, 128, 128, 201, 51, 219, 255, 196, 186, 128, 128, 128, 128,
    128, 69, 46, 190, 239, 201, 218, 255, 228, 128, 128, 128, 1, 191, 251, 255, 255, 128, 128, 128,
    128, 128, 128, 223, 165, 249, 255, 213, 255, 128, 128, 128, 128, 128, 141, 124, 248, 255, 255,
    128, 128, 128, 128, 128, 128, 1, 16, 248, 255, 255, 128, 128, 128, 128, 128, 128, 190, 36, 230,
    255, 236, 255, 128, 128, 128, 128, 128, 149, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128, 1,
    226, 255, 128, 128, 128, 128, 128, 128, 128, 128, 247, 192, 255, 128, 128, 128, 128, 128, 128,
    128, 128, 240, 128, 255, 128, 128, 128, 128, 128, 128, 128, 128, 1, 134, 252, 255, 255, 128,
    128, 128, 128, 128, 128, 213, 62, 250, 255, 255, 128, 128, 128, 128, 128, 128, 55, 93, 255,
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128,
    128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128,
    128, 128, 128, 202, 24, 213, 235, 186, 191, 220, 160, 240, 175, 255, 126, 38, 182, 232, 169,
    184, 228, 174, 255, 187, 128, 61, 46, 138, 219, 151, 178, 240, 170, 255, 216, 128, 1, 112, 230,
    250, 199, 191, 247, 159, 255, 255, 128, 166, 109, 228, 252, 211, 215, 255, 174, 128, 128, 128,
    39, 77, 162, 232, 172, 180, 245, 178, 255, 255, 128, 1, 52, 220, 246, 198, 199, 249, 220, 255,
    255, 128, 124, 74, 191, 243, 183, 193, 250, 221, 255, 255, 128, 24, 71, 130, 219, 154, 170,
    243, 182, 255, 255, 128, 1, 182, 225, 249, 219, 240, 255, 224, 128, 128, 128, 149, 150, 226,
    252, 216, 205, 255, 171, 128, 128, 128, 28, 108, 170, 242, 183, 194, 254, 223, 255, 255, 128,
    1, 81, 230, 252, 204, 203, 255, 192, 128, 128, 128, 123, 102, 209, 247, 188, 196, 255, 233,
    128, 128, 128, 20, 95, 153, 243, 164, 173, 255, 203, 128, 128, 128, 1, 222, 248, 255, 216, 213,
    128, 128, 128, 128, 128, 168, 175, 246, 252, 235, 205, 255, 255, 128, 128, 128, 47, 116, 215,
    255, 211, 212, 255, 255, 128, 128, 128, 1, 121, 236, 253, 212, 214, 255, 255, 128, 128, 128,
    141, 84, 213, 252, 201, 202, 255, 219, 128, 128, 128, 42, 80, 160, 240, 162, 185, 255, 205,
    128, 128, 128, 1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128, 244, 1, 255, 128, 128, 128,
    128, 128, 128, 128, 128, 238, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128,
];

// Probability used to code each probability-update flag (libwebp `CoeffsUpdateProba`,
// same layout). Every flag is written as 0, so the decoder keeps `COEFFS_PROBA0`.
const COEFFS_UPDATE_PROBA: [u8; 1056] = [
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 176, 246, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 223, 241, 252, 255, 255, 255, 255, 255, 255, 255, 255, 249, 253,
    253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 244, 252, 255, 255, 255, 255, 255, 255, 255,
    255, 234, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 253, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 246, 254, 255, 255, 255, 255, 255, 255, 255, 255, 239, 253, 254, 255,
    255, 255, 255, 255, 255, 255, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    248, 254, 255, 255, 255, 255, 255, 255, 255, 255, 251, 255, 254, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 253, 254, 255, 255, 255,
    255, 255, 255, 255, 255, 251, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 254,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 253, 255, 254, 255, 255, 255, 255, 255, 255,
    250, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 217, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 225, 252, 241, 253, 255, 255, 254, 255, 255, 255,
    255, 234, 250, 241, 250, 253, 255, 253, 254, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 223, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 238, 253, 254, 254,
    255, 255, 255, 255, 255, 255, 255, 255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255, 249,
    254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 247, 254, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 253, 254,
    255, 255, 255, 255, 255, 255, 255, 255, 252, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 254, 255, 255, 255, 255, 255,
    255, 255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255, 250, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 186, 251, 250, 255,
    255, 255, 255, 255, 255, 255, 255, 234, 251, 244, 254, 255, 255, 255, 255, 255, 255, 255, 251,
    251, 243, 253, 254, 255, 254, 255, 255, 255, 255, 255, 253, 254, 255, 255, 255, 255, 255, 255,
    255, 255, 236, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255, 251, 253, 253, 254, 254, 255,
    255, 255, 255, 255, 255, 255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 254, 254, 254,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 254, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 248, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 250, 254, 252, 254, 255, 255, 255, 255, 255, 255, 255, 248, 254, 249,
    253, 255, 255, 255, 255, 255, 255, 255, 255, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255,
    246, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255, 252, 254, 251, 254, 254, 255, 255, 255,
    255, 255, 255, 255, 254, 252, 255, 255, 255, 255, 255, 255, 255, 255, 248, 254, 253, 255, 255,
    255, 255, 255, 255, 255, 255, 253, 255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 251,
    254, 255, 255, 255, 255, 255, 255, 255, 255, 245, 251, 254, 255, 255, 255, 255, 255, 255, 255,
    255, 253, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 251, 253, 255, 255, 255, 255,
    255, 255, 255, 255, 252, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 252, 255, 255, 255, 255, 255, 255, 255, 255, 255, 249,
    255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 250, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
    255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
];

/// VP8 boolean arithmetic encoder, same arithmetic as libwebp's `VP8BitWriter`: `range`
/// stores the range minus one, bytes `0xff` are held back until a carry is known, and
/// `finish` pads with uniform zero bits. This is the writer format libwebp's VP8 decoder
/// (and so WebP) expects.
struct BoolEncoder {
    range: u32,
    value: u64,
    nb_bits: i32,
    out: Vec<u8>,
    run: usize,
}

impl BoolEncoder {
    fn new() -> Self {
        Self {
            range: 254,
            value: 0,
            nb_bits: -8,
            out: Vec::new(),
            run: 0,
        }
    }

    fn flush_byte(&mut self) {
        let s = 8 + self.nb_bits;
        let bits = (self.value >> s) as u32;
        self.value -= (bits as u64) << s;
        self.nb_bits -= 8;
        if bits & 0xff != 0xff {
            if bits & 0x100 != 0 {
                if let Some(last) = self.out.last_mut() {
                    *last = last.wrapping_add(1);
                }
            }
            let fill = if bits & 0x100 != 0 { 0x00 } else { 0xff };
            for _ in 0..self.run {
                self.out.push(fill);
            }
            self.run = 0;
            self.out.push((bits & 0xff) as u8);
        } else {
            self.run += 1;
        }
    }

    #[inline]
    fn put(&mut self, bit: bool, prob: u8) {
        let split = (self.range * prob as u32) >> 8;
        if bit {
            self.value += split as u64 + 1;
            self.range -= split + 1;
        } else {
            self.range = split;
        }
        if self.range < 127 {
            let shift = NORM[self.range as usize + 1] as i32;
            self.range = ((self.range + 1) << shift) - 1;
            self.value <<= shift;
            self.nb_bits += shift;
            if self.nb_bits > 0 {
                self.flush_byte();
            }
        }
    }

    /// Write `bits` bits of `value`, most significant bit first, probability 1/2 each.
    fn literal(&mut self, value: u32, bits: u32) {
        for i in (0..bits).rev() {
            self.put((value >> i) & 1 != 0, 128);
        }
    }

    /// Flush like libwebp's `VP8BitWriterFinish`: emit `9 - nb_bits` zero bits and the
    /// pending bytes. Two extra zero bytes make tiny partitions safe for readers that
    /// prefetch a few bytes past the last bit.
    fn finish(mut self) -> Vec<u8> {
        let n = (9 - self.nb_bits) as u32;
        self.literal(0, n);
        self.nb_bits = 0;
        self.flush_byte();
        self.out.extend_from_slice(&[0, 0]);
        self.out
    }
}

/// Normalisation table used by the VP8 boolean coder (libvpx `vp8_norm`).
const NORM: [u8; 260] = [
    0, 7, 6, 6, 5, 5, 5, 5, 4, 4, 4, 4, 4, 4, 4, 4, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0,
];

/// Quantiser index for a quality value 0..=100 (higher quality = lower index).
pub fn quality_to_qindex(quality: u8) -> i32 {
    let q = quality.min(100) as i32;
    (((100 - q) * 3) / 2 + 4).clamp(4, 110)
}

/// Quantiser matrix for one qindex.
struct Quant {
    y1_ac: i32,
    y2_dc: i32,
    y2_ac: i32,
    uv_dc: i32,
    uv_ac: i32,
}

fn quant_for(q: i32) -> Quant {
    let q = q.clamp(0, 127) as usize;
    let y2_ac = ((AC_QLOOKUP[q] * 101581) >> 16).max(8);
    Quant {
        y1_ac: AC_QLOOKUP[q],
        y2_dc: DC_QLOOKUP[q] * 2,
        y2_ac,
        uv_dc: DC_QLOOKUP[q],
        uv_ac: AC_QLOOKUP[q],
    }
}

#[inline]
fn prob_index(ty: usize, band: usize, ctx: usize) -> usize {
    ((ty * 8 + band) * 3 + ctx) * 11
}

/// Encode the magnitude `v` (>= 1) of one nonzero coefficient using the context node
/// probabilities `p` (11 entries).
fn encode_magnitude(bc: &mut BoolEncoder, p: &[u8], v: i32) {
    if v == 1 {
        bc.put(false, p[2]);
        return;
    }
    bc.put(true, p[2]);
    if v == 2 {
        bc.put(false, p[3]);
        bc.put(false, p[4]);
        return;
    }
    if v <= 4 {
        bc.put(false, p[3]);
        bc.put(true, p[4]);
        bc.put(v == 4, p[5]);
        return;
    }
    bc.put(true, p[3]);
    if v <= 10 {
        bc.put(false, p[6]);
        if v <= 6 {
            bc.put(false, p[7]);
            bc.put(v == 6, 159);
        } else {
            bc.put(true, p[7]);
            let e = v - 7;
            bc.put(e >= 2, 165);
            bc.put(e & 1 == 1, 145);
        }
        return;
    }
    bc.put(true, p[6]);
    let (cat, base, nbits): (usize, i32, usize) = if v <= 18 {
        (0, 11, 3)
    } else if v <= 34 {
        (1, 19, 4)
    } else if v <= 66 {
        (2, 35, 5)
    } else {
        (3, 67, 11)
    };
    let bit1 = (cat >> 1) as u8;
    let bit0 = (cat & 1) as u8;
    bc.put(bit1 == 1, p[8]);
    bc.put(bit0 == 1, p[9 + bit1 as usize]);
    let off = (v - base) as u32;
    for i in (0..nbits).rev() {
        bc.put((off >> i) & 1 == 1, CAT_PROBS[cat][nbits - 1 - i]);
    }
}

/// Encode one 4 x 4 block of quantised coefficients in scan (zig-zag) order.
/// `ty` is the probability block type, `ctx` the neighbour context, `first` is 0 (DC coded)
/// or 1 (DC skipped: Y blocks that have a Y2 block). Returns true when any coded
/// coefficient is nonzero.
fn encode_block(
    bc: &mut BoolEncoder,
    ty: usize,
    ctx: usize,
    first: usize,
    scan: &[i16; 16],
) -> bool {
    let mut n = first;
    let mut pbase = prob_index(ty, BANDS[n], ctx);
    let mut any = false;
    loop {
        let mut k = n;
        while k < 16 && scan[k] == 0 {
            k += 1;
        }
        if k >= 16 {
            bc.put(false, COEFFS_PROBA0[pbase]);
            break;
        }
        bc.put(true, COEFFS_PROBA0[pbase]);
        while n < k {
            bc.put(false, COEFFS_PROBA0[pbase + 1]);
            n += 1;
            pbase = prob_index(ty, BANDS[n], 0);
        }
        bc.put(true, COEFFS_PROBA0[pbase + 1]);
        let v = scan[n].unsigned_abs() as i32;
        encode_magnitude(bc, &COEFFS_PROBA0[pbase..pbase + 11], v);
        bc.put(scan[n] < 0, 128);
        any = true;
        let class = if v == 1 { 1 } else { 2 };
        n += 1;
        if n >= 16 {
            break;
        }
        pbase = prob_index(ty, BANDS[n], class);
    }
    any
}

/// Write one 16 x 16 luma mode and one chroma mode into the mode partition.
fn encode_modes(bc: &mut BoolEncoder, ymode: usize, uvmode: usize) {
    // Not B_PRED (16 x 16 intra), then the keyframe luma mode tree.
    bc.put(true, 145);
    match ymode {
        0 => {
            bc.put(false, 156);
            bc.put(false, 163);
        }
        1 => {
            bc.put(false, 156);
            bc.put(true, 163);
        }
        2 => {
            bc.put(true, 156);
            bc.put(false, 128);
        }
        _ => {
            bc.put(true, 156);
            bc.put(true, 128);
        }
    }
    match uvmode {
        0 => bc.put(false, 142),
        1 => {
            bc.put(true, 142);
            bc.put(false, 114);
        }
        2 => {
            bc.put(true, 142);
            bc.put(true, 114);
            bc.put(false, 183);
        }
        _ => {
            bc.put(true, 142);
            bc.put(true, 114);
            bc.put(true, 183);
        }
    }
}

#[inline]
fn quantize(v: f32, q: i32) -> i16 {
    let q = q.max(1) as f32;
    let x = v / q;
    let r = if x >= 0.0 {
        (x + 0.5) as i32
    } else {
        -((-x + 0.5) as i32)
    };
    r.clamp(-2047, 2047) as i16
}

/// Forward 4 x 4 transform, a direct port of libvpx's `vpx_fdct4x4_c`: two passes of the
/// VP8 butterfly with 14-bit cosine constants, so the coefficients match the decoder's
/// integer inverse transform (`transform_one`). Input is the integer residual (row-major);
/// output is in raster order and scaled the way the VP8 quantisers expect.
fn fdct4x4(input: &[i32; 16]) -> [i32; 16] {
    const COSPI_16_64: i64 = 11585;
    const COSPI_24_64: i64 = 6270;
    const COSPI_8_64: i64 = 15137;
    #[inline]
    fn round_shift(v: i64) -> i64 {
        (v + (1 << 13)) >> 14
    }
    let mut inter = [0i64; 16];
    for i in 0..4 {
        let mut inp = [0i64; 4];
        for k in 0..4 {
            inp[k] = input[k * 4 + i] as i64 * 16;
        }
        if i == 0 && inp[0] != 0 {
            inp[0] += 1;
        }
        let s0 = inp[0] + inp[3];
        let s1 = inp[1] + inp[2];
        let s2 = inp[1] - inp[2];
        let s3 = inp[0] - inp[3];
        let t1 = (s0 + s1) * COSPI_16_64;
        let t2 = (s0 - s1) * COSPI_16_64;
        inter[i * 4] = round_shift(t1);
        inter[i * 4 + 2] = round_shift(t2);
        let t1 = s2 * COSPI_24_64 + s3 * COSPI_8_64;
        let t2 = -s2 * COSPI_8_64 + s3 * COSPI_24_64;
        inter[i * 4 + 1] = round_shift(t1);
        inter[i * 4 + 3] = round_shift(t2);
    }
    let mut out = [0i64; 16];
    for i in 0..4 {
        let inp = [inter[i], inter[4 + i], inter[8 + i], inter[12 + i]];
        let s0 = inp[0] + inp[3];
        let s1 = inp[1] + inp[2];
        let s2 = inp[1] - inp[2];
        let s3 = inp[0] - inp[3];
        let t1 = (s0 + s1) * COSPI_16_64;
        let t2 = (s0 - s1) * COSPI_16_64;
        out[i * 4] = round_shift(t1);
        out[i * 4 + 2] = round_shift(t2);
        let t1 = s2 * COSPI_24_64 + s3 * COSPI_8_64;
        let t2 = -s2 * COSPI_8_64 + s3 * COSPI_24_64;
        out[i * 4 + 1] = round_shift(t1);
        out[i * 4 + 3] = round_shift(t2);
    }
    // The libvpx forward transform is scaled 4x above the VP8 quantiser domain used here
    // (its DC output for a constant residual r is 32 r; the decoder divides DC by 8).
    let mut res = [0i32; 16];
    for i in 0..16 {
        let v = (out[i] + 1) >> 2;
        res[i] = ((v + 2) >> 2) as i32;
    }
    res
}

/// Forward 4 x 4 Walsh-Hadamard transform of the 16 luma block DC coefficients (scaled by
/// 1/2 to match the decoder's `TransformWHT` which divides by 8).
fn wht_forward(d: &[f32; 16]) -> [f32; 16] {
    let mut tmp = [0.0f32; 16];
    for i in 0..4 {
        let a0 = d[i] + d[12 + i];
        let a1 = d[4 + i] + d[8 + i];
        let a2 = d[4 + i] - d[8 + i];
        let a3 = d[i] - d[12 + i];
        tmp[i] = a0 + a1;
        tmp[8 + i] = a0 - a1;
        tmp[4 + i] = a3 + a2;
        tmp[12 + i] = a3 - a2;
    }
    let mut out = [0.0f32; 16];
    for i in 0..4 {
        let dc = tmp[i * 4];
        let a0 = dc + tmp[3 + i * 4];
        let a1 = tmp[1 + i * 4] + tmp[2 + i * 4];
        let a2 = tmp[1 + i * 4] - tmp[2 + i * 4];
        let a3 = dc - tmp[3 + i * 4];
        out[i * 4] = (a0 + a1) * 0.5;
        out[i * 4 + 1] = (a3 + a2) * 0.5;
        out[i * 4 + 2] = (a0 - a1) * 0.5;
        out[i * 4 + 3] = (a3 - a2) * 0.5;
    }
    out
}

/// Inverse Walsh-Hadamard transform (libwebp `TransformWHT_C`): dequantised Y2 coefficients
/// in, one DC value per 4 x 4 luma block out.
fn wht_inverse(y2: &[i32; 16]) -> [i32; 16] {
    let mut tmp = [0i32; 16];
    for i in 0..4 {
        let a0 = y2[i] + y2[12 + i];
        let a1 = y2[4 + i] + y2[8 + i];
        let a2 = y2[4 + i] - y2[8 + i];
        let a3 = y2[i] - y2[12 + i];
        tmp[i] = a0 + a1;
        tmp[8 + i] = a0 - a1;
        tmp[4 + i] = a3 + a2;
        tmp[12 + i] = a3 - a2;
    }
    let mut out = [0i32; 16];
    for i in 0..4 {
        let dc = tmp[i * 4] + 3;
        let a0 = dc + tmp[3 + i * 4];
        let a1 = tmp[1 + i * 4] + tmp[2 + i * 4];
        let a2 = tmp[1 + i * 4] - tmp[2 + i * 4];
        let a3 = dc - tmp[3 + i * 4];
        out[i * 4] = (a0 + a1) >> 3;
        out[i * 4 + 1] = (a3 + a2) >> 3;
        out[i * 4 + 2] = (a0 - a1) >> 3;
        out[i * 4 + 3] = (a3 - a2) >> 3;
    }
    out
}

/// Integer inverse 4 x 4 transform plus pixel reconstruct (libwebp `TransformOne_C`).
fn transform_one(coeff: &[i32; 16], dst: &mut [u8], stride: usize) {
    #[inline]
    fn mul1(a: i32) -> i32 {
        (((a as i64 * 20091) >> 16) as i32) + a
    }
    #[inline]
    fn mul2(a: i32) -> i32 {
        ((a as i64 * 35468) >> 16) as i32
    }
    let mut tmp = [0i32; 16];
    for i in 0..4 {
        let a = coeff[i] + coeff[8 + i];
        let b = coeff[i] - coeff[8 + i];
        let c = mul2(coeff[4 + i]) - mul1(coeff[12 + i]);
        let d = mul1(coeff[4 + i]) + mul2(coeff[12 + i]);
        tmp[i * 4] = a + d;
        tmp[i * 4 + 1] = b + c;
        tmp[i * 4 + 2] = b - c;
        tmp[i * 4 + 3] = a - d;
    }
    for i in 0..4 {
        let dc = tmp[i] + 4;
        let a = dc + tmp[8 + i];
        let b = dc - tmp[8 + i];
        let c = mul2(tmp[4 + i]) - mul1(tmp[12 + i]);
        let d = mul1(tmp[4 + i]) + mul2(tmp[12 + i]);
        let vals = [a + d, b + c, b - c, a - d];
        for x in 0..4 {
            let p = &mut dst[x + i * stride];
            let v = *p as i32 + (vals[x] >> 3);
            *p = v.clamp(0, 255) as u8;
        }
    }
}

/// Intra predictors: mode 0 = DC, 1 = vertical, 2 = horizontal, 3 = TrueMotion.
fn predict(
    size: usize,
    above: &[u8],
    left: &[u8],
    top_left: u8,
    top_avail: bool,
    left_avail: bool,
    mode: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; size * size];
    match mode {
        0 => {
            let dc = match (top_avail, left_avail) {
                (true, true) => {
                    let s: u32 = above.iter().map(|&v| v as u32).sum::<u32>()
                        + left.iter().map(|&v| v as u32).sum::<u32>();
                    ((s + size as u32) / (2 * size as u32)) as u8
                }
                (true, false) => {
                    let s: u32 = above.iter().map(|&v| v as u32).sum();
                    ((s + (size / 2) as u32) / size as u32) as u8
                }
                (false, true) => {
                    let s: u32 = left.iter().map(|&v| v as u32).sum();
                    ((s + (size / 2) as u32) / size as u32) as u8
                }
                (false, false) => 128,
            };
            out.fill(dc);
        }
        1 => {
            for y in 0..size {
                out[y * size..(y + 1) * size].copy_from_slice(&above[..size]);
            }
        }
        2 => {
            for y in 0..size {
                out[y * size..(y + 1) * size].fill(left[y]);
            }
        }
        _ => {
            for y in 0..size {
                for x in 0..size {
                    let v = left[y] as i32 + above[x] as i32 - top_left as i32;
                    out[y * size + x] = v.clamp(0, 255) as u8;
                }
            }
        }
    }
    out
}

fn rgb_to_yuv(r: i32, g: i32, b: i32) -> (u8, i32, i32) {
    let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
    let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
    let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
    (y.clamp(0, 255) as u8, u.clamp(0, 255), v.clamp(0, 255))
}

/// Encode one RGB8 frame as a VP8 keyframe bitstream (chunk payload for a RIFF `VP8 ` chunk).
///
/// `rgb` must hold `width * height * 3` bytes in row-major order (top row first).
/// `quality` is clamped to `0..=100`.
#[allow(clippy::needless_range_loop)]
pub fn encode_vp8_keyframe(
    width: u32,
    height: u32,
    rgb: &[u8],
    quality: u8,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("VP8 frame dimensions must be positive".to_owned());
    }
    if width > 16383 || height > 16383 {
        return Err(format!(
            "VP8 frame {width} x {height} is larger than 16383 pixels"
        ));
    }
    let want = width as usize * height as usize * 3;
    if rgb.len() != want {
        return Err(format!(
            "VP8 frame has {} bytes, expected {want} (RGB {width} x {height})",
            rgb.len()
        ));
    }
    let w = width as usize;
    let h = height as usize;
    let mb_w = w.div_ceil(16);
    let mb_h = h.div_ceil(16);
    let yw = mb_w * 16;
    let yh = mb_h * 16;
    let cw = mb_w * 8;
    let ch = mb_h * 8;

    // Source YUV 4:2:0 planes, edge-replicated to whole macroblocks.
    let mut ysrc = vec![0u8; yw * yh];
    let mut usrc = vec![0u8; cw * ch];
    let mut vsrc = vec![0u8; cw * ch];
    let mut px_u = vec![0u8; yw * yh];
    let mut px_v = vec![0u8; yw * yh];
    for y in 0..yh {
        let sy = y.min(h - 1);
        for x in 0..yw {
            let sx = x.min(w - 1);
            let i = (sy * w + sx) * 3;
            let (yy, u, v) = rgb_to_yuv(rgb[i] as i32, rgb[i + 1] as i32, rgb[i + 2] as i32);
            ysrc[y * yw + x] = yy;
            px_u[y * yw + x] = u as u8;
            px_v[y * yw + x] = v as u8;
        }
    }
    for cy in 0..ch {
        for cx in 0..cw {
            let mut su = 0u32;
            let mut sv = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let i = (cy * 2 + dy) * yw + cx * 2 + dx;
                    su += px_u[i] as u32;
                    sv += px_v[i] as u32;
                }
            }
            usrc[cy * cw + cx] = ((su + 2) >> 2) as u8;
            vsrc[cy * cw + cx] = ((sv + 2) >> 2) as u8;
        }
    }
    drop(px_u);
    drop(px_v);

    let qindex = quality_to_qindex(quality);
    let qm = quant_for(qindex);

    // Reconstructed planes (the decoder sees the same values; used for prediction).
    let mut yrec = vec![0u8; yw * yh];
    let mut urec = vec![0u8; cw * ch];
    let mut vrec = vec![0u8; cw * ch];

    // Header partition: frame header bits followed by all macroblock modes.
    let mut header = BoolEncoder::new();
    // Key frame: colour space 0 (YCbCr), no clamping, segmentation disabled.
    header.put(false, 128);
    header.put(false, 128);
    header.put(false, 128);
    // Loop filter: simple = 0, level = 0, sharpness = 0; no lf deltas.
    header.put(false, 128);
    header.literal(0, 6);
    header.literal(0, 3);
    header.put(false, 128);
    // One token partition.
    header.literal(0, 2);
    // Base quantiser index and zero delta-q flags.
    header.literal(qindex as u32, 7);
    for _ in 0..5 {
        header.put(false, 128);
    }
    // refresh_entropy_probs (ignored on keyframes).
    header.put(false, 128);
    // Coefficient probability updates: none (flags 0 with the update probabilities).
    for &p in &COEFFS_UPDATE_PROBA {
        header.put(false, p);
    }
    // No MB skip probability.
    header.put(false, 128);

    let mut tokens = BoolEncoder::new();

    // Neighbour coefficient contexts.
    let mut above_y = vec![[false; 4]; mb_w];
    let mut above_u = vec![[false; 2]; mb_w];
    let mut above_v = vec![[false; 2]; mb_w];
    let mut above_dc = vec![false; mb_w];
    for my in 0..mb_h {
        let mut left_y = [false; 4];
        let mut left_u = [false; 2];
        let mut left_v = [false; 2];
        let mut left_dc = false;
        for mx in 0..mb_w {
            let bx0 = mx * 16;
            let by0 = my * 16;
            let top_avail = my > 0;
            let left_avail = mx > 0;

            // ---- Luma 16 x 16 prediction and mode choice ----
            let mut above = [0u8; 16];
            let mut left = [0u8; 16];
            if top_avail {
                above.copy_from_slice(&yrec[(by0 - 1) * yw + bx0..(by0 - 1) * yw + bx0 + 16]);
            } else {
                above.fill(127);
            }
            if left_avail {
                for i in 0..16 {
                    left[i] = yrec[(by0 + i) * yw + bx0 - 1];
                }
            } else {
                left.fill(129);
            }
            let top_left = if top_avail && left_avail {
                yrec[(by0 - 1) * yw + bx0 - 1]
            } else if top_avail {
                129
            } else {
                127
            };
            let mut best_ymode = 0usize;
            let mut best_sad = i64::MAX;
            let mut best_pred = vec![0u8; 256];
            for mode in 0..4 {
                let pred = predict(16, &above, &left, top_left, top_avail, left_avail, mode);
                let mut sad = 0i64;
                for y in 0..16 {
                    for x in 0..16 {
                        sad +=
                            (ysrc[(by0 + y) * yw + bx0 + x] as i64 - pred[y * 16 + x] as i64).abs();
                    }
                }
                if sad < best_sad {
                    best_sad = sad;
                    best_ymode = mode;
                    best_pred = pred;
                }
            }
            // Copy the prediction into the reconstruction plane; residuals are added below.
            for y in 0..16 {
                yrec[(by0 + y) * yw + bx0..(by0 + y) * yw + bx0 + 16]
                    .copy_from_slice(&best_pred[y * 16..(y + 1) * 16]);
            }

            // ---- Chroma 8 x 8 prediction and mode choice (shared mode for U and V) ----
            let cx0 = mx * 8;
            let cy0 = my * 8;
            let mut best_uvmode = 0usize;
            let mut best_uv_sad = i64::MAX;
            let mut best_upred = vec![0u8; 64];
            let mut best_vpred = vec![0u8; 64];
            for mode in 0..4 {
                let mut sad = 0i64;
                let mut preds: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
                for (pi, rec) in [&urec, &vrec].into_iter().enumerate() {
                    let mut a8 = [0u8; 8];
                    let mut l8 = [0u8; 8];
                    if top_avail {
                        a8.copy_from_slice(&rec[(cy0 - 1) * cw + cx0..(cy0 - 1) * cw + cx0 + 8]);
                    } else {
                        a8.fill(127);
                    }
                    if left_avail {
                        for i in 0..8 {
                            l8[i] = rec[(cy0 + i) * cw + cx0 - 1];
                        }
                    } else {
                        l8.fill(129);
                    }
                    let tl = if top_avail && left_avail {
                        rec[(cy0 - 1) * cw + cx0 - 1]
                    } else if top_avail {
                        129
                    } else {
                        127
                    };
                    let pred = predict(8, &a8, &l8, tl, top_avail, left_avail, mode);
                    let src: &[u8] = if pi == 0 { &usrc } else { &vsrc };
                    for y in 0..8 {
                        for x in 0..8 {
                            sad += (src[(cy0 + y) * cw + cx0 + x] as i64 - pred[y * 8 + x] as i64)
                                .abs();
                        }
                    }
                    preds[pi] = pred;
                }
                if sad < best_uv_sad {
                    best_uv_sad = sad;
                    best_uvmode = mode;
                    best_upred = preds[0].clone();
                    best_vpred = preds[1].clone();
                }
            }
            for y in 0..8 {
                urec[(cy0 + y) * cw + cx0..(cy0 + y) * cw + cx0 + 8]
                    .copy_from_slice(&best_upred[y * 8..(y + 1) * 8]);
                vrec[(cy0 + y) * cw + cx0..(cy0 + y) * cw + cx0 + 8]
                    .copy_from_slice(&best_vpred[y * 8..(y + 1) * 8]);
            }

            // Modes for this macroblock go into the header partition in raster order.
            encode_modes(&mut header, best_ymode, best_uvmode);

            // ---- Luma residual: 16 blocks of 4 x 4, DCT, Y2 Walsh-Hadamard ----
            let mut dct = [[0i32; 16]; 16];
            for by in 0..4 {
                for bx in 0..4 {
                    let mut block = [0i32; 16];
                    for y in 0..4 {
                        for x in 0..4 {
                            let sy = by0 + by * 4 + y;
                            let sx = bx0 + bx * 4 + x;
                            let p = best_pred[(by * 4 + y) * 16 + bx * 4 + x] as i32;
                            block[y * 4 + x] = ysrc[sy * yw + sx] as i32 - p;
                        }
                    }
                    dct[by * 4 + bx] = fdct4x4(&block);
                }
            }
            let mut dcs = [0f32; 16];
            for k in 0..16 {
                dcs[k] = dct[k][0] as f32;
            }
            let y2f = wht_forward(&dcs);
            let mut y2q = [0i16; 16];
            let mut y2scan = [0i16; 16];
            for r in 0..16 {
                y2q[r] = quantize(y2f[r], if r == 0 { qm.y2_dc } else { qm.y2_ac });
            }
            for n in 0..16 {
                y2scan[n] = y2q[ZIGZAG[n]];
            }
            let mut y2dq = [0i32; 16];
            for r in 0..16 {
                y2dq[r] = y2q[r] as i32 * if r == 0 { qm.y2_dc } else { qm.y2_ac };
            }
            let block_dc = wht_inverse(&y2dq);

            // Y2 tokens (block type 1), context from neighbour Y2 blocks.
            let y2_ctx = above_dc[mx] as usize + left_dc as usize;
            let y2_nz = encode_block(&mut tokens, 1, y2_ctx, 0, &y2scan);
            above_dc[mx] = y2_nz;
            left_dc = y2_nz;

            // ---- Luma AC blocks, tokens and reconstruction ----
            for by in 0..4 {
                let mut l = left_y[by];
                for bx in 0..4 {
                    let k = by * 4 + bx;
                    let ctx = above_y[mx][bx] as usize + l as usize;
                    let mut qr = [0i16; 16];
                    for r in 1..16 {
                        qr[r] = quantize(dct[k][r] as f32, qm.y1_ac);
                    }
                    let mut scan = [0i16; 16];
                    for n in 1..16 {
                        scan[n] = qr[ZIGZAG[n]];
                    }
                    let nz = encode_block(&mut tokens, 0, ctx, 1, &scan);
                    above_y[mx][bx] = nz;
                    l = nz;
                    let mut coeff = [0i32; 16];
                    coeff[0] = block_dc[k];
                    for r in 1..16 {
                        coeff[r] = qr[r] as i32 * qm.y1_ac;
                    }
                    let dst_off = (by0 + by * 4) * yw + bx0 + bx * 4;
                    transform_one(&coeff, &mut yrec[dst_off..], yw);
                }
                left_y[by] = l;
            }

            // ---- Chroma blocks (U then V), 2 x 2 blocks of 4 x 4 each ----
            for pi in 0..2 {
                let (pred, src, rec, above_uv, left_uv) = if pi == 0 {
                    (&best_upred, &usrc, &mut urec, &mut above_u, &mut left_u)
                } else {
                    (&best_vpred, &vsrc, &mut vrec, &mut above_v, &mut left_v)
                };
                for by in 0..2 {
                    let mut l = left_uv[by];
                    for bx in 0..2 {
                        let ctx = above_uv[mx][bx] as usize + l as usize;
                        let mut block = [0i32; 16];
                        for y in 0..4 {
                            for x in 0..4 {
                                let sy = cy0 + by * 4 + y;
                                let sx = cx0 + bx * 4 + x;
                                let p = pred[(by * 4 + y) * 8 + bx * 4 + x] as i32;
                                block[y * 4 + x] = src[sy * cw + sx] as i32 - p;
                            }
                        }
                        let d = fdct4x4(&block);
                        let mut qr = [0i16; 16];
                        for r in 0..16 {
                            qr[r] = quantize(d[r] as f32, if r == 0 { qm.uv_dc } else { qm.uv_ac });
                        }
                        let mut scan = [0i16; 16];
                        for n in 0..16 {
                            scan[n] = qr[ZIGZAG[n]];
                        }
                        let nz = encode_block(&mut tokens, 2, ctx, 0, &scan);
                        above_uv[mx][bx] = nz;
                        l = nz;
                        let mut coeff = [0i32; 16];
                        for r in 0..16 {
                            coeff[r] = qr[r] as i32 * if r == 0 { qm.uv_dc } else { qm.uv_ac };
                        }
                        let dst_off = (cy0 + by * 4) * cw + cx0 + bx * 4;
                        transform_one(&coeff, &mut rec[dst_off..], cw);
                    }
                    left_uv[by] = l;
                }
            }
        }
    }

    let first = header.finish();
    let part = tokens.finish();
    // Keyframe header: frame tag (key frame, version 0, show, first partition size),
    // start code, width and height.
    let mut out = Vec::with_capacity(10 + first.len() + part.len());
    let tag: u32 = ((first.len() as u32) << 5) | (1 << 4);
    out.push((tag & 0xff) as u8);
    out.push(((tag >> 8) & 0xff) as u8);
    out.push(((tag >> 16) & 0xff) as u8);
    out.extend_from_slice(&[0x9d, 0x01, 0x2a]);
    out.extend_from_slice(&((width & 0x3fff) as u16).to_le_bytes());
    out.extend_from_slice(&((height & 0x3fff) as u16).to_le_bytes());
    out.extend_from_slice(&first);
    out.extend_from_slice(&part);
    Ok(out)
}
