//! A retained touch button with explicit redraw reporting.

use kon_hal::{Rect, TouchEvent, TouchPhase};
use kon_render::Framebuffer;

use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    /// High-emphasis action: dark plate with light text.
    Filled,
    /// Low-emphasis action: paper background with a visible border.
    Outline,
}

/// Result of feeding one touch event to a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEvent {
    /// Event was not for this button, or changed nothing.
    Ignored,
    /// Visual state changed; redraw this button only.
    Changed,
    /// The touch completed inside the button; redraw and run the action.
    Clicked,
}

#[derive(Debug, Clone)]
pub struct Button {
    pub rect: Rect,
    pub label: String,
    pub style: ButtonStyle,
    pub enabled: bool,
    pressed: bool,
    pointer: Option<u32>,
}

impl Button {
    pub fn new(label: impl Into<String>, style: ButtonStyle) -> Self {
        Self {
            rect: Rect::default(),
            label: label.into(),
            style,
            enabled: true,
            pressed: false,
            pointer: None,
        }
    }

    pub fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    pub const fn is_pressed(&self) -> bool {
        self.pressed
    }

    /// Handles one contact. A press captures the pointer id, so a finger that
    /// slides off the button cancels the activation.
    pub fn handle(&mut self, event: TouchEvent) -> ButtonEvent {
        if !self.enabled {
            return ButtonEvent::Ignored;
        }

        match event.phase {
            TouchPhase::Down => {
                if self.pointer.is_some()
                    || !self.rect.contains(kon_hal::Point::new(event.x, event.y))
                {
                    return ButtonEvent::Ignored;
                }
                self.pointer = Some(event.id);
                self.pressed = true;
                ButtonEvent::Changed
            }
            TouchPhase::Move => {
                if self.pointer != Some(event.id) {
                    return ButtonEvent::Ignored;
                }
                let inside = self.rect.contains(kon_hal::Point::new(event.x, event.y));
                if inside == self.pressed {
                    ButtonEvent::Ignored
                } else {
                    self.pressed = inside;
                    ButtonEvent::Changed
                }
            }
            TouchPhase::Up => {
                if self.pointer != Some(event.id) {
                    return ButtonEvent::Ignored;
                }
                let inside = self.rect.contains(kon_hal::Point::new(event.x, event.y));
                let clicked = self.pressed && inside;
                self.pointer = None;
                self.pressed = false;
                if clicked {
                    ButtonEvent::Clicked
                } else {
                    ButtonEvent::Changed
                }
            }
        }
    }

    pub fn draw(&self, fb: &mut Framebuffer, theme: &Theme) {
        let (background, foreground, border) = if !self.enabled {
            (theme.surface, theme.muted, theme.muted)
        } else {
            match (self.style, self.pressed) {
                (ButtonStyle::Filled, false) => (theme.accent, theme.on_accent, theme.accent),
                (ButtonStyle::Filled, true) => (theme.on_accent, theme.accent, theme.accent),
                (ButtonStyle::Outline, false) => (theme.background, theme.text, theme.border),
                (ButtonStyle::Outline, true) => (theme.accent, theme.on_accent, theme.accent),
            }
        };

        fb.fill_rect(self.rect, background);
        fb.stroke_rect(self.rect, 3, border);
        fb.draw_text_centered(self.rect, &self.label, theme.button_scale, foreground);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(phase: TouchPhase, x: i32, y: i32) -> TouchEvent {
        TouchEvent { id: 7, phase, x, y }
    }

    #[test]
    fn click_requires_down_and_up_inside() {
        let mut button = Button::new("OK", ButtonStyle::Filled).with_rect(Rect::new(0, 0, 100, 50));
        assert_eq!(
            button.handle(touch(TouchPhase::Down, 10, 10)),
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
    fn sliding_off_cancels_click() {
        let mut button = Button::new("OK", ButtonStyle::Filled).with_rect(Rect::new(0, 0, 100, 50));
        button.handle(touch(TouchPhase::Down, 10, 10));
        assert_eq!(
            button.handle(touch(TouchPhase::Move, 150, 10)),
            ButtonEvent::Changed
        );
        assert!(!button.is_pressed());
        assert_eq!(
            button.handle(touch(TouchPhase::Up, 150, 10)),
            ButtonEvent::Changed
        );
    }

    #[test]
    fn outside_press_is_ignored() {
        let mut button = Button::new("OK", ButtonStyle::Filled).with_rect(Rect::new(0, 0, 100, 50));
        assert_eq!(
            button.handle(touch(TouchPhase::Down, 120, 10)),
            ButtonEvent::Ignored
        );
    }

    #[test]
    fn disabled_button_ignores_touches() {
        let mut button = Button::new("OK", ButtonStyle::Filled).with_rect(Rect::new(0, 0, 100, 50));
        button.enabled = false;
        assert_eq!(
            button.handle(touch(TouchPhase::Down, 10, 10)),
            ButtonEvent::Ignored
        );
    }
}
