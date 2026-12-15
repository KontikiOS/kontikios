//! TrueType font rasterization and metric helpers.
//!
//! Two bundled families (DejaVu Sans and DejaVu Serif, regular and bold) cover
//! Latin, Cyrillic, Greek and common punctuation without depending on system
//! fonts. Glyph bitmaps are rasterized with `fontdue` and cached per thread so
//! repeated draws of the same character cost only a lookup.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use fontdue::{Font, FontSettings, LineMetrics, Metrics};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontFamily {
    Sans,
    Serif,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontWeight {
    Regular,
    Bold,
}

/// Fully resolved text style: family, weight and pixel size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextStyle {
    pub family: FontFamily,
    pub weight: FontWeight,
    pub size: u16,
}

impl TextStyle {
    pub const fn new(family: FontFamily, weight: FontWeight, size: u16) -> Self {
        Self {
            family,
            weight,
            size,
        }
    }

    pub const fn sans(size: u16) -> Self {
        Self::new(FontFamily::Sans, FontWeight::Regular, size)
    }

    pub const fn sans_bold(size: u16) -> Self {
        Self::new(FontFamily::Sans, FontWeight::Bold, size)
    }

    pub const fn serif(size: u16) -> Self {
        Self::new(FontFamily::Serif, FontWeight::Regular, size)
    }

    pub const fn serif_bold(size: u16) -> Self {
        Self::new(FontFamily::Serif, FontWeight::Bold, size)
    }

    /// Raster size in pixels, clamped to `[1, MAX_PX]`. The upper bound
    /// keeps a hostile or buggy `TextStyle { size: u16::MAX }` from
    /// attempting multi-gigabyte glyph allocations; 512 px is far above any
    /// panel text size (panel height is 1404).
    pub(crate) fn px(self) -> f32 {
        self.size.clamp(1, MAX_TEXT_PX) as f32
    }
}

struct FontSet {
    sans_regular: Font,
    sans_bold: Font,
    serif_regular: Font,
    serif_bold: Font,
}

impl FontSet {
    fn load() -> Self {
        let settings = FontSettings::default();
        let load = |bytes: &[u8], name: &str| {
            Font::from_bytes(bytes, settings).unwrap_or_else(|error| {
                panic!("bundled font {name} failed to parse: {error}");
            })
        };
        Self {
            sans_regular: load(include_bytes!("../fonts/DejaVuSans.ttf"), "DejaVuSans"),
            sans_bold: load(
                include_bytes!("../fonts/DejaVuSans-Bold.ttf"),
                "DejaVuSans-Bold",
            ),
            serif_regular: load(include_bytes!("../fonts/DejaVuSerif.ttf"), "DejaVuSerif"),
            serif_bold: load(
                include_bytes!("../fonts/DejaVuSerif-Bold.ttf"),
                "DejaVuSerif-Bold",
            ),
        }
    }

    fn get(&self, style: TextStyle) -> &Font {
        match (style.family, style.weight) {
            (FontFamily::Sans, FontWeight::Regular) => &self.sans_regular,
            (FontFamily::Sans, FontWeight::Bold) => &self.sans_bold,
            (FontFamily::Serif, FontWeight::Regular) => &self.serif_regular,
            (FontFamily::Serif, FontWeight::Bold) => &self.serif_bold,
        }
    }
}

fn fonts() -> &'static FontSet {
    static FONTS: OnceLock<FontSet> = OnceLock::new();
    FONTS.get_or_init(FontSet::load)
}

fn line_metrics(style: TextStyle) -> LineMetrics {
    fonts()
        .get(style)
        .horizontal_line_metrics(style.px())
        .unwrap_or_else(|| LineMetrics {
            ascent: style.px() * 0.8,
            descent: -style.px() * 0.2,
            line_gap: 0.0,
            new_line_size: style.px(),
        })
}

/// Distance from the top of a line box to its baseline, in whole pixels.
pub fn ascent(style: TextStyle) -> i32 {
    line_metrics(style).ascent.ceil() as i32
}

/// Height of one line box, in whole pixels.
pub fn line_height(style: TextStyle) -> i32 {
    let metrics = line_metrics(style);
    (metrics.ascent - metrics.descent + metrics.line_gap)
        .ceil()
        .max(1.0) as i32
}

pub(crate) struct Glyph {
    pub(crate) metrics: Metrics,
    pub(crate) coverage: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    style: TextStyle,
    ch: char,
}

/// Hard upper bound for clamped text size (see `TextStyle::px`).
pub(crate) const MAX_TEXT_PX: u16 = 512;

/// Maximum cached glyphs per thread. The cache is insert-only by design
/// (rasterization is the expensive part), but a long-lived reader rendering
/// many sizes/scripts must not grow it without bound: past the cap the whole
/// cache is dropped and rebuilt (simple, predictable eviction at this scale).
const MAX_CACHED_GLYPHS: usize = 8192;

thread_local! {
    static GLYPH_CACHE: RefCell<HashMap<GlyphKey, Rc<Glyph>>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn glyph(style: TextStyle, ch: char) -> Rc<Glyph> {
    let key = GlyphKey { style, ch };
    if let Some(found) = GLYPH_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return found;
    }
    let (metrics, coverage) = fonts().get(style).rasterize(ch, style.px());
    let glyph = Rc::new(Glyph { metrics, coverage });
    GLYPH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= MAX_CACHED_GLYPHS {
            cache.clear();
        }
        cache.insert(key, glyph.clone());
    });
    glyph
}

fn advance(style: TextStyle, ch: char) -> f32 {
    fonts().get(style).metrics(ch, style.px()).advance_width
}

fn kern(style: TextStyle, left: char, right: char) -> f32 {
    fonts()
        .get(style)
        .horizontal_kern(left, right, style.px())
        .unwrap_or(0.0)
}

/// Advance width of one line, including horizontal kerning pairs.
pub fn line_width(style: TextStyle, text: &str) -> u32 {
    let mut width = 0.0f32;
    let mut previous = None;
    for ch in text.chars() {
        if let Some(left) = previous {
            width += kern(style, left, ch);
        }
        width += advance(style, ch);
        previous = Some(ch);
    }
    width.ceil().max(0.0) as u32
}

/// Measures a single- or multi-line string. Height is `lines * line_height`.
pub fn measure(style: TextStyle, text: &str) -> kon_hal::Size {
    let mut max_width = 0u32;
    for line in text.split('\n') {
        max_width = max_width.max(line_width(style, line));
    }
    let lines = text.split('\n').count() as u32;
    kon_hal::Size::new(max_width, lines * line_height(style) as u32)
}

/// Draws a single line at `(pen_x, baseline)` and returns its advance.
pub(crate) fn draw_line(
    fb: &mut crate::Framebuffer,
    pen_x: f32,
    baseline: i32,
    text: &str,
    style: TextStyle,
    shade: u8,
) -> f32 {
    let mut pen = pen_x;
    let mut previous = None;
    for ch in text.chars() {
        if let Some(left) = previous {
            pen += kern(style, left, ch);
        }
        let glyph = glyph(style, ch);
        let metrics = glyph.metrics;
        if metrics.width > 0 && metrics.height > 0 {
            let glyph_x = pen.round() as i32 + metrics.xmin;
            let glyph_y = baseline - metrics.ymin - metrics.height as i32;
            let rect = kon_hal::Rect::new(
                glyph_x,
                glyph_y,
                metrics.width as i32,
                metrics.height as i32,
            );
            if let Some(clip) = fb.visible_rect(rect) {
                let left = glyph_x;
                let top = glyph_y;
                for row in 0..metrics.height {
                    let py = top + row as i32;
                    if py < clip.y || py >= clip.bottom() {
                        continue;
                    }
                    let offset = row * metrics.width;
                    for col in 0..metrics.width {
                        let coverage = glyph.coverage[offset + col];
                        if coverage == 0 {
                            continue;
                        }
                        let px = left + col as i32;
                        if px < clip.x || px >= clip.right() {
                            continue;
                        }
                        fb.blend_pixel(px, py, shade, coverage);
                    }
                }
                fb.add_damage(clip);
            }
        }
        pen += metrics.advance_width;
        previous = Some(ch);
    }
    pen - pen_x
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::Size;

    #[test]
    fn unicode_cyrillic_text_has_positive_metrics() {
        let style = TextStyle::sans(32);
        let latin = measure(style, "Hello");
        let cyrillic = measure(style, "Привет, мир!");
        assert!(latin.width > 0);
        assert!(cyrillic.width > latin.width);
        assert_eq!(latin.height, line_height(style) as u32);
        assert_eq!(measure(style, "A\nB").height, 2 * line_height(style) as u32);
        assert!(line_height(style) > 30);
    }

    #[test]
    fn empty_text_measures_one_line_tall_and_zero_wide() {
        let style = TextStyle::serif(40);
        assert_eq!(measure(style, ""), Size::new(0, line_height(style) as u32));
    }

    #[test]
    fn serif_and_bold_styles_differ_in_width() {
        let regular = TextStyle::sans(36);
        let bold = TextStyle::sans_bold(36);
        let serif = TextStyle::serif(36);
        let text = "Тихая страница";
        let regular_width = measure(regular, text).width;
        assert!(measure(bold, text).width > regular_width);
        assert_ne!(glyph(serif, 'A').coverage, glyph(regular, 'A').coverage);
    }
}
