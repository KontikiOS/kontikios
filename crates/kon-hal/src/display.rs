//! Display contract: grayscale surfaces, refresh intent and completion.

use std::fmt;

use crate::geometry::{Rect, Size};

/// Native panel dimensions of the ONYX BOOX Kon-Tiki 2 (`ED078KH4` timing
/// block, `VERIFIED_DEVICE` in `hw-discovery`). This is a panel fact, not a
/// statement about the stock framebuffer stride or pixel packing.
pub const PANEL_WIDTH: u32 = 1872;
pub const PANEL_HEIGHT: u32 = 1404;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// One byte per pixel, 0 = black, 255 = white.
    Gray8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayInfo {
    pub size: Size,
    pub format: PixelFormat,
    /// Whether the backend can refresh only the supplied damage rectangles.
    /// A backend returning `false` must still accept `RefreshMode::Partial`
    /// and may promote it to a full refresh internally.
    pub partial_refresh: bool,
}

impl DisplayInfo {
    pub const KONTIKI2: Self = Self {
        size: Size::new(PANEL_WIDTH, PANEL_HEIGHT),
        format: PixelFormat::Gray8,
        partial_refresh: true,
    };
}

/// The application-level refresh intent. Mapping this to waveform modes,
/// LUTs, temperature bins and VCOM policy is a backend responsibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshMode {
    /// Update only damaged regions. Suitable for controls and small edits.
    Partial,
    /// Refresh the whole panel. Use after page turns or to clear ghosting.
    Full,
}

/// Borrowed, 8-bit grayscale frame with an explicit row stride.
#[derive(Debug, Clone, Copy)]
pub struct Surface<'a> {
    data: &'a [u8],
    size: Size,
    stride: usize,
}

impl<'a> Surface<'a> {
    /// Validates dimensions and stride so a backend never reads out of bounds.
    pub fn new(data: &'a [u8], size: Size, stride: usize) -> Result<Self, DisplayError> {
        if size.is_empty() {
            return Err(DisplayError::InvalidSurface("empty surface"));
        }
        if stride < size.width as usize {
            return Err(DisplayError::InvalidSurface("stride is smaller than width"));
        }
        let required = stride
            .checked_mul(size.height as usize)
            .ok_or(DisplayError::InvalidSurface("surface size overflow"))?;
        if data.len() < required {
            return Err(DisplayError::InvalidSurface(
                "buffer is shorter than stride * height",
            ));
        }
        Ok(Self { data, size, stride })
    }

    pub const fn size(&self) -> Size {
        self.size
    }

    pub const fn stride(&self) -> usize {
        self.stride
    }

    pub const fn data(&self) -> &'a [u8] {
        self.data
    }

    pub fn row(&self, y: u32) -> Option<&'a [u8]> {
        if y >= self.size.height {
            return None;
        }
        let start = y as usize * self.stride;
        Some(&self.data[start..start + self.size.width as usize])
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<u8> {
        if x >= self.size.width || y >= self.size.height {
            return None;
        }
        Some(self.data[y as usize * self.stride + x as usize])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayError {
    InvalidSurface(&'static str),
    Backend(String),
}

impl fmt::Display for DisplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSurface(reason) => write!(f, "invalid surface: {reason}"),
            Self::Backend(reason) => write!(f, "display backend error: {reason}"),
        }
    }
}

impl std::error::Error for DisplayError {}

/// A panel owner.
///
/// Implementations are expected to be single-owner objects: the compositor or
/// display daemon owns the panel, while applications receive this trait.
/// `present` must not expose vendor ioctls; it takes intent, not waveform data.
pub trait Display {
    fn info(&self) -> DisplayInfo;

    /// Presents a complete grayscale frame, with the regions that changed.
    ///
    /// Damage rectangles are in panel coordinates. When `mode` is `Full`, the
    /// backend refreshes the whole panel and may ignore `damage`.
    ///
    /// Backend obligations the caller relies on:
    /// * A backend that derives drive waveforms from gray-level transitions
    ///   must retain the previous frame's levels itself; `present` only
    ///   carries intent plus the new frame.
    /// * At entry, and after any error, cancellation, or skipped frame, the
    ///   physical pixel state must be treated as **unknown**. A backend must
    ///   never invent a previous level (e.g. assume white) to select a
    ///   waveform; recovery from unknown state is a backend INIT policy.
    /// * Returning `Ok` from `present` (or an atomic commit / flip
    ///   completing) does **not** mean the electrophoretic update finished.
    ///   Only [`Display::wait`] returning `Ok` after this present may be
    ///   treated as completion, and the presented buffer must not be reused
    ///   or mutated until then.
    fn present(
        &mut self,
        frame: Surface<'_>,
        damage: &[Rect],
        mode: RefreshMode,
    ) -> Result<(), DisplayError>;

    /// Completion fence for backends that return before the optical update
    /// finishes. The simulator and in-memory backends complete synchronously.
    fn wait(&mut self) -> Result<(), DisplayError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_rejects_bad_geometry() {
        let data = [0u8; 16];
        assert!(Surface::new(&data, Size::new(0, 4), 4).is_err());
        assert!(Surface::new(&data, Size::new(4, 4), 3).is_err());
        assert!(Surface::new(&data, Size::new(4, 4), 4).is_ok());
        assert!(Surface::new(&data, Size::new(4, 5), 4).is_err());
    }

    #[test]
    fn surface_honours_stride() {
        let data: Vec<u8> = (0..12).collect();
        let surface = Surface::new(&data, Size::new(2, 2), 6).unwrap();
        assert_eq!(surface.row(0), Some(&[0, 1][..]));
        assert_eq!(surface.row(1), Some(&[6, 7][..]));
        assert_eq!(surface.pixel(1, 1), Some(7));
        assert_eq!(surface.pixel(2, 1), None);
    }
}
