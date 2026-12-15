//! Shared press/capture state for clickable widgets.

use kon_hal::{Point, Rect, TouchEvent, TouchPhase};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PressEvent {
    Ignored,
    Changed,
    Clicked,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PressCapture {
    pointer: Option<u32>,
    pressed: bool,
}

impl PressCapture {
    pub(crate) const fn is_pressed(&self) -> bool {
        self.pressed
    }

    /// Drops any captured contact without activating. Apps call this when
    /// the device suspends mid-press: the physical contact is gone, so the
    /// next Down must not be ignored as a duplicate capture.
    pub(crate) fn cancel(&mut self) {
        self.pointer = None;
        self.pressed = false;
    }

    pub(crate) fn handle(&mut self, rect: Rect, enabled: bool, event: TouchEvent) -> PressEvent {
        if !enabled {
            // Disabling mid-press cancels the capture instead of leaving
            // ghost-pressed state behind for the next enable.
            let was_captured = self.pointer.is_some() || self.pressed;
            self.cancel();
            return if was_captured {
                PressEvent::Changed
            } else {
                PressEvent::Ignored
            };
        }
        match event.phase {
            TouchPhase::Down => {
                if self.pointer == Some(event.id) {
                    // Stale capture from a contact that ended without an Up
                    // reaching this widget (suspend/disconnect): restart the
                    // capture instead of ignoring presses forever.
                    self.pressed = rect.contains(Point::new(event.x, event.y));
                    return PressEvent::Changed;
                }
                if self.pointer.is_some() || !rect.contains(Point::new(event.x, event.y)) {
                    return PressEvent::Ignored;
                }
                self.pointer = Some(event.id);
                self.pressed = true;
                PressEvent::Changed
            }
            TouchPhase::Move => {
                if self.pointer != Some(event.id) {
                    return PressEvent::Ignored;
                }
                let inside = rect.contains(Point::new(event.x, event.y));
                if inside == self.pressed {
                    PressEvent::Ignored
                } else {
                    self.pressed = inside;
                    PressEvent::Changed
                }
            }
            TouchPhase::Up => {
                if self.pointer != Some(event.id) {
                    return PressEvent::Ignored;
                }
                let inside = rect.contains(Point::new(event.x, event.y));
                let clicked = self.pressed && inside;
                self.pointer = None;
                self.pressed = false;
                if clicked {
                    PressEvent::Clicked
                } else {
                    PressEvent::Changed
                }
            }
        }
    }
}
