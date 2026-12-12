//! Embedded visual assets for `classic-iced`.
//!
//! Zero-duplication asset embedding: references existing repository assets directly via
//! `include_bytes!` (`CLASSIC Data/graphics/CLASSIC.ico` and the four static Inter TTF files
//! under `classic-gui/resources/fonts/Inter/`).

use std::io::Cursor;

use iced::widget::image;
use iced::window;

/// Raw bytes of `CLASSIC Data/graphics/CLASSIC.ico`.
pub const CLASSIC_ICO_BYTES: &[u8] = include_bytes!("../../../CLASSIC Data/graphics/CLASSIC.ico");

/// Bundled Inter Regular font bytes (SIL Open Font License 1.1).
pub const INTER_REGULAR: &[u8] =
    include_bytes!("../../../classic-gui/resources/fonts/Inter/Inter-Regular.ttf");

/// Bundled Inter Italic font bytes (SIL Open Font License 1.1).
pub const INTER_ITALIC: &[u8] =
    include_bytes!("../../../classic-gui/resources/fonts/Inter/Inter-Italic.ttf");

/// Bundled Inter Bold font bytes (SIL Open Font License 1.1).
pub const INTER_BOLD: &[u8] =
    include_bytes!("../../../classic-gui/resources/fonts/Inter/Inter-Bold.ttf");

/// Bundled Inter BoldItalic font bytes (SIL Open Font License 1.1).
pub const INTER_BOLD_ITALIC: &[u8] =
    include_bytes!("../../../classic-gui/resources/fonts/Inter/Inter-BoldItalic.ttf");

/// Returns all four bundled Inter static font slices for daemon / Simulator registration.
pub const fn bundled_fonts() -> [&'static [u8]; 4] {
    [INTER_REGULAR, INTER_ITALIC, INTER_BOLD, INTER_BOLD_ITALIC]
}

/// Decoded RGBA8 bitmap extracted from `CLASSIC.ico`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes one entry from `CLASSIC.ico` targeting `preferred_size` pixels (falling back to the
/// closest available entry, preferring larger sizes on ties).
pub fn decode_classic_icon(preferred_size: u32) -> Result<DecodedIcon, String> {
    let dir = ico::IconDir::read(Cursor::new(CLASSIC_ICO_BYTES))
        .map_err(|err| format!("failed to read CLASSIC.ico directory: {err}"))?;

    let entry = dir
        .entries()
        .iter()
        .min_by_key(|entry| {
            let dim = entry.width().max(entry.height());
            let distance = dim.abs_diff(preferred_size);
            // Prefer larger icons when equidistant, and higher bit depth on equal dimensions.
            (
                distance,
                u32::MAX.saturating_sub(dim),
                u16::MAX.saturating_sub(entry.bits_per_pixel()),
            )
        })
        .ok_or_else(|| "CLASSIC.ico contains no image entries".to_string())?;

    let image = entry
        .decode()
        .map_err(|err| format!("failed to decode CLASSIC.ico entry: {err}"))?;

    Ok(DecodedIcon {
        width: image.width(),
        height: image.height(),
        rgba: image.rgba_data().to_vec(),
    })
}

/// Builds the Iced window icon (`ICON_SMALL` on Windows titlebars) from `CLASSIC.ico`.
///
/// Targets 32×32 (or closest available entry) to look crisp at 100%–200% Windows DPI scaling.
pub fn window_icon() -> Option<window::Icon> {
    let decoded = decode_classic_icon(32).ok()?;
    window::icon::from_rgba(decoded.rgba, decoded.width, decoded.height).ok()
}

/// Builds an Iced RGBA `image::Handle` from `CLASSIC.ico` for the rail header and `About` modal.
///
/// Targets 64×64 (or largest available crisp entry).
pub fn logo_image_handle() -> Option<image::Handle> {
    let decoded = decode_classic_icon(64).ok()?;
    Some(image::Handle::from_rgba(
        decoded.width,
        decoded.height,
        decoded.rgba,
    ))
}

#[cfg(test)]
#[path = "assets_tests.rs"]
mod tests;
