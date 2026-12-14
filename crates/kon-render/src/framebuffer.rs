//! Gray8 framebuffer and drawing primitives.

use kon_hal::{Rect, Size, Surface};

use crate::damage::Damage;
use crate::dither::dither_pixel;
use crate::font::{self, TextStyle};

/// 8-bit grayscale framebuffer (0 = black, 255 = white).
///
/// Every public drawing operation records exactly the clipped rectangle it
/// touched. A stack of clip rectangles lets widgets such as scroll views draw
/// unmodified content and still keep painting inside their viewport.
pub struct Framebuffer {
    size: Size,
    pixels: Vec<u8>,
    damage: Damage,
    clip: Vec<Rect>,
}

impl Framebuffer {
    pub fn new(size: Size) -> Self {
        let bounds = Rect::from_size(size);
        Self {
            size,
            pixels: vec![255; size.area()],
            damage: Damage::default(),
            clip: vec![bounds],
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

    /// Current clip rectangle (the panel bounds when no clip is pushed).
    pub fn clip(&self) -> Rect {
        self.clip.last().copied().unwrap_or_else(|| self.bounds())
    }

    /// Restricts subsequent drawing to `rect` until [`Self::pop_clip`].
    pub fn push_clip(&mut self, rect: Rect) {
        let clipped = rect.intersect(self.clip());
        self.clip.push(clipped);
    }

    /// Restores the previous clip rectangle. Popping the panel bounds is a
    /// no-op so malformed widget calls cannot disable clipping entirely.
    pub fn pop_clip(&mut self) {
        if self.clip.len() > 1 {
            self.clip.pop();
        }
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
        let area = self.clip();
        if area.is_empty() {
            return;
        }
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                self.put_pixel(x, y, shade);
            }
        }
        self.damage.add(area);
    }

    pub fn fill_rect(&mut self, rect: Rect, shade: u8) {
        let Some(clipped) = self.visible_rect(rect) else {
            return;
        };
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
        let Some(clipped) = self.visible_rect(rect) else {
            return;
        };
        for y in clipped.y..clipped.bottom() {
            for x in clipped.x..clipped.right() {
                self.put_pixel(x, y, dither_pixel(x, y, shade));
            }
        }
        self.damage.add(clipped);
    }

    /// Draws an unfilled rectangle border. `thickness` is clamped to at least 1.
    pub fn stroke_rect(&mut self, rect: Rect, thickness: i32, shade: u8) {
        let Some(clipped) = self.visible_rect(rect) else {
            return;
        };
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

    /// Draws a straight line with a square brush of `thickness` pixels.
    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, shade: u8) {
        let t = thickness.max(1);
        let bounds = Rect::new(
            x0.min(x1) - t / 2,
            y0.min(y1) - t / 2,
            (x0 - x1).abs() + t,
            (y0 - y1).abs() + t,
        );
        let Some(clipped) = self.visible_rect(bounds) else {
            return;
        };

        let mut x = x0;
        let mut y = y0;
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            for oy in 0..t {
                for ox in 0..t {
                    self.put_pixel(x - t / 2 + ox, y - t / 2 + oy, shade);
                }
            }
            if x == x1 && y == y1 {
                break;
            }
            let twice = 2 * error;
            if twice >= dy {
                error += dy;
                x += sx;
            }
            if twice <= dx {
                error += dx;
                y += sy;
            }
        }
        self.damage.add(clipped);
    }

    /// Filled circle centered on `(cx, cy)`.
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, shade: u8) {
        if radius < 0 {
            return;
        }
        let bounds = Rect::new(cx - radius, cy - radius, radius * 2 + 1, radius * 2 + 1);
        let Some(clipped) = self.visible_rect(bounds) else {
            return;
        };
        let r2 = radius * radius;
        for y in clipped.y..clipped.bottom() {
            let dy = y - cy;
            let remaining = r2 - dy * dy;
            if remaining < 0 {
                continue;
            }
            let dx = (remaining as f64).sqrt() as i32;
            for x in (cx - dx).max(clipped.x)..=(cx + dx).min(clipped.right() - 1) {
                self.put_pixel(x, y, shade);
            }
        }
        self.damage.add(clipped);
    }

    /// Draws text with the bundled TrueType fonts. `scale`-style integer cells
    /// are gone; pass a [`TextStyle`] with a pixel size instead. Newlines start
    /// a new line at the original `x`.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, style: TextStyle, shade: u8) {
        let line_height = font::line_height(style);
        for (index, line) in text.split('\n').enumerate() {
            let baseline = y + index as i32 * line_height + font::ascent(style);
            font::draw_line(self, x as f32, baseline, line, style, shade);
        }
    }

    pub fn draw_text_centered(&mut self, rect: Rect, text: &str, style: TextStyle, shade: u8) {
        let measured = measure_text(text, style);
        let x = rect.x + (rect.width - measured.width as i32) / 2;
        let y = rect.y + (rect.height - measured.height as i32) / 2;
        self.draw_text(x, y, text, style, shade);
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

    pub(crate) fn visible_rect(&self, rect: Rect) -> Option<Rect> {
        let clipped = rect.intersect(self.bounds()).intersect(self.clip());
        (!clipped.is_empty()).then_some(clipped)
    }

    pub(crate) fn add_damage(&mut self, rect: Rect) {
        self.damage.add(rect);
    }

    pub(crate) fn blend_pixel(&mut self, x: i32, y: i32, shade: u8, coverage: u8) {
        if x < 0
            || y < 0
            || x >= self.size.width as i32
            || y >= self.size.height as i32
            || !self.clip().contains(kon_hal::Point::new(x, y))
        {
            return;
        }
        let index = y as usize * self.size.width as usize + x as usize;
        let old = self.pixels[index] as i32;
        let ink = shade as i32;
        let alpha = coverage as i32;
        self.pixels[index] = ((old * (255 - alpha) + ink * alpha + 127) / 255) as u8;
    }

    fn put_pixel(&mut self, x: i32, y: i32, shade: u8) -> bool {
        if x < 0
            || y < 0
            || x >= self.size.width as i32
            || y >= self.size.height as i32
            || !self.clip().contains(kon_hal::Point::new(x, y))
        {
            return false;
        }
        self.pixels[y as usize * self.size.width as usize + x as usize] = shade;
        true
    }
}

/// Bounding size of a single- or multi-line string in the given style.
pub fn measure_text(text: &str, style: TextStyle) -> Size {
    font::measure(style, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fb() -> Framebuffer {
        Framebuffer::new(Size::new(64, 32))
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
        assert_eq!(fb.damage().rects(), &[Rect::new(0, 0, 64, 32)]);
    }

    #[test]
    fn text_draws_pixels_and_measures_correctly() {
        let style = TextStyle::sans(16);
        let mut fb = Framebuffer::new(Size::new(160, 80));
        fb.draw_text(0, 0, "Hi", style, 0);
        assert!(fb.pixels().contains(&0));
        assert!(fb.pixels().iter().any(|pixel| *pixel > 0 && *pixel < 255));
        assert!(measure_text("Hi", style).width > 0);
        assert_eq!(
            measure_text("Hi", style).height as i32,
            font::line_height(style)
        );
        let damage = fb.take_damage();
        assert!(!damage.is_empty());
    }

    #[test]
    fn cyrillic_text_is_rasterized_not_replaced_by_boxes() {
        let style = TextStyle::serif(32);
        let mut derived = Framebuffer::new(Size::new(300, 80));
        derived.draw_text(0, 0, "Привет", style, 10);
        let mut boxes = Framebuffer::new(Size::new(300, 80));
        boxes.draw_text(0, 0, "??????", style, 10);
        assert_ne!(derived.pixels(), boxes.pixels());
        assert!(derived.pixels().iter().any(|pixel| *pixel < 200));
    }

    #[test]
    fn clip_stack_limits_pixels_and_damage() {
        let mut fb = fb();
        fb.push_clip(Rect::new(10, 10, 20, 10));
        fb.fill_rect(Rect::new(0, 0, 64, 32), 0);
        assert_eq!(fb.pixel(9, 10), Some(255));
        assert_eq!(fb.pixel(10, 10), Some(0));
        assert_eq!(fb.damage().rects(), &[Rect::new(10, 10, 20, 10)]);
        fb.take_damage();
        fb.fill_rect(Rect::new(30, 10, 10, 10), 0);
        assert!(fb.damage().is_empty());
        fb.pop_clip();
        fb.fill_rect(Rect::new(30, 10, 10, 10), 0);
        assert_eq!(fb.damage().rects(), &[Rect::new(30, 10, 10, 10)]);
        fb.pop_clip();
        assert_eq!(fb.clip(), fb.bounds());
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
