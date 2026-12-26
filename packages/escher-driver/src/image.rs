//! An image's written form: its pixels as a PNG, bounded RGBA8 PNG decoding, and base64 text.

use blitz_test_harness::{PixelVerifyError, Raster, validate_raster};

/// `rgba` — `width` × `height` pixels of four bytes each, row by row — as a PNG of 8-bit RGBA.
/// It holds no time or text chunk, so equal pixels give equal bytes. `None` when the pixels
/// do not fill the size or the size is empty.
pub(crate) fn png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(out)
}

fn checked_rgba_png_header(
    info: &png::Info<'_>,
    max_dimension: u32,
    max_bytes: usize,
) -> Result<(u32, u32, usize), PixelVerifyError> {
    if info.width == 0 || info.height == 0 {
        return Err(PixelVerifyError::EmptyRaster);
    }
    if info.width > max_dimension
        || info.height > max_dimension
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(PixelVerifyError::MalformedRaster);
    }
    let expected = u64::from(info.width)
        .checked_mul(u64::from(info.height))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .filter(|&bytes| bytes <= max_bytes)
        .ok_or(PixelVerifyError::MalformedRaster)?;
    Ok((info.width, info.height, expected))
}

/// Decodes untrusted 8-bit RGBA PNG bytes into a validated [`Raster`] within `max_dimension` and
/// `max_bytes`, never panicking and never leaking pixel bytes or host paths in errors.
pub(crate) fn decode_rgba_png(
    png_bytes: &[u8],
    max_dimension: u32,
    max_bytes: usize,
) -> Result<Raster, PixelVerifyError> {
    if png_bytes.is_empty() {
        return Err(PixelVerifyError::EmptyRaster);
    }
    let limits = png::Limits { bytes: max_bytes };
    let decoder = png::Decoder::new_with_limits(std::io::Cursor::new(png_bytes), limits);
    let mut reader = decoder
        .read_info()
        .map_err(|_| PixelVerifyError::MalformedRaster)?;
    let (width, height, expected_bytes) =
        checked_rgba_png_header(reader.info(), max_dimension, max_bytes)?;
    let out_size = reader
        .output_buffer_size()
        .filter(|&size| size == expected_bytes)
        .ok_or(PixelVerifyError::MalformedRaster)?;
    let mut rgba = vec![0u8; out_size];
    let frame = reader
        .next_frame(&mut rgba)
        .map_err(|_| PixelVerifyError::MalformedRaster)?;
    rgba.truncate(frame.buffer_size());
    let raster = Raster {
        width,
        height,
        rgba,
    };
    let _pixels = validate_raster(&raster)?;
    Ok(raster)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` in base64: RFC 4648 §4, the standard alphabet, padded with `=`.
pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        let sextets =
            [n >> 18, n >> 12, n >> 6, n].map(|s| char::from(ALPHABET[(s & 63) as usize]));
        let kept = chunk.len() + 1;
        for (i, c) in sextets.into_iter().enumerate() {
            out.push(if i < kept { c } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_reads_the_rfc_4648_test_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), expected, "input {input:?}");
        }
    }

    #[test]
    fn base64_writes_every_sextet_of_the_alphabet() {
        let bytes: Vec<u8> = (0u8..=255).collect();
        let text = base64(&bytes);
        assert_eq!(text.len(), 344);
        assert!(text.ends_with("+/w=="), "{text}");
        assert!(text.bytes().all(|b| ALPHABET.contains(&b) || b == b'='));
        assert_eq!(base64(&[0u8; 30]).capacity(), 40);
    }

    fn decode(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    #[test]
    fn a_png_decodes_to_the_pixels_it_was_given() {
        let (width, height) = (3, 2);
        let rgba: Vec<u8> = (0..width * height * 4)
            .map(|i| (i * 7 % 256) as u8)
            .collect();
        let bytes = png(width, height, &rgba).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(decode(&bytes), (width, height, rgba.clone()));
        assert_eq!(
            png(width, height, &rgba),
            Some(bytes),
            "equal pixels, equal bytes"
        );
    }

    #[test]
    fn a_png_holds_no_time_or_text_chunk() {
        let bytes = png(1, 1, &[1, 2, 3, 255]).unwrap();
        for chunk in [b"tIME", b"tEXt", b"zTXt", b"iTXt"] {
            assert!(!bytes.windows(4).any(|w| w == chunk));
        }
    }

    #[test]
    fn pixels_that_do_not_fill_the_size_write_nothing() {
        assert_eq!(png(2, 2, &[0; 12]), None);
        assert_eq!(png(0, 0, &[]), None);
    }

    fn encode_custom_png(
        width: u32,
        height: u32,
        color: png::ColorType,
        depth: png::BitDepth,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        let mut writer = encoder.write_header().expect("header writes");
        writer.write_image_data(data).expect("data writes");
        writer.finish().expect("png finishes");
        out
    }

    #[test]
    fn decode_rgba_png_round_trips_and_rejects_untrusted_inputs_without_panicking() {
        let rgba = vec![
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 1, 2, 3, 255,
        ];
        let encoded = png(2, 2, &rgba).expect("valid png");
        let decoded = decode_rgba_png(&encoded, 64, 1024).expect("valid decode");
        assert_eq!(
            decoded,
            Raster {
                width: 2,
                height: 2,
                rgba: rgba.clone(),
            }
        );

        // Empty input yields EmptyRaster.
        assert_eq!(
            decode_rgba_png(&[], 64, 1024),
            Err(PixelVerifyError::EmptyRaster)
        );

        // Corrupt bytes and truncated PNG stream yield MalformedRaster.
        assert_eq!(
            decode_rgba_png(b"not-a-png-payload", 64, 1024),
            Err(PixelVerifyError::MalformedRaster)
        );
        assert_eq!(
            decode_rgba_png(&encoded[..encoded.len() - 8], 64, 1024),
            Err(PixelVerifyError::MalformedRaster)
        );

        // Oversized dimensions and tight byte caps fail closed before allocation.
        assert_eq!(
            decode_rgba_png(&encoded, 1, 1024),
            Err(PixelVerifyError::MalformedRaster)
        );
        assert_eq!(
            decode_rgba_png(&encoded, 64, 8),
            Err(PixelVerifyError::MalformedRaster)
        );

        // Non-RGBA and non-8-bit PNGs are rejected cleanly.
        let rgb8 = encode_custom_png(1, 1, png::ColorType::Rgb, png::BitDepth::Eight, &[1, 2, 3]);
        assert_eq!(
            decode_rgba_png(&rgb8, 64, 1024),
            Err(PixelVerifyError::MalformedRaster)
        );
        let rgba16 = encode_custom_png(
            1,
            1,
            png::ColorType::Rgba,
            png::BitDepth::Sixteen,
            &[0, 1, 0, 2, 0, 3, 0, 255],
        );
        assert_eq!(
            decode_rgba_png(&rgba16, 64, 1024),
            Err(PixelVerifyError::MalformedRaster)
        );

        // Direct header validation checks zero dimensions and overflow.
        let mut zero_w = png::Info::default();
        zero_w.height = 1;
        assert_eq!(
            checked_rgba_png_header(&zero_w, 64, 1024),
            Err(PixelVerifyError::EmptyRaster)
        );
        let mut zero_h = png::Info::default();
        zero_h.width = 1;
        assert_eq!(
            checked_rgba_png_header(&zero_h, 64, 1024),
            Err(PixelVerifyError::EmptyRaster)
        );
        let mut overflow = png::Info::with_size(u32::MAX, u32::MAX);
        overflow.color_type = png::ColorType::Rgba;
        overflow.bit_depth = png::BitDepth::Eight;
        assert_eq!(
            checked_rgba_png_header(&overflow, u32::MAX, usize::MAX),
            Err(PixelVerifyError::MalformedRaster)
        );
    }

    #[test]
    fn decode_rgba_png_enforces_exact_dimension_and_byte_boundaries() {
        let rgba_3x2: Vec<u8> = (0..3 * 2 * 4).map(|i| (i * 11 % 256) as u8).collect();
        let png_3x2 = png(3, 2, &rgba_3x2).expect("encodes 3x2");
        let decoded_3x2 = decode_rgba_png(&png_3x2, 3, 24).expect("exact width and bytes pass");
        assert_eq!((decoded_3x2.width, decoded_3x2.height), (3, 2));
        assert_eq!(
            decode_rgba_png(&png_3x2, 3, 23),
            Err(PixelVerifyError::MalformedRaster)
        );
        assert_eq!(
            decode_rgba_png(&png_3x2, 2, 1024),
            Err(PixelVerifyError::MalformedRaster)
        );

        let rgba_2x3: Vec<u8> = (0..2 * 3 * 4).map(|i| (i * 13 % 256) as u8).collect();
        let png_2x3 = png(2, 3, &rgba_2x3).expect("encodes 2x3");
        let decoded_2x3 = decode_rgba_png(&png_2x3, 3, 24).expect("exact height and bytes pass");
        assert_eq!((decoded_2x3.width, decoded_2x3.height), (2, 3));
        assert_eq!(
            decode_rgba_png(&png_2x3, 2, 1024),
            Err(PixelVerifyError::MalformedRaster)
        );
    }
}
