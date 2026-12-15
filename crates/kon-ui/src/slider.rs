//! Horizontal touch slider with integer values and explicit change reporting.

use kon_hal::{Point, Rect, TouchEvent, TouchPhase};
use kon_render::Framebuffer;

use crate::theme::Theme;

const THUMB: i32 = 26;
const TRACK_HEIGHT: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderEvent {
    Ignored,
    Changed,
}

#[derive(Debug, Clone)]
pub struct Slider {
    pub rect: Rect,
    pub label: String,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub enabled: bool,
    pointer: Option<u32>,
}

impl Slider {
    pub fn new(label: impl Into<String>, min: i32, max: i32, value: i32) -> Self {
        let mut slider = Self {
            rect: Rect::default(),
            label: label.into(),
            value: 0,
            min: min.min(max),
            max: max.max(min),
            step: 1,
            enabled: true,
            pointer: None,
        };
        slider.value = slider.clamp(value);
        slider
    }

    pub fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    pub fn with_step(mut self, step: i32) -> Self {
        self.step = step.max(1);
        self
    }

    /// Ordered `(lo, hi)` range. `min`/`max` are public fields, so direct
    /// assignment of an inverted range is normalized here instead of
    /// panicking in `clamp`.
    fn range(&self) -> (i32, i32) {
        (self.min.min(self.max), self.min.max(self.max))
    }

    pub fn fraction(&self) -> f32 {
        let (lo, hi) = self.range();
        if hi == lo {
            return 0.0;
        }
        let span = hi as i64 - lo as i64;
        ((self.value as i64 - lo as i64) as f32 / span as f32).clamp(0.0, 1.0)
    }

    pub fn set_value(&mut self, value: i32) -> bool {
        let value = self.clamp(value);
        if value != self.value {
            self.value = value;
            true
        } else {
            false
        }
    }

    /// Cancels any captured drag without applying it (e.g. on suspend).
    pub fn cancel(&mut self) {
        self.pointer = None;
    }

    pub fn handle(&mut self, event: TouchEvent) -> SliderEvent {
        if !self.enabled {
            // Disabling mid-drag cancels the capture (see PressCapture).
            let was_captured = self.pointer.take().is_some();
            return if was_captured {
                SliderEvent::Changed
            } else {
                SliderEvent::Ignored
            };
        }
        match event.phase {
            TouchPhase::Down => {
                if self.pointer == Some(event.id) {
                    // Stale capture restart (see PressCapture).
                    return self.update_from_x(event.x);
                }
                if self.pointer.is_some() || !self.rect.contains(Point::new(event.x, event.y)) {
                    return SliderEvent::Ignored;
                }
                self.pointer = Some(event.id);
                self.update_from_x(event.x)
            }
            TouchPhase::Move => {
                if self.pointer != Some(event.id) {
                    return SliderEvent::Ignored;
                }
                self.update_from_x(event.x)
            }
            TouchPhase::Up => {
                if self.pointer != Some(event.id) {
                    return SliderEvent::Ignored;
                }
                let changed = self.update_from_x(event.x);
                self.pointer = None;
                changed
            }
        }
    }

    pub fn draw(&self, fb: &mut Framebuffer, theme: &Theme) {
        fb.fill_rect(self.rect, theme.background);
        fb.push_clip(self.rect);

        let value_text = self.value.to_string();
        let value_width = kon_render::measure_text(&value_text, theme.body).width as i32;
        let label_rect = Rect::new(
            self.rect.x,
            self.rect.y,
            (self.rect.width - value_width - 16).max(0),
            40,
        );
        let color = if self.enabled {
            theme.text
        } else {
            theme.muted
        };
        fb.draw_text(label_rect.x, label_rect.y, &self.label, theme.body, color);
        let value_rect = Rect::new(
            self.rect.x + self.rect.width - value_width,
            self.rect.y,
            value_width,
            40,
        );
        fb.draw_text(
            value_rect.x,
            value_rect.y,
            &value_text,
            theme.body,
            theme.muted,
        );

        let track = self.track_rect();
        fb.fill_rect(track, theme.surface);
        fb.stroke_rect(track, 2, theme.border);
        let active = (track.width as f32 * self.fraction()).round() as i32;
        if active > 0 {
            fb.fill_rect(
                Rect::new(track.x, track.y, active.min(track.width), track.height),
                theme.accent,
            );
        }
        let (cx, cy) = self.thumb_center();
        let thumb = Rect::new(cx - THUMB / 2, cy - THUMB / 2, THUMB, THUMB);
        fb.fill_rect(
            thumb,
            if self.enabled {
                theme.background
            } else {
                theme.surface
            },
        );
        fb.stroke_rect(
            thumb,
            3,
            if self.enabled {
                theme.accent
            } else {
                theme.muted
            },
        );
        fb.fill_rect(
            Rect::new(thumb.x + 8, thumb.y + 8, THUMB - 16, THUMB - 16),
            if self.enabled {
                theme.accent
            } else {
                theme.muted
            },
        );
        fb.pop_clip();
    }

    fn track_rect(&self) -> Rect {
        Rect::new(
            self.rect.x + THUMB / 2,
            self.rect.y + self.rect.height - 28,
            (self.rect.width - THUMB).max(1),
            TRACK_HEIGHT,
        )
    }

    fn thumb_center(&self) -> (i32, i32) {
        let track = self.track_rect();
        (
            track.x + (track.width as f32 * self.fraction()).round() as i32,
            track.y + track.height / 2,
        )
    }

    fn update_from_x(&mut self, x: i32) -> SliderEvent {
        let track = self.track_rect();
        let span = (track.width - 1).max(1);
        let fraction = ((x - track.x) as f32 / span as f32).clamp(0.0, 1.0);
        let (lo, hi) = self.range();
        let span = (hi as i64 - lo as i64) as f32;
        let raw = (lo as i64 + (fraction * span).round() as i64)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        if self.set_value(raw) {
            SliderEvent::Changed
        } else {
            SliderEvent::Ignored
        }
    }

    fn clamp(&self, value: i32) -> i32 {
        let (lo, hi) = self.range();
        let step = self.step.max(1);
        let value = value.clamp(lo, hi);
        if step <= 1 {
            return value;
        }
        ((value as i64 - lo as i64 + (step / 2) as i64) / step as i64 * step as i64 + lo as i64)
            .clamp(lo as i64, hi as i64) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(phase: TouchPhase, x: i32, y: i32) -> TouchEvent {
        TouchEvent { id: 3, phase, x, y }
    }

    #[test]
    fn taps_map_across_the_track_and_clamp() {
        let mut slider = Slider::new("Cold", 0, 255, 0).with_rect(Rect::new(20, 40, 300, 96));
        assert_eq!(
            slider.handle(touch(TouchPhase::Down, 20, 70)),
            SliderEvent::Ignored
        );
        assert_eq!(slider.value, 0);
        assert_eq!(
            slider.handle(touch(TouchPhase::Move, 400, 70)),
            SliderEvent::Changed
        );
        assert_eq!(slider.value, 255);
        assert_eq!(
            slider.handle(touch(TouchPhase::Up, 400, 70)),
            SliderEvent::Ignored
        );
        assert_eq!(slider.value, 255);
    }

    #[test]
    fn steps_round_values() {
        let mut slider = Slider::new("Level", 0, 100, 0)
            .with_step(10)
            .with_rect(Rect::new(0, 0, 220, 90));
        slider.set_value(0);
        slider.handle(touch(TouchPhase::Down, 110 + 13, 60));
        assert_eq!(slider.value % 10, 0);
        assert!(slider.value > 0);
    }

    #[test]
    fn outside_or_disabled_input_is_ignored() {
        let mut slider = Slider::new("Warm", 0, 255, 50).with_rect(Rect::new(0, 0, 200, 90));
        assert_eq!(
            slider.handle(touch(TouchPhase::Down, 300, 300)),
            SliderEvent::Ignored
        );
        slider.enabled = false;
        assert_eq!(
            slider.handle(touch(TouchPhase::Down, 50, 50)),
            SliderEvent::Ignored
        );
    }
}
