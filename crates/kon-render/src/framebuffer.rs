//! Gray8 framebuffer and drawing primitives.

use kon_hal::{DisplayError, Rect, Size, Surface};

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
    /// Creates a framebuffer initially filled with white (255). That is a
    /// logical-canvas initialisation only: it is **not** a claim that the
    /// physical panel is white. Backends must treat the entry pixel state as
    /// unknown (see the `kon-hal` `Display::present` contract).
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

    /// Borrows the pixels as a [`Surface`]. Fails instead of panicking for a
    /// degenerate (zero-area) framebuffer.
    pub fn surface(&self) -> Result<Surface<'_>, DisplayError> {
        Surface::new(&self.pixels, self.size, self.size.width as usize)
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
    ///
    /// Edges are those of the *original* rect, clipped per fill: a partially
    /// offscreen rect never gains a spurious border along the panel/clip edge.
    pub fn stroke_rect(&mut self, rect: Rect, thickness: i32, shade: u8) {
        if rect.is_empty() {
            return;
        }
        let t = thickness.max(1);
        self.fill_rect(Rect::new(rect.x, rect.y, rect.width, t), shade);
        self.fill_rect(Rect::new(rect.x, rect.bottom() - t, rect.width, t), shade);
        self.fill_rect(Rect::new(rect.x, rect.y, t, rect.height), shade);
        self.fill_rect(Rect::new(rect.right() - t, rect.y, t, rect.height), shade);
    }

    /// Draws a straight line with a square brush of `thickness` pixels.
    ///
    /// Coordinates are i32 but all intermediate math is i64/saturating, so
    /// extreme endpoints clip instead of overflowing. Thickness is clamped
    /// to `[1, 1024]` so a hostile size cannot force an unbounded brush loop.
    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, shade: u8) {
        let t = thickness.clamp(1, 1024);
        let half = (t / 2) as i64;
        let width = (x0 as i64 - x1 as i64).abs() + t as i64;
        let height = (y0 as i64 - y1 as i64).abs() + t as i64;
        let bounds = Rect::new(
            (x0.min(x1) as i64 - half).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            (y0.min(y1) as i64 - half).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            width.min(i32::MAX as i64) as i32,
            height.min(i32::MAX as i64) as i32,
        );
        let Some(clipped) = self.visible_rect(bounds) else {
            return;
        };

        let (mut x, mut y) = (x0 as i64, y0 as i64);
        let dx = (x1 as i64 - x0 as i64).abs();
        let sx: i64 = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 as i64 - y0 as i64).abs();
        let sy: i64 = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            for oy in 0..t as i64 {
                for ox in 0..t as i64 {
                    self.put_pixel(
                        (x - half + ox).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                        (y - half + oy).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                        shade,
                    );
                }
            }
            if x == x1 as i64 && y == y1 as i64 {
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
    ///
    /// Radius is clamped to a panel-scale bound and all distance math is
    /// i64, so extreme centers/radii clip instead of overflowing.
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, shade: u8) {
        if radius < 0 {
            return;
        }
        let radius = radius.min(16384) as i64;
        let (cx, cy) = (cx as i64, cy as i64);
        let bounds = Rect::new(
            (cx - radius).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            (cy - radius).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            (2 * radius + 1).min(i32::MAX as i64) as i32,
            (2 * radius + 1).min(i32::MAX as i64) as i32,
        );
        let Some(clipped) = self.visible_rect(bounds) else {
            return;
        };
        let r2 = radius * radius;
        for y in clipped.y..clipped.bottom() {
            let dy = y as i64 - cy;
            let remaining = r2 - dy * dy;
            if remaining < 0 {
                continue;
            }
            let dx = (remaining as f64).sqrt() as i64;
            let x_lo = (cx - dx)
                .max(clipped.x as i64)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            let x_hi = (cx + dx)
                .min(clipped.right() as i64 - 1)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            for x in x_lo..=x_hi {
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
            let baseline = y
                .saturating_add((index as i32).saturating_mul(line_height))
                .saturating_add(font::ascent(style));
            font::draw_line(self, x as f32, baseline, line, style, shade);
        }
    }

    pub fn draw_text_centered(&mut self, rect: Rect, text: &str, style: TextStyle, shade: u8) {
        let measured = measure_text(text, style);
        let x = (rect.x as i64 + (rect.width as i64 - measured.width as i64) / 2)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        let y = (rect.y as i64 + (rect.height as i64 - measured.height as i64) / 2)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        // Centered text wider/taller than the rect clips to the rect instead
        // of spilling into neighbouring widgets' damage.
        self.push_clip(rect);
        self.draw_text(x, y, text, style, shade);
        self.pop_clip();
    }

    pub fn damage(&self) -> &Damage {
        &self.damage
    }

    pub fn take_damage(&mut self) -> Damage {
        std::mem::take(&mut self.damage)
    }

    /// Puts previously taken damage back, for backends that failed to present
    /// it. Restored rects merge with damage recorded since (the damage list
    /// only ever grows/shrinks to supersets, never loses coverage).
    pub fn restore_damage(&mut self, damage: &Damage) {
        self.damage.extend(damage.rects().iter().copied());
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
