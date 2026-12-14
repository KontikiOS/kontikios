//! Retained vertical scroll state with drag-only input (no inertia on E-Ink).

use kon_hal::{Point, Rect, TouchEvent, TouchPhase};
use kon_render::Framebuffer;

use crate::theme::Theme;

const DRAG_THRESHOLD: i32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollEvent {
    Ignored,
    Changed,
    /// Press and release without a drag; the owner may hit-test content.
    Tap(Point),
}

#[derive(Debug, Clone)]
pub struct ScrollView {
    pub rect: Rect,
    content_height: i32,
    offset: i32,
    pointer: Option<u32>,
    start_y: i32,
    start_offset: i32,
    dragging: bool,
}

impl ScrollView {
    pub fn new(rect: Rect, content_height: i32) -> Self {
        Self {
            rect,
            content_height: content_height.max(0),
            offset: 0,
            pointer: None,
            start_y: 0,
            start_offset: 0,
            dragging: false,
        }
    }

    pub fn set_rect(&mut self, rect: Rect) {
        self.rect = rect;
        self.offset = self.offset.clamp(0, self.max_offset());
    }

    pub fn content_height(&self) -> i32 {
        self.content_height
    }

    pub fn set_content_height(&mut self, height: i32) {
        self.content_height = height.max(0);
        self.offset = self.offset.clamp(0, self.max_offset());
    }

    pub fn offset(&self) -> i32 {
        self.offset
    }

    pub fn max_offset(&self) -> i32 {
        (self.content_height - self.rect.height).max(0)
    }

    pub fn set_offset(&mut self, offset: i32) -> bool {
        let clamped = offset.clamp(0, self.max_offset());
        if clamped == self.offset {
            false
        } else {
            self.offset = clamped;
            true
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn handle_touch(&mut self, event: TouchEvent) -> ScrollEvent {
        let point = Point::new(event.x, event.y);
        match event.phase {
            TouchPhase::Down => {
                if self.pointer.is_some() || !self.rect.contains(point) {
                    return ScrollEvent::Ignored;
                }
                self.pointer = Some(event.id);
                self.start_y = event.y;
                self.start_offset = self.offset;
                self.dragging = false;
                ScrollEvent::Ignored
            }
            TouchPhase::Move => {
                if self.pointer != Some(event.id) {
                    return ScrollEvent::Ignored;
                }
                let delta = event.y - self.start_y;
                if !self.dragging && delta.abs() > DRAG_THRESHOLD {
                    self.dragging = true;
                }
                if self.dragging && self.set_offset(self.start_offset - delta) {
                    ScrollEvent::Changed
                } else {
                    ScrollEvent::Ignored
                }
            }
            TouchPhase::Up => {
                if self.pointer != Some(event.id) {
                    return ScrollEvent::Ignored;
                }
                let was_dragging = self.dragging;
                let inside = self.rect.contains(point);
                self.pointer = None;
                self.dragging = false;
                if was_dragging {
                    ScrollEvent::Changed
                } else if inside {
                    ScrollEvent::Tap(point)
                } else {
                    ScrollEvent::Ignored
                }
            }
        }
    }

    /// Draws a thin scroll indicator at the right edge when content overflows.
    pub fn draw_scrollbar(&self, fb: &mut Framebuffer, theme: &Theme) {
        if self.max_offset() == 0 {
            return;
        }
        let track = Rect::new(
            self.rect.right() - 8,
            self.rect.y + 8,
            4,
            (self.rect.height - 16).max(0),
        );
        if track.is_empty() {
            return;
        }
        fb.fill_rect(track, theme.surface);
        let visible = track.height as f32 * self.rect.height as f32 / self.content_height as f32;
        let thumb_height = visible.round().max(24.0) as i32;
        let travel = (track.height - thumb_height).max(0);
        let progress = self.offset as f32 / self.max_offset() as f32;
        let thumb = Rect::new(
            track.x,
            track.y + (travel as f32 * progress).round() as i32,
            track.width,
            thumb_height.min(track.height),
        );
        fb.fill_rect(thumb, theme.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(phase: TouchPhase, y: i32) -> TouchEvent {
        TouchEvent {
            id: 9,
            phase,
            x: 50,
            y,
        }
    }

    #[test]
    fn drag_scrolls_and_clamps_without_inertia() {
        let mut scroll = ScrollView::new(Rect::new(0, 100, 200, 200), 500);
        assert_eq!(scroll.max_offset(), 300);
        assert_eq!(
            scroll.handle_touch(touch(TouchPhase::Down, 180)),
            ScrollEvent::Ignored
        );
        assert_eq!(
            scroll.handle_touch(touch(TouchPhase::Move, 150)),
            ScrollEvent::Changed
        );
        assert_eq!(scroll.offset(), 30);
        assert_eq!(
            scroll.handle_touch(touch(TouchPhase::Move, 900)),
            ScrollEvent::Changed
        );
        assert_eq!(scroll.offset(), 0);
        assert_eq!(
            scroll.handle_touch(touch(TouchPhase::Up, 900)),
            ScrollEvent::Changed
        );
    }

    #[test]
    fn tap_is_reported_when_not_dragged() {
        let mut scroll = ScrollView::new(Rect::new(0, 0, 100, 100), 100);
        scroll.handle_touch(touch(TouchPhase::Down, 30));
        assert_eq!(
            scroll.handle_touch(touch(TouchPhase::Up, 30)),
            ScrollEvent::Tap(Point::new(50, 30))
        );
    }
}
