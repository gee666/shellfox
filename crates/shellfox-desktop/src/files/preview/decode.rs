//! Bounded decoding of preview images received from hosts and WSL guests.
use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;

const MAX_EDGE: u32 = 16_384;
/// Decoder allocation cap, also the largest RGBA frame handed to gpui (64 megapixels).
pub(crate) const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;

pub(super) fn decode(mime_type: &str, bytes: &[u8]) -> Result<DynamicImage> {
    // The declared type comes from the host; the content must agree with it. This
    // also keeps SVG and every type outside the preview allowlist away from decoders.
    ensure!(
        shellfox_files::image_mime(bytes) == Some(mime_type),
        "Image type does not match its content."
    );
    let image = match mime_type {
        "image/png" => bounded(bytes, ImageFormat::Png)?,
        "image/jpeg" => bounded(bytes, ImageFormat::Jpeg)?,
        "image/webp" => bounded(bytes, ImageFormat::WebP)?,
        // Only the first frame: animations would multiply the decoded size.
        "image/gif" => bounded(bytes, ImageFormat::Gif)?,
        "image/x-icon" => super::ico::decode(bytes).context("Invalid icon.")?,
        "image/avif" => super::avif::decode(bytes).context("Invalid AVIF image.")?,
        _ => bail!("Unsupported preview image type."),
    };
    ensure!(
        fits(image.width(), image.height()),
        "Image exceeds the preview size limit."
    );
    Ok(image)
}

/// Decodes the first frame with explicit limits, honouring EXIF orientation.
pub(super) fn bounded(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    ensure!(
        fits(width, height) && decoder.total_bytes() <= MAX_DECODED_BYTES,
        "Image exceeds the preview size limit."
    );
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// The RGBA frame gpui receives must stay within the decode budget.
fn fits(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_EDGE
        && height <= MAX_EDGE
        && u64::from(width) * u64::from(height) * 4 <= MAX_DECODED_BYTES
}

#[cfg(test)]
mod tests {
    use super::super::decode_frame;
    use super::*;
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};

    fn encoded(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    fn gif(frames: &[Rgba<u8>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = GifEncoder::new(&mut bytes);
        for color in frames {
            let frame = RgbaImage::from_pixel(4, 3, *color);
            encoder
                .encode_frame(Frame::from_parts(
                    frame,
                    0,
                    0,
                    Delay::from_numer_denom_ms(10, 1),
                ))
                .unwrap();
        }
        drop(encoder);
        bytes
    }

    #[test]
    fn decodes_matching_raster_types_to_bgra() {
        let png = encoded(
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(5, 2, image::Rgb([1, 2, 3]))),
            ImageFormat::Png,
        );
        let frame = decode_frame("image/png", &png).unwrap();
        assert_eq!(frame.size(0).width.0, 5);
        assert_eq!(&frame.as_bytes(0).unwrap()[..4], [3, 2, 1, 255]);
    }

    #[test]
    fn refuses_svg_and_unlisted_types_whatever_the_content() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><image href="\\attacker\s\a.png"/></svg>"#;
        assert!(decode_frame("image/svg+xml", svg).is_none());
        let png = encoded(DynamicImage::new_rgba8(1, 1), ImageFormat::Png);
        for mime in ["image/svg+xml", "image/bmp", "image/tiff"] {
            assert!(decode_frame(mime, &png).is_none(), "{mime}");
        }
    }

    #[test]
    fn refuses_a_declared_type_that_does_not_match_the_magic_bytes() {
        let png = encoded(DynamicImage::new_rgba8(1, 1), ImageFormat::Png);
        assert!(decode_frame("image/jpeg", &png).is_none());
        assert!(decode_frame("image/gif", &png).is_none());
        assert!(decode_frame("image/png", b"not an image").is_none());
    }

    #[test]
    fn refuses_oversized_dimensions_before_decoding_pixels() {
        let wide = encoded(
            DynamicImage::ImageLuma8(image::GrayImage::new(MAX_EDGE + 1, 1)),
            ImageFormat::Png,
        );
        assert!(decode_frame("image/png", &wide).is_none());
        // A tiny frame on a 16000x16000 logical screen would need 1 GiB of RGBA.
        let mut bomb = gif(&[Rgba([0, 0, 0, 255])]);
        bomb[6..10].copy_from_slice(&[0x80, 0x3e, 0x80, 0x3e]);
        assert!(decode_frame("image/gif", &bomb).is_none());
    }

    #[test]
    fn animated_gifs_keep_only_the_first_frame() {
        let bytes = gif(&[Rgba([200, 10, 20, 255]), Rgba([0, 255, 0, 255])]);
        let frame = decode_frame("image/gif", &bytes).unwrap();
        assert_eq!(frame.frame_count(), 1);
        assert_eq!(&frame.as_bytes(0).unwrap()[..4], [20, 10, 200, 255]);
    }
}
