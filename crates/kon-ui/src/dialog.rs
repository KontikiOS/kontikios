//! Modal dialog with a message and retained action buttons.

use kon_hal::{Point, Rect, TouchEvent, TouchPhase};
use kon_render::Framebuffer;

use crate::button::{Button, ButtonEvent, ButtonStyle};
use crate::label::Label;
use crate::layout::columns;
use crate::text::wrap_text;
use crate::theme::Theme;

const PADDING: i32 = 44;
const BUTTON_HEIGHT: i32 = 92;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogEvent {
    Ignored,
    Changed,
    Action(usize),
    Dismissed,
}

#[derive(Debug, Clone)]
pub struct Dialog {
    pub rect: Rect,
    pub title: String,
    pub message: String,
    pub actions: Vec<Button>,
    pub dismissible: bool,
    outside_pointer: Option<u32>,
}

impl Dialog {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            rect: Rect::default(),
            title: title.into(),
            message: message.into(),
            actions: Vec::new(),
            dismissible: true,
            outside_pointer: None,
        }
    }

    pub fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self.layout();
        self
    }

    pub fn add_action(mut self, label: &str, style: ButtonStyle) -> Self {
        self.actions.push(Button::new(label, style));
        self.layout();
        self
    }

    pub fn with_dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// Recomputes action button rectangles after the dialog rect or action
    /// list has been changed directly.
    pub fn layout(&mut self) {
        if self.actions.is_empty() {
            return;
        }
        let inner_width = (self.rect.width - 2 * PADDING).max(0);
        let weights = vec![1u32; self.actions.len()];
        let row = Rect::new(
            self.rect.x + PADDING,
            self.rect.bottom() - PADDING - BUTTON_HEIGHT,
            inner_width,
            BUTTON_HEIGHT,
        );
        for (button, rect) in self.actions.iter_mut().zip(columns(row, &weights, 24)) {
            button.rect = rect;
        }
    }

    pub fn handle_touch(&mut self, event: TouchEvent) -> DialogEvent {
        self.layout();
        let point = Point::new(event.x, event.y);
        let mut changed = false;
        for (index, button) in self.actions.iter_mut().enumerate() {
            match button.handle(event) {
                ButtonEvent::Clicked => return DialogEvent::Action(index),
                ButtonEvent::Changed => changed = true,
                ButtonEvent::Ignored => {}
            }
        }
        if self.dismissible {
            match event.phase {
                TouchPhase::Down if !self.rect.contains(point) => {
                    if self.outside_pointer.is_none() {
                        self.outside_pointer = Some(event.id);
                    }
                }
                TouchPhase::Up if self.outside_pointer == Some(event.id) => {
                    self.outside_pointer = None;
                    if !self.rect.contains(point) {
                        return DialogEvent::Dismissed;
                    }
                }
                _ => {}
            }
        }
        if changed {
            DialogEvent::Changed
        } else {
            DialogEvent::Ignored
        }
    }

    pub fn draw(&self, fb: &mut Framebuffer, theme: &Theme) {
        fb.fill_rect(self.rect, theme.background);
        fb.stroke_rect(self.rect, 4, theme.border);
        fb.stroke_rect(self.rect.inset(10), 1, theme.surface);
        fb.push_clip(self.rect);

        let title_rect = Rect::new(
            self.rect.x + PADDING,
            self.rect.y + 32,
            self.rect.width - 2 * PADDING,
            64,
        );
        Label::new(&self.title)
            .with_style(theme.heading)
            .with_rect(title_rect)
            .draw(fb, theme);
        fb.fill_rect(
            Rect::new(
                self.rect.x + PADDING,
                title_rect.bottom() + 8,
                self.rect.width - 2 * PADDING,
                2,
            ),
            theme.border,
        );

        let message_top = title_rect.bottom() + 32;
        let message_bottom = if self.actions.is_empty() {
            self.rect.bottom() - PADDING
        } else {
            self.rect.bottom() - PADDING - BUTTON_HEIGHT - 32
        };
        let max_width = (self.rect.width - 2 * PADDING).max(1) as u32;
        let lines = wrap_text(&self.message, max_width, theme.body);
        let line_height = kon_render::line_height(theme.body) + 8;
        let max_lines = ((message_bottom - message_top) / line_height).max(0) as usize;
        for (index, line) in lines.iter().take(max_lines).enumerate() {
            let y = message_top + index as i32 * line_height;
            fb.draw_text(self.rect.x + PADDING, y, line, theme.body, theme.text);
        }
        fb.pop_clip();

        for button in &self.actions {
            button.draw(fb, theme);
        }
    }
}

/// Returns a centered dialog rectangle for a panel.
pub fn centered_rect(screen: kon_hal::Size) -> Rect {
    let width = (screen.width as i32 - 2 * 160).clamp(480, 1120);
    let height = (screen.height as i32 / 2).clamp(360, 620);
    Rect::new(
        (screen.width as i32 - width) / 2,
        (screen.height as i32 - height) / 2,
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(phase: TouchPhase, x: i32, y: i32) -> TouchEvent {
        TouchEvent { id: 4, phase, x, y }
    }

    #[test]
    fn dialog_actions_are_clickable() {
        let mut dialog = Dialog::new("Reset?", "Restore defaults")
            .with_rect(Rect::new(200, 200, 800, 500))
            .add_action("Cancel", ButtonStyle::Outline)
            .add_action("Reset", ButtonStyle::Filled);
        let rect = dialog.actions[1].rect;
        assert_eq!(
            dialog.handle_touch(touch(TouchPhase::Down, rect.x + 10, rect.y + 10)),
            DialogEvent::Changed
        );
        assert_eq!(
            dialog.handle_touch(touch(TouchPhase::Up, rect.x + 10, rect.y + 10)),
            DialogEvent::Action(1)
        );
    }

    #[test]
    fn tapping_outside_dismisses_when_allowed() {
        let mut dialog = Dialog::new("Title", "Body").with_rect(Rect::new(200, 200, 800, 500));
        dialog.handle_touch(touch(TouchPhase::Down, 10, 10));
        assert_eq!(
            dialog.handle_touch(touch(TouchPhase::Up, 10, 10)),
            DialogEvent::Dismissed
        );
    }
}
