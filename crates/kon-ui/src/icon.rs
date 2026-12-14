//! Pixel-grid icons drawn with framebuffer primitives.

use kon_hal::Rect;
use kon_render::Framebuffer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Back,
    Home,
    Library,
    Apps,
    Settings,
    Reader,
    Book,
    Light,
    Check,
    Close,
    Prev,
    Next,
}

impl Icon {
    /// Draws the icon centered inside `rect`, using a 24x24 design grid.
    pub fn draw(self, fb: &mut Framebuffer, rect: Rect, shade: u8) {
        let scale = (rect.width.min(rect.height) / 24).max(1);
        let size = 24 * scale;
        let ox = rect.x + (rect.width - size) / 2;
        let oy = rect.y + (rect.height - size) / 2;
        let p = |x: i32, y: i32| (ox + x * scale, oy + y * scale);
        let line = |fb: &mut Framebuffer, a: (i32, i32), b: (i32, i32)| {
            let (x0, y0) = p(a.0, a.1);
            let (x1, y1) = p(b.0, b.1);
            fb.draw_line(x0, y0, x1, y1, scale, shade);
        };
        let fill = |fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32| {
            let (px, py) = p(x, y);
            fb.fill_rect(Rect::new(px, py, w * scale, h * scale), shade);
        };

        match self {
            Self::Back => {
                line(fb, (19, 12), (5, 12));
                line(fb, (5, 12), (11, 6));
                line(fb, (5, 12), (11, 18));
            }
            Self::Prev => {
                line(fb, (15, 5), (8, 12));
                line(fb, (8, 12), (15, 19));
            }
            Self::Next => {
                line(fb, (9, 5), (16, 12));
                line(fb, (16, 12), (9, 19));
            }
            Self::Home => {
                line(fb, (3, 12), (12, 4));
                line(fb, (12, 4), (21, 12));
                line(fb, (6, 12), (6, 20));
                line(fb, (18, 12), (18, 20));
                line(fb, (6, 20), (18, 20));
                fill(fb, 10, 14, 4, 6);
            }
            Self::Library | Self::Book | Self::Reader => {
                // Three book spines; the reader icon marks the open page.
                if self == Self::Reader {
                    line(fb, (4, 6), (4, 19));
                    line(fb, (4, 19), (20, 19));
                    line(fb, (20, 6), (20, 19));
                    line(fb, (4, 6), (11, 8));
                    line(fb, (11, 8), (20, 6));
                    line(fb, (12, 8), (12, 19));
                } else {
                    fill(fb, 4, 4, 4, 16);
                    fill(fb, 10, 6, 4, 14);
                    fill(fb, 16, 4, 4, 16);
                }
            }
            Self::Apps => {
                fill(fb, 4, 4, 7, 7);
                fill(fb, 13, 4, 7, 7);
                fill(fb, 4, 13, 7, 7);
                fill(fb, 13, 13, 7, 7);
            }
            Self::Settings => {
                line(fb, (5, 5), (5, 19));
                line(fb, (12, 5), (12, 19));
                line(fb, (19, 5), (19, 19));
                fill(fb, 3, 14, 4, 4);
                fill(fb, 10, 7, 4, 4);
                fill(fb, 17, 12, 4, 4);
            }
            Self::Light => {
                fill(fb, 9, 9, 6, 6);
                line(fb, (12, 2), (12, 5));
                line(fb, (12, 19), (12, 22));
                line(fb, (2, 12), (5, 12));
                line(fb, (19, 12), (22, 12));
                line(fb, (5, 5), (7, 7));
                line(fb, (17, 17), (19, 19));
                line(fb, (19, 5), (17, 7));
                line(fb, (7, 17), (5, 19));
            }
            Self::Check => {
                line(fb, (4, 12), (10, 18));
                line(fb, (10, 18), (20, 6));
            }
            Self::Close => {
                line(fb, (5, 5), (19, 19));
                line(fb, (19, 5), (5, 19));
            }
        }
    }
}
