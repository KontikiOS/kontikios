//! Gray8 framebuffer and drawing primitives.

use font8x8::{UnicodeFonts, BASIC_FONTS};
use kon_hal::{Rect, Size, Surface};

use crate::damage::Damage;
use crate::dither::dither_pixel;

/// 8-bit grayscale framebuffer (0 = black, 255 = white).
///
/// Every public drawing operation records exactly the clipped rectangle it
/// touched. Applications that redraw only dirty widgets therefore produce
/// small partial-refresh regions instead of a full-screen update.
pub struct Framebuffer {
    size: Size,
    pixels: Vec<u8>,
    damage: Damage,
}

impl Framebuffer {
    pub fn new(size: Size) -> Self {
        Self {
            size,
            pixels: vec![255; size.area()],
            damage: Damage::default(),
        }
    }

    pub const fn size(&self) -> Size {
        self.size
    }

    pub const fn width(&self) -> u32 {
        self.size.width
    }

    pub const fn height(&self) -> u32 {
        self.size.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::from_size(self.size)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn surface(&self) -> Surface<'_> {
        Surface::new(&self.pixels, self.size, self.size.width as usize)
            .expect("framebuffer geometry is always valid")
    }

    pub fn pixel(&self, x: i32, y: i32) -> Option<u8> {
        if x < 0 || y < 0 || x >= self.size.width as i32 || y >= self.size.height as i32 {
            return None;
        }
        Some(self.pixels[y as usize * self.size.width as usize + x as usize])
    }

    /// Sets a single pixel and records it as damage.
    pub fn set_pixel(&mut self, x: i32, y: i32, shade: u8) -> bool {
        if self.put_pixel(x, y, shade) {
            self.damage.add(Rect::new(x, y, 1, 1));
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self, shade: u8) {
        self.pixels.fill(shade);
        self.damage.add(self.bounds());
    }

    pub fn fill_rect(&mut self, rect: Rect, shade: u8) {
        let clipped = rect.intersect(self.bounds());
        if clipped.is_empty() {
            return;
        }
        for y in clipped.y..clipped.bottom() {
            for x in clipped.x..clipped.right() {
                self.put_pixel(x, y, shade);
            }
        }
        self.damage.add(clipped);
    }

    /// Solid dither of a gray value: each output pixel becomes black or white
    /// according to a 4x4 Bayer threshold. Useful for 1-bit panel previews.
    pub fn fill_rect_dithered(&mut self, rect: Rect, shade: u8) {
        let clipped = rect.intersect(self.bounds());
        if clipped.is_empty() {
            return;
        }
        for y in clipped.y..clipped.bottom() {
            for x in clipped.x..clipped.right() {
                self.put_pixel(x, y, dither_pixel(x, y, shade));
            }
        }
        self.damage.add(clipped);
    }

    /// Draws an unfilled rectangle border. `thickness` is clamped to at least 1.
    pub fn stroke_rect(&mut self, rect: Rect, thickness: i32, shade: u8) {
        let clipped = rect.intersect(self.bounds());
        if clipped.is_empty() {
            return;
        }
        let t = thickness.max(1);
        self.fill_rect(Rect::new(clipped.x, clipped.y, clipped.width, t), shade);
        self.fill_rect(
            Rect::new(clipped.x, clipped.bottom() - t, clipped.width, t),
            shade,
        );
        self.fill_rect(Rect::new(clipped.x, clipped.y, t, clipped.height), shade);
        self.fill_rect(
            Rect::new(clipped.right() - t, clipped.y, t, clipped.height),
            shade,
        );
    }

    /// Draws ASCII text with the embedded 8x8 font. `scale` is an integer
    /// pixel multiplier; scale 3 yields 24px glyph cells.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, scale: u32, shade: u8) {
        let scale = scale.max(1);
        let cell = (8 * scale) as i32;
        let mut cursor_x = x;
        let mut cursor_y = y;

        for ch in text.chars() {
            if ch == '\n' {
                cursor_x = x;
                cursor_y += cell;
                continue;
            }
            let glyph = BASIC_FONTS
                .get(ch)
                .or_else(|| BASIC_FONTS.get('?'))
                .unwrap_or([0; 8]);
            let glyph_rect = Rect::new(cursor_x, cursor_y, cell, cell).intersect(self.bounds());
            if !glyph_rect.is_empty() {
                self.damage.add(glyph_rect);
            }

            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..8 {
                    if bits & (1 << col) == 0 {
                        continue;
                    }
                    let px = cursor_x + col * scale as i32;
                    let py = cursor_y + row as i32 * scale as i32;
                    for sy in 0..scale as i32 {
                        for sx in 0..scale as i32 {
                            self.put_pixel(px + sx, py + sy, shade);
                        }
                    }
                }
            }
            cursor_x += cell;
        }
    }

    pub fn draw_text_centered(&mut self, rect: Rect, text: &str, scale: u32, shade: u8) {
        let measured = measure_text(text, scale);
        let x = rect.x + (rect.width - measured.width as i32) / 2;
        let y = rect.y + (rect.height - measured.height as i32) / 2;
        self.draw_text(x, y, text, scale, shade);
    }

    pub fn damage(&self) -> &Damage {
        &self.damage
    }

    pub fn take_damage(&mut self) -> Damage {
        std::mem::take(&mut self.damage)
    }

    pub fn mark_all(&mut self) {
        self.damage.add(self.bounds());
    }

    fn put_pixel(&mut self, x: i32, y: i32, shade: u8) -> bool {
        if x < 0 || y < 0 || x >= self.size.width as i32 || y >= self.size.height as i32 {
            return false;
        }
        self.pixels[y as usize * self.size.width as usize + x as usize] = shade;
        true
    }
}

/// Bounding size of a single- or multi-line ASCII string.
pub fn measure_text(text: &str, scale: u32) -> Size {
    let scale = scale.max(1);
    let mut line_chars = 0usize;
    let mut max_chars = 0usize;
    let mut lines = 1usize;
    for ch in text.chars() {
        if ch == '\n' {
            max_chars = max_chars.max(line_chars);
            line_chars = 0;
            lines += 1;
        } else {
            line_chars += 1;
        }
    }
    max_chars = max_chars.max(line_chars);
    Size::new((max_chars as u32) * 8 * scale, (lines as u32) * 8 * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fb() -> Framebuffer {
        Framebuffer::new(Size::new(32, 16))
    }

    #[test]
    fn fills_are_clipped_and_damaged() {
        let mut fb = fb();
        fb.fill_rect(Rect::new(-10, -10, 20, 20), 0);
        assert_eq!(fb.pixel(0, 0), Some(0));
        assert_eq!(fb.pixel(10, 10), Some(255));
        assert_eq!(fb.damage().rects(), &[Rect::new(0, 0, 10, 10)]);

        fb.take_damage();
        fb.fill_rect(Rect::new(100, 100, 10, 10), 0);
        assert!(fb.damage().is_empty());
    }

    #[test]
    fn clear_marks_the_whole_frame() {
        let mut fb = fb();
        fb.clear(128);
        assert_eq!(fb.pixel(0, 0), Some(128));
        assert_eq!(fb.damage().rects(), &[Rect::new(0, 0, 32, 16)]);
    }

    #[test]
    fn text_draws_pixels_and_measures_correctly() {
        let mut fb = fb();
        fb.draw_text(0, 0, "Hi", 1, 0);
        assert!(fb.pixels().contains(&0));
        assert_eq!(measure_text("Hi", 2), Size::new(32, 16));
        assert_eq!(measure_text("A\nBC", 1), Size::new(16, 16));
        let damage = fb.take_damage();
        assert!(!damage.is_empty());
    }

    #[test]
    fn scaled_text_grows_cells() {
        let mut fb = Framebuffer::new(Size::new(64, 64));
        fb.draw_text(0, 0, "A", 3, 0);
        let damage = fb.take_damage();
        assert_eq!(damage.rects(), &[Rect::new(0, 0, 24, 24)]);
    }

    #[test]
    fn dithered_fill_uses_bayer_pattern() {
        let mut fb = Framebuffer::new(Size::new(4, 4));
        fb.fill_rect_dithered(fb.bounds(), 128);
        let pixels: Vec<u8> = (0..4)
            .flat_map(|y| (0..4).map(move |x| (x, y)))
            .filter_map(|(x, y)| fb.pixel(x, y))
            .collect();
        assert!(pixels.contains(&0));
        assert!(pixels.contains(&255));
    }
}
