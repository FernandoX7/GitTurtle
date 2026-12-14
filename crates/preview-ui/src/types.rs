#![forbid(unsafe_code)]

//! Shared image preview metadata, decoded side payload, and BGRA conversion.

use anyhow::{Result, anyhow, ensure};
use gpui_kit::RenderImage;
use std::sync::Arc;

/// Decoded image metadata retained alongside the BGRA [`RenderImage`].
/// Pixel bytes live solely in `RenderImage`, avoiding a second full-resolution
/// RGBA buffer in the preview cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
    pub original_width: u32,
    pub original_height: u32,
    pub format: String,
}

pub struct ImageSide {
    pub animation: Option<Arc<crate::gif_playback::Timeline>>,
    pub captured: Option<Arc<[u8]>>,
    /// Whether the captured bytes offer the open action, decided with them.
    pub system_preview: Option<crate::system_preview::Offer>,
    pub literal_source: Option<Arc<str>>,
    pub image: Option<ImageMetadata>,
    /// BGRA conversion happens in place on the worker; the UI only shares this allocation.
    pub render: Option<Arc<RenderImage>>,
    pub message: Option<String>,
    pub bytes: usize,
    /// Retain only a bounded missing pointer so an explicit download can review
    /// the exact object. Normal preview construction remains entirely passive.
    pub lfs_pointer: Option<Vec<u8>>,
}

impl ImageSide {
    /// Whether its literal source is a Git LFS pointer's text: the one
    /// literal source kept with no captured bytes to open.
    pub fn literal_is_pointer(&self) -> bool {
        self.literal_source.is_some() && self.captured.is_none()
    }
}

pub fn render_image(mut preview: gitturtle_preview::ImagePreview) -> Result<Arc<RenderImage>> {
    // GPUI RenderImage expects BGRA although image::Frame names the buffer RGBA.
    // Swizzle in place so large images do not duplicate their decoded pixel buffer.
    let (pixels, remainder) = preview.rgba.as_chunks_mut::<4>();
    ensure!(remainder.is_empty(), "Invalid preview pixel buffer");
    for pixel in pixels {
        pixel.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(preview.width, preview.height, preview.rgba)
        .ok_or_else(|| anyhow!("Invalid preview dimensions"))?;
    Ok(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}
