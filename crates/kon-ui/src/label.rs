//! A stateless text label with horizontal alignment.

use kon_hal::Rect;
use kon_render::{measure_text, Framebuffer, TextStyle};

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
    pub style: TextStyle,
    pub align: Align,
    /// Overrides the theme text color when set.
    pub color: Option<u8>,
}

impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            rect: Rect::default(),
            text: text.into(),
            style: TextStyle::sans(30),
            align: Align::Left,
            color: None,
        }
    }

    pub fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    pub fn with_style(mut self, style: TextStyle) -> Self {
        self.style = style;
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
        let size = measure_text(&self.text, self.style);
        let x = match self.align {
            Align::Left => self.rect.x,
            Align::Center => self.rect.x + (self.rect.width - size.width as i32) / 2,
            Align::Right => self.rect.right() - size.width as i32,
        };
        let y = self.rect.y + (self.rect.height - size.height as i32) / 2;
        // Text must stay inside the label rect (Button clips the same way);
        // unclipped spills would paint over neighbours in the persistent
        // framebuffer and enter their damage.
        fb.push_clip(self.rect);
        fb.draw_text(
            x,
            y,
            &self.text,
            self.style,
            self.color.unwrap_or(theme.text),
        );
        fb.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::Size;

    #[test]
    fn right_aligned_label_ends_at_the_rect_edge() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(Size::new(240, 60));
        let label = Label::new("12")
            .with_style(theme.body)
            .with_align(Align::Right)
            .with_rect(Rect::new(0, 0, 240, 60));
        label.draw(&mut fb, &theme);
        let measured = measure_text("12", theme.body).width as i32;
        assert!(fb
            .damage()
            .rects()
            .iter()
            .all(|rect| rect.x >= 240 - measured && rect.right() <= 240));
    }

    #[test]
    fn center_alignment_keeps_text_inside_the_rect() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(Size::new(240, 60));
        let label = Label::new("AB")
            .with_style(theme.body)
            .with_align(Align::Center)
            .with_rect(Rect::new(0, 0, 240, 60));
        label.draw(&mut fb, &theme);
        let measured = measure_text("AB", theme.body).width as i32;
        let left = (240 - measured) / 2;
        let damage_left = fb.damage().rects().iter().map(|rect| rect.x).min().unwrap();
        assert!((damage_left - left).abs() <= 4);
    }
}
