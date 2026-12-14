//! Ordered dithering to a 1-bit bitmap.
//!
//! Some E-Ink controllers consume 1-bit or 2-bit data. The renderer stays on
//! `Gray8`; this module is the explicit conversion step, with a 4x4 Bayer
//! matrix so the conversion is deterministic and testable.

use crate::framebuffer::Framebuffer;

const BAYER4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Threshold for the given module position, as a 0..=255 gray value.
pub fn bayer_threshold(x: i32, y: i32) -> u8 {
    let value = BAYER4[y.rem_euclid(4) as usize][x.rem_euclid(4) as usize];
    value * 16 + 8
}

/// Packed 1-bit image. Bit 1 means white (paper), 0 means black (ink).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonoBitmap {
    width: u32,
    height: u32,
    stride: usize,
    data: Vec<u8>,
}

impl MonoBitmap {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn stride(&self) -> usize {
        self.stride
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<bool> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let byte = self.data[y as usize * self.stride + (x / 8) as usize];
        Some(byte & (1 << (x % 8)) != 0)
    }
}

pub fn dither_to_mono(source: &Framebuffer) -> MonoBitmap {
    let width = source.width();
    let height = source.height();
    let stride = width.div_ceil(8) as usize;
    let mut data = vec![0u8; stride * height as usize];

    for y in 0..height {
        for x in 0..width {
            let gray = source.pixel(x as i32, y as i32).unwrap_or(255);
            if gray > bayer_threshold(x as i32, y as i32) {
                data[y as usize * stride + (x / 8) as usize] |= 1 << (x % 8);
            }
        }
    }

    MonoBitmap {
        width,
        height,
        stride,
        data,
    }
}

/// Helper for a dithered solid fill value.
pub(crate) fn dither_pixel(x: i32, y: i32, shade: u8) -> u8 {
    if shade > bayer_threshold(x, y) {
        255
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::Size;

    #[test]
    fn dithering_is_deterministic_and_extreme_values_are_stable() {
        let mut fb = Framebuffer::new(Size::new(8, 8));
        fb.clear(255);
        let white = dither_to_mono(&fb);
        assert!((0..8).all(|x| white.pixel(x, 0) == Some(true)));

        fb.clear(0);
        let black = dither_to_mono(&fb);
        assert!((0..8).all(|x| black.pixel(x, 0) == Some(false)));
    }

    #[test]
    fn mid_gray_produces_mixed_pixels() {
        let mut fb = Framebuffer::new(Size::new(8, 8));
        fb.clear(128);
        let mono = dither_to_mono(&fb);
        let black = (0..8)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .filter(|&(x, y)| mono.pixel(x, y) == Some(false))
            .count();
        assert!((1..63).contains(&black));
        assert_eq!(mono.stride(), 1);
    }

    #[test]
    fn threshold_wraps_with_the_tile() {
        assert_eq!(bayer_threshold(0, 0), bayer_threshold(4, 8));
        assert_ne!(bayer_threshold(0, 0), bayer_threshold(1, 0));
    }
}
