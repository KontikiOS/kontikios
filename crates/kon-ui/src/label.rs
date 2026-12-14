//! A stateless text label with horizontal alignment.

use kon_hal::Rect;
use kon_render::{measure_text, Framebuffer};

use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone)]
pub struct Label {
    pub rect: Rect,
    pub text: String,
    pub scale: u32,
    pub align: Align,
    /// Overrides the theme text color when set.
    pub color: Option<u8>,
}

impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            rect: Rect::default(),
            text: text.into(),
            scale: 2,
            align: Align::Left,
            color: None,
        }
    }

    pub fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    pub fn with_scale(mut self, scale: u32) -> Self {
        self.scale = scale;
        self
    }

    pub fn with_align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    pub fn with_color(mut self, color: u8) -> Self {
        self.color = Some(color);
        self
    }

    pub fn draw(&self, fb: &mut Framebuffer, theme: &Theme) {
        let size = measure_text(&self.text, self.scale);
        let x = match self.align {
            Align::Left => self.rect.x,
            Align::Center => self.rect.x + (self.rect.width - size.width as i32) / 2,
            Align::Right => self.rect.right() - size.width as i32,
        };
        let y = self.rect.y + (self.rect.height - size.height as i32) / 2;
        fb.draw_text(
            x,
            y,
            &self.text,
            self.scale,
            self.color.unwrap_or(theme.text),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::Size;

    #[test]
    fn right_aligned_label_ends_at_the_rect_edge() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(Size::new(200, 40));
        let label = Label::new("12")
            .with_scale(2)
            .with_align(Align::Right)
            .with_rect(Rect::new(0, 0, 200, 40));
        label.draw(&mut fb, &theme);
        assert!(fb.damage().rects().iter().any(|rect| rect.right() == 200));
    }

    #[test]
    fn center_alignment_uses_half_the_width() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(Size::new(200, 40));
        let label = Label::new("AB")
            .with_scale(2)
            .with_align(Align::Center)
            .with_rect(Rect::new(0, 0, 200, 40));
        label.draw(&mut fb, &theme);
        assert!(fb.damage().rects().iter().any(|rect| rect.x == 84));
    }
}
