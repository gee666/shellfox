use gpui::{Image, ImageFormat, RenderImage};
use image::RgbaImage;
use std::sync::Arc;
mod avif;
mod decode;
pub(crate) use decode::MAX_DECODED_BYTES;
mod ico;

pub(crate) enum Preview {
    Binary {
        path: String,
        size: u64,
        revision: String,
    },
    Image {
        path: String,
        revision: String,
        image: Option<PreviewImage>,
    },
}

pub(crate) struct PreviewImage {
    /// Decoded by Shellfox within preview limits; gpui only draws it.
    pub frame: Arc<RenderImage>,
    /// Original bytes of formats the image editor can save back.
    pub source: Option<Arc<Image>>,
}

impl Preview {
    /// Decodes on the caller's thread; call it from a background task.
    pub fn image(path: String, mime_type: &str, revision: String, bytes: Vec<u8>) -> Self {
        let image = decode_frame(mime_type, &bytes).map(|frame| PreviewImage {
            frame,
            source: editable_format(mime_type)
                .map(|format| Arc::new(Image::from_bytes(format, bytes))),
        });
        Self::Image {
            path,
            revision,
            image,
        }
    }

    pub fn editable(&self) -> bool {
        matches!(
            self,
            Self::Image {
                image: Some(PreviewImage {
                    source: Some(_),
                    ..
                }),
                ..
            }
        )
    }

    pub fn path(&self) -> &str {
        match self {
            Self::Binary { path, .. } | Self::Image { path, .. } => path,
        }
    }
}

fn editable_format(mime_type: &str) -> Option<ImageFormat> {
    match mime_type {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/webp" => Some(ImageFormat::Webp),
        _ => None,
    }
}

/// Decodes untrusted raster bytes whose declared type must match their content.
/// SVG is never accepted here: it goes through `text_preview::svg`.
pub(crate) fn decode_frame(mime_type: &str, bytes: &[u8]) -> Option<Arc<RenderImage>> {
    decode::decode(mime_type, bytes)
        .ok()
        .map(|image| render_frame(image.into_rgba8()))
}

/// gpui draws BGRA frames.
pub(crate) fn render_frame(mut image: RgbaImage) -> Arc<RenderImage> {
    for pixel in image.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(image)]))
}
