//! v1.8.0 image I/O tests: 32-bit float OpenEXR writer and reader.

use gouge_core::imageio::{decode_exr_f32, encode_exr_f32, encode_exr_rgb};

#[test]
fn exr_f32_round_trips_one_and_three_channels() {
    // One channel (Y): AO, curvature and the other scalar maps.
    let w = 3u32;
    let h = 2u32;
    let gray = [-0.25f32, 0.5, 2.5, 1.0, -3.0, 0.125];
    let bytes = encode_exr_f32(w, h, 1, &gray).unwrap();
    assert_eq!(&bytes[..4], &[0x76, 0x2F, 0x31, 0x01], "EXR magic");
    assert_eq!(
        u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        2
    );
    let (dw, dh, ch, data) = decode_exr_f32(&bytes).unwrap();
    assert_eq!((dw, dh, ch), (w, h, 1));
    assert_eq!(data, gray, "float values are exact and unclamped");

    // Three channels (B, G, R on disk, returned as RGB): normal and colour maps.
    let rgb = [-0.25f32, 2.5, 0.5, 1.0, -3.0, 0.125];
    let bytes = encode_exr_f32(2, 1, 3, &rgb).unwrap();
    let (dw, dh, ch, data) = decode_exr_f32(&bytes).unwrap();
    assert_eq!((dw, dh, ch), (2, 1, 3));
    assert_eq!(data, rgb, "RGB order survives the B, G, R on-disk order");
    // The dataWindow is width x height.
    let mut big = vec![0.0f32; 5 * 4];
    for (i, v) in big.iter_mut().enumerate() {
        *v = i as f32 * 0.5 - 4.0;
    }
    let enc = encode_exr_f32(5, 4, 1, &big).unwrap();
    let (dw, dh, ch, data) = decode_exr_f32(&enc).unwrap();
    assert_eq!((dw, dh, ch), (5, 4, 1));
    assert_eq!(data, big);
}

#[test]
fn exr_f32_rejects_bad_inputs_and_half_float_files() {
    assert!(encode_exr_f32(0, 1, 1, &[]).is_err());
    assert!(
        encode_exr_f32(2, 2, 2, &[0.0; 8]).is_err(),
        "channels must be 1 or 3"
    );
    assert!(
        encode_exr_f32(2, 2, 1, &[0.0; 3]).is_err(),
        "data length must match"
    );
    assert!(encode_exr_f32(2, 2, 3, &[0.0; 4]).is_err());
    // A half-float EXR is not accepted by the 32-bit float reader.
    let half = encode_exr_rgb(2, 2, &[0.5f32; 12]).unwrap();
    let err = decode_exr_f32(&half).unwrap_err();
    assert!(err.contains("32-bit float"), "{err}");
    assert!(decode_exr_f32(b"not an exr").is_err());
}
