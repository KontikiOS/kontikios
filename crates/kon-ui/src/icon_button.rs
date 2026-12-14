//! A compact icon-and-label button used for navigation and app tiles.

use kon_hal::{Rect, TouchEvent};
use kon_render::{measure_text, Framebuffer};

use crate::button::{ButtonEvent, ButtonStyle};
use crate::capture::{PressCapture, PressEvent};
use crate::icon::Icon;
use crate::theme::Theme;

#[derive(Debug, Clone)]
pub struct IconButton {
    pub rect: Rect,
    pub icon: Icon,
    pub label: String,
    pub style: ButtonStyle,
    pub selected: bool,
    pub enabled: bool,
    capture: PressCapture,
}

impl IconButton {
    pub fn new(icon: Icon, label: impl Into<String>, style: ButtonStyle) -> Self {
        Self {
            rect: Rect::default(),
            icon,
            label: label.into(),
            style,
            selected: false,
            enabled: true,
            capture: PressCapture::default(),
        }
    }

    pub fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub const fn is_pressed(&self) -> bool {
        self.capture.is_pressed()
    }

    pub fn handle(&mut self, event: TouchEvent) -> ButtonEvent {
        match self.capture.handle(self.rect, self.enabled, event) {
            PressEvent::Ignored => ButtonEvent::Ignored,
            PressEvent::Changed => ButtonEvent::Changed,
            PressEvent::Clicked => ButtonEvent::Clicked,
        }
    }

    pub fn draw(&self, fb: &mut Framebuffer, theme: &Theme) {
        let (background, foreground, border) = if !self.enabled {
            (theme.surface, theme.muted, theme.muted)
        } else if self.is_pressed() {
            (theme.accent, theme.on_accent, theme.accent)
        } else {
            match self.style {
                ButtonStyle::Filled => (theme.accent, theme.on_accent, theme.accent),
                ButtonStyle::Outline if self.selected => (theme.surface, theme.text, theme.accent),
                ButtonStyle::Outline => (theme.background, theme.text, theme.border),
            }
        };

        fb.fill_rect(self.rect, background);
        fb.stroke_rect(self.rect, if self.selected { 4 } else { 3 }, border);
        if self.selected && !self.is_pressed() {
            fb.fill_rect(
                Rect::new(self.rect.x, self.rect.bottom() - 8, self.rect.width, 8),
                theme.accent,
            );
        }
        fb.push_clip(self.rect);

        let has_label = !self.label.is_empty();
        let label_height = if has_label {
            measure_text("Ag", theme.caption).height as i32
        } else {
            0
        };
        let inner = self.rect.inset(10);
        let icon_area = if has_label {
            Rect::new(
                inner.x,
                inner.y,
                inner.width,
                (inner.height - label_height - 6).max(0),
            )
        } else {
            inner
        };
        let icon_side = icon_area.width.min(icon_area.height).max(16);
        let icon_rect = Rect::new(
            icon_area.x + (icon_area.width - icon_side) / 2,
            icon_area.y + (icon_area.height - icon_side) / 2,
            icon_side,
            icon_side,
        );
        self.icon.draw(fb, icon_rect, foreground);

        if has_label {
            let label_rect = Rect::new(inner.x, icon_area.bottom() + 6, inner.width, label_height);
            fb.draw_text_centered(label_rect, &self.label, theme.caption, foreground);
        }
        fb.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::TouchPhase;

    fn touch(phase: TouchPhase, x: i32, y: i32) -> TouchEvent {
        TouchEvent { id: 2, phase, x, y }
    }

    #[test]
    fn icon_button_reports_press_changes_and_click() {
        let mut button = IconButton::new(Icon::Home, "Home", ButtonStyle::Outline)
            .with_rect(Rect::new(10, 10, 120, 90));
        assert_eq!(
            button.handle(touch(TouchPhase::Down, 20, 20)),
            ButtonEvent::Changed
        );
        assert!(button.is_pressed());
        assert_eq!(
            button.handle(touch(TouchPhase::Up, 20, 20)),
            ButtonEvent::Clicked
        );
        assert!(!button.is_pressed());
    }

    #[test]
    fn selected_icon_button_draws_inside_its_rect() {
        let theme = Theme::default();
        let mut fb = kon_render::Framebuffer::new(kon_hal::Size::new(160, 120));
        let button = IconButton::new(Icon::Settings, "Settings", ButtonStyle::Outline)
            .with_rect(Rect::new(20, 10, 120, 100))
            .with_selected(true);
        button.draw(&mut fb, &theme);
        let damage = fb.damage().rects();
        assert!(!damage.is_empty());
        assert!(damage
            .iter()
            .all(|rect| rect.x >= 20 && rect.right() <= 140));
    }
}
