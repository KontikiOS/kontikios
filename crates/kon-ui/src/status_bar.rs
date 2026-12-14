//! Top status bar with title, status text and a battery indicator.

use kon_hal::{BatteryInfo, BatteryState, Rect};
use kon_render::{measure_text, Framebuffer};

use crate::theme::Theme;

#[derive(Debug, Clone)]
pub struct StatusBar {
    pub rect: Rect,
    pub title: String,
    pub status: String,
    pub battery: Option<BatteryInfo>,
}

impl StatusBar {
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            status: String::new(),
            battery: None,
        }
    }

    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        self.status = status.into();
        self
    }

    pub fn with_battery(mut self, battery: BatteryInfo) -> Self {
        self.battery = Some(battery);
        self
    }

    pub fn with_battery_info(mut self, battery: Option<BatteryInfo>) -> Self {
        self.battery = battery;
        self
    }

    pub fn draw(&self, fb: &mut Framebuffer, theme: &Theme) {
        fb.fill_rect(self.rect, theme.surface);
        fb.fill_rect(
            Rect::new(self.rect.x, self.rect.bottom() - 2, self.rect.width, 2),
            theme.border,
        );
        fb.push_clip(self.rect);

        let inset = self.rect.inset(24);
        let title_width = measure_text(&self.title, theme.caption).width as i32;
        fb.draw_text(
            inset.x,
            inset.y + (inset.height - measure_text("Ag", theme.caption).height as i32) / 2,
            &self.title,
            theme.caption,
            theme.text,
        );

        let mut right = inset.right();
        if let Some(battery) = self.battery {
            let percent = battery.percent.min(100);
            let label = format!("{percent}%");
            let label_width = measure_text(&label, theme.caption).width as i32;
            let label_x = right - label_width;
            let line_height = measure_text("Ag", theme.caption).height as i32;
            let mid = inset.y + (inset.height - line_height) / 2;
            fb.draw_text(label_x, mid, &label, theme.caption, theme.text);
            right = label_x - 14;

            let battery_rect = Rect::new(right - 44, inset.y + (inset.height - 24) / 2, 44, 24);
            fb.stroke_rect(battery_rect, 3, theme.border);
            fb.fill_rect(
                Rect::new(battery_rect.right() + 2, battery_rect.y + 7, 4, 10),
                theme.border,
            );
            let inner = Rect::new(
                battery_rect.x + 6,
                battery_rect.y + 6,
                ((battery_rect.width - 12) * percent as i32 / 100).max(0),
                battery_rect.height - 12,
            );
            if !inner.is_empty() {
                fb.fill_rect(inner, theme.accent);
            }
            if battery.state == BatteryState::Charging {
                fb.fill_rect(
                    Rect::new(battery_rect.x + 18, battery_rect.y + 4, 4, 16),
                    theme.on_accent,
                );
                fb.fill_rect(
                    Rect::new(battery_rect.x + 14, battery_rect.y + 8, 12, 4),
                    theme.on_accent,
                );
            }
            if battery.state == BatteryState::Full {
                fb.fill_rect(
                    Rect::new(battery_rect.x + 14, battery_rect.y + 10, 12, 4),
                    theme.on_accent,
                );
            }
            right -= 44 + 24;
        }

        if !self.status.is_empty() {
            let width = measure_text(&self.status, theme.caption).width as i32;
            let x = right - width;
            let line_height = measure_text("Ag", theme.caption).height as i32;
            fb.draw_text(
                x.max(inset.x + title_width + 24),
                inset.y + (inset.height - line_height) / 2,
                &self.status,
                theme.caption,
                theme.muted,
            );
        }
        fb.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_hal::Size;

    #[test]
    fn status_bar_draws_title_battery_and_stays_inside_rect() {
        let theme = Theme::default();
        let mut fb = Framebuffer::new(Size::new(600, 88));
        let bar = StatusBar::new(Rect::new(0, 0, 600, 88), "KONTIKIOS")
            .with_status("Light 50%")
            .with_battery(BatteryInfo::new(78, BatteryState::Charging));
        bar.draw(&mut fb, &theme);
        assert!(fb
            .damage()
            .rects()
            .iter()
            .all(|rect| rect.right() <= 600 && rect.bottom() <= 88));
        assert!(fb.pixels().contains(&theme.accent));
        assert!(fb.pixels().contains(&theme.text));
    }
}
