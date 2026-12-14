//! Settings application built on the virtual HAL devices (frontlight, power,
//! battery). The reusable [`SettingsView`] fits inside `kon-shell`, while
//! [`SettingsApp`] wraps it with a status bar for standalone runs.

#![forbid(unsafe_code)]

use kon_sdk::{
    App, AppContext, AppEvent, BatteryInfo, BatteryState, Button, ButtonEvent, ButtonStyle, Dialog,
    DialogEvent, DisplayInfo, Framebuffer, FrontlightLevel, Label, PowerState, Rect,
    RefreshRequest, Size, Slider, SliderEvent, StatusBar, TextStyle, Theme, TouchEvent,
};

pub const DEFAULT_COLD: u8 = 128;
pub const DEFAULT_WARM: u8 = 32;

#[derive(Debug, Clone, Copy, Default)]
struct Dirty {
    content: bool,
    cold: bool,
    warm: bool,
    reset: bool,
    sleep: bool,
    dialog: bool,
}

/// Content-area settings widgets: light sliders, battery info, sleep action,
/// device info and the reset confirmation dialog.
pub struct SettingsView {
    rect: Rect,
    heading: Rect,
    frontlight_label: Rect,
    power_label: Rect,
    battery_text: Rect,
    battery_bar: Rect,
    device_label: Rect,
    device_line1: Rect,
    device_line2: Rect,
    about_label: Rect,
    about_line1: Rect,
    about_line2: Rect,
    cold: Slider,
    warm: Slider,
    reset: Button,
    sleep: Button,
    dialog: Option<Dialog>,
    dirty: Dirty,
}

impl SettingsView {
    pub fn new(rect: Rect) -> Self {
        let x = rect.x;
        let width = rect.width.max(1);
        let mut y = rect.y;

        let heading = Rect::new(x, y, width, 72);
        y += 96;
        let frontlight_label = Rect::new(x, y, width, 32);
        y += 44;
        let cold = Slider::new("Cold", 0, 255, 0).with_rect(Rect::new(x, y, width, 92));
        y += 104;
        let warm = Slider::new("Warm", 0, 255, 0).with_rect(Rect::new(x, y, width, 92));
        y += 120;

        let power_label = Rect::new(x, y, width, 32);
        y += 44;
        let battery_text = Rect::new(x, y, (width - 360).max(0), 44);
        let battery_bar = Rect::new(x, y + 58, (width - 360).max(0), 22);
        let sleep = Button::new("Sleep", ButtonStyle::Outline).with_rect(Rect::new(
            x + width - 300,
            y + 4,
            300,
            88,
        ));
        y += 124;

        let device_label = Rect::new(x, y, width, 32);
        y += 44;
        let device_line1 = Rect::new(x, y, width, 42);
        y += 50;
        let device_line2 = Rect::new(x, y, width, 42);
        y += 68;
        let reset = Button::new("Restore defaults", ButtonStyle::Outline)
            .with_rect(Rect::new(x, y, 440, 88));
        y += 88 + 40;
        let about_label = Rect::new(x, y, width, 32);
        y += 40;
        let about_line1 = Rect::new(x, y, width, 40);
        y += 48;
        let about_line2 = Rect::new(x, y, width, 40);

        Self {
            rect,
            heading,
            frontlight_label,
            power_label,
            battery_text,
            battery_bar,
            device_label,
            device_line1,
            device_line2,
            about_label,
            about_line1,
            about_line2,
            cold,
            warm,
            reset,
            sleep,
            dialog: None,
            dirty: Dirty {
                content: true,
                ..Dirty::default()
            },
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn cold(&self) -> &Slider {
        &self.cold
    }

    pub fn warm(&self) -> &Slider {
        &self.warm
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn reset_rect(&self) -> Rect {
        self.reset.rect
    }

    pub fn sleep_rect(&self) -> Rect {
        self.sleep.rect
    }

    /// Marks the whole content area for repaint (wake, reset, route change).
    pub fn invalidate(&mut self) {
        self.dirty.content = true;
    }

    /// Updates sliders from the hardware snapshot; returns true when changed.
    pub fn sync(&mut self, level: FrontlightLevel) -> bool {
        let mut changed = false;
        if self.cold.set_value(level.white as i32) {
            self.dirty.cold = true;
            changed = true;
        }
        if self.warm.set_value(level.warm as i32) {
            self.dirty.warm = true;
            changed = true;
        }
        changed
    }

    pub fn dismiss_dialog(&mut self) -> bool {
        if self.dialog.take().is_some() {
            self.dirty.content = true;
            true
        } else {
            false
        }
    }

    pub fn handle_touch(&mut self, ctx: &mut AppContext<'_>, touch: TouchEvent) -> RefreshRequest {
        if let Some(mut dialog) = self.dialog.take() {
            let event = dialog.handle_touch(touch);
            match event {
                DialogEvent::Action(1) => {
                    let level = FrontlightLevel {
                        white: DEFAULT_COLD,
                        warm: DEFAULT_WARM,
                    };
                    ctx.set_frontlight(level);
                    self.cold.set_value(level.white as i32);
                    self.warm.set_value(level.warm as i32);
                    self.dirty.content = true;
                    return RefreshRequest::Partial;
                }
                DialogEvent::Action(0) | DialogEvent::Dismissed => {
                    self.dirty.content = true;
                    return RefreshRequest::Partial;
                }
                DialogEvent::Changed => {
                    self.dirty.dialog = true;
                    self.dialog = Some(dialog);
                    return RefreshRequest::Partial;
                }
                DialogEvent::Action(_) | DialogEvent::Ignored => {
                    self.dialog = Some(dialog);
                    return RefreshRequest::None;
                }
            }
        }

        match self.cold.handle(touch) {
            SliderEvent::Changed => {
                self.dirty.cold = true;
                self.apply_frontlight(ctx);
                return RefreshRequest::Partial;
            }
            SliderEvent::Ignored => {}
        }
        match self.warm.handle(touch) {
            SliderEvent::Changed => {
                self.dirty.warm = true;
                self.apply_frontlight(ctx);
                return RefreshRequest::Partial;
            }
            SliderEvent::Ignored => {}
        }

        match self.reset.handle(touch) {
            ButtonEvent::Changed => {
                self.dirty.reset = true;
                return RefreshRequest::Partial;
            }
            ButtonEvent::Clicked => {
                self.dirty.reset = true;
                self.open_reset_dialog();
                return RefreshRequest::Partial;
            }
            ButtonEvent::Ignored => {}
        }

        match self.sleep.handle(touch) {
            ButtonEvent::Changed => {
                self.dirty.sleep = true;
                return RefreshRequest::Partial;
            }
            ButtonEvent::Clicked => {
                self.dirty.sleep = true;
                ctx.request_power(PowerState::Suspended);
                return RefreshRequest::Partial;
            }
            ButtonEvent::Ignored => {}
        }

        RefreshRequest::None
    }

    pub fn draw(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        self.sync(ctx.frontlight);
        let theme = ctx.theme;

        if self.dirty.content {
            fb.fill_rect(self.rect, theme.background);
            Label::new("Settings")
                .with_style(theme.heading)
                .with_rect(self.heading)
                .draw(fb, theme);

            Label::new("FRONT LIGHT")
                .with_style(theme.caption)
                .with_color(theme.muted)
                .with_rect(self.frontlight_label)
                .draw(fb, theme);
            self.cold.draw(fb, theme);
            self.warm.draw(fb, theme);

            Label::new("POWER & BATTERY")
                .with_style(theme.caption)
                .with_color(theme.muted)
                .with_rect(self.power_label)
                .draw(fb, theme);
            self.draw_battery(ctx.battery, fb, theme);
            self.sleep.draw(fb, theme);

            Label::new("DEVICE")
                .with_style(theme.caption)
                .with_color(theme.muted)
                .with_rect(self.device_label)
                .draw(fb, theme);
            Label::new("Panel 1872 × 1404 · Gray8")
                .with_style(theme.body)
                .with_rect(self.device_line1)
                .draw(fb, theme);
            Label::new("Virtual HAL: frontlight, power, battery")
                .with_style(theme.body)
                .with_color(theme.muted)
                .with_rect(self.device_line2)
                .draw(fb, theme);
            self.reset.draw(fb, theme);

            Label::new("ABOUT")
                .with_style(theme.caption)
                .with_color(theme.muted)
                .with_rect(self.about_label)
                .draw(fb, theme);
            Label::new("KontikiOS native SDK 0.1 · prototype")
                .with_style(theme.body)
                .with_rect(self.about_line1)
                .draw(fb, theme);
            Label::new("Monochrome UI · no telemetry · no cloud")
                .with_style(theme.body)
                .with_color(theme.muted)
                .with_rect(self.about_line2)
                .draw(fb, theme);

            self.dirty.cold = false;
            self.dirty.warm = false;
            self.dirty.reset = false;
            self.dirty.sleep = false;
            self.dirty.dialog = self.dialog.is_some();
            self.dirty.content = false;
        } else {
            if self.dirty.cold {
                self.cold.draw(fb, theme);
                self.dirty.cold = false;
            }
            if self.dirty.warm {
                self.warm.draw(fb, theme);
                self.dirty.warm = false;
            }
            if self.dirty.reset {
                self.reset.draw(fb, theme);
                self.dirty.reset = false;
            }
            if self.dirty.sleep {
                self.sleep.draw(fb, theme);
                self.dirty.sleep = false;
            }
        }

        if let Some(dialog) = &self.dialog {
            if self.dirty.dialog {
                dialog.draw(fb, theme);
                self.dirty.dialog = false;
            }
        }
    }

    fn apply_frontlight(&mut self, ctx: &mut AppContext<'_>) {
        ctx.set_frontlight(FrontlightLevel {
            white: self.cold.value.clamp(0, 255) as u8,
            warm: self.warm.value.clamp(0, 255) as u8,
        });
    }

    fn open_reset_dialog(&mut self) {
        let width = (self.rect.width - 160).clamp(480, 1040);
        let height = (self.rect.height - 160).clamp(380, 560);
        let rect = Rect::new(
            self.rect.x + (self.rect.width - width) / 2,
            self.rect.y + (self.rect.height - height) / 2,
            width,
            height,
        );
        self.dialog = Some(
            Dialog::new(
                "Restore defaults?",
                "Reset the cold and warm frontlight to 50% and 12%.",
            )
            .with_rect(rect)
            .add_action("Cancel", ButtonStyle::Outline)
            .add_action("Restore", ButtonStyle::Filled),
        );
        self.dirty.dialog = true;
    }

    fn draw_battery(&self, battery: BatteryInfo, fb: &mut Framebuffer, theme: &Theme) {
        let percent = battery.percent.min(100);
        let state = match battery.state {
            BatteryState::Discharging => "discharging",
            BatteryState::Charging => "charging",
            BatteryState::Full => "full",
        };
        Label::new(format!("Battery {percent}% · {state}"))
            .with_style(theme.body)
            .with_rect(self.battery_text)
            .draw(fb, theme);
        fb.fill_rect(self.battery_bar, theme.surface);
        let filled = (self.battery_bar.width * percent as i32 / 100).max(0);
        if filled > 0 {
            fb.fill_rect(
                Rect::new(
                    self.battery_bar.x,
                    self.battery_bar.y,
                    filled,
                    self.battery_bar.height,
                ),
                theme.accent,
            );
        }
        fb.stroke_rect(self.battery_bar, 2, theme.border);
    }
}

/// Standalone full-screen settings application for the simulator.
pub struct SettingsApp {
    status: StatusBar,
    view: SettingsView,
    sleeping: bool,
    saved_light: FrontlightLevel,
    dirty_all: bool,
    dirty_status: bool,
    dirty_sleep: bool,
}

impl Default for SettingsApp {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsApp {
    pub fn new() -> Self {
        Self::with_screen(DisplayInfo::KONTIKI2.size)
    }

    pub fn with_screen(screen: Size) -> Self {
        let margin = 64;
        let status_rect = Rect::new(0, 0, screen.width as i32, 88);
        let content = Rect::new(
            margin,
            status_rect.bottom() + 32,
            screen.width as i32 - 2 * margin,
            screen.height as i32 - status_rect.bottom() - 32 - margin,
        );
        Self {
            status: StatusBar::new(status_rect, "KONTIKIOS / SETTINGS"),
            view: SettingsView::new(content),
            sleeping: false,
            saved_light: FrontlightLevel::OFF,
            dirty_all: true,
            dirty_status: true,
            dirty_sleep: false,
        }
    }

    pub fn view(&self) -> &SettingsView {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut SettingsView {
        &mut self.view
    }

    pub fn status_bar(&mut self, ctx: &AppContext<'_>) -> StatusBar {
        self.status.title = String::from("KONTIKIOS / SETTINGS");
        self.status.status = format!("Light {}%", ctx.frontlight.percent());
        self.status.battery = Some(ctx.battery);
        self.status.clone()
    }

    fn sleep(&mut self, ctx: &mut AppContext<'_>) {
        self.sleeping = true;
        self.saved_light = ctx.frontlight;
        ctx.set_frontlight(FrontlightLevel::OFF);
        self.dirty_status = true;
        self.dirty_sleep = true;
    }

    fn wake(&mut self, ctx: &mut AppContext<'_>) {
        self.sleeping = false;
        ctx.set_frontlight(self.saved_light);
        self.dirty_all = true;
        self.dirty_status = true;
        self.view.invalidate();
    }

    fn draw_sleep(&self, screen: Size, fb: &mut Framebuffer, theme: &Theme) {
        fb.clear(14);
        let center = Rect::new(0, screen.height as i32 / 2 - 120, screen.width as i32, 240);
        fb.draw_text_centered(
            center,
            "SLEEPING",
            TextStyle::sans_bold(96),
            theme.on_accent,
        );
        let hint = Rect::new(0, screen.height as i32 / 2 + 120, screen.width as i32, 48);
        fb.draw_text_centered(hint, "Tap anywhere to wake", theme.body, theme.muted);
    }
}

impl App for SettingsApp {
    fn draw(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
        if self.sleeping {
            if self.dirty_sleep {
                self.draw_sleep(ctx.screen, fb, ctx.theme);
                self.dirty_sleep = false;
            }
            return;
        }

        if self.dirty_status || self.status.status != format!("Light {}%", ctx.frontlight.percent())
        {
            let status = self.status_bar(ctx);
            status.draw(fb, ctx.theme);
            self.dirty_status = false;
        }
        self.view.draw(ctx, fb);
    }

    fn on_event(&mut self, ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest {
        match event {
            AppEvent::Power(PowerState::Active) if self.sleeping => {
                self.wake(ctx);
                RefreshRequest::Full
            }
            AppEvent::Power(PowerState::Suspended) if !self.sleeping => {
                self.sleep(ctx);
                RefreshRequest::Full
            }
            AppEvent::Power(_) => RefreshRequest::None,
            AppEvent::Back if self.sleeping => RefreshRequest::None,
            AppEvent::Back => {
                if self.view.dismiss_dialog() {
                    RefreshRequest::Partial
                } else {
                    RefreshRequest::None
                }
            }
            AppEvent::Frontlight(level) => {
                if self.sleeping {
                    return RefreshRequest::None;
                }
                self.view.sync(level);
                self.dirty_status = true;
                RefreshRequest::Partial
            }
            AppEvent::Touch(touch) => {
                if self.sleeping {
                    return RefreshRequest::None;
                }
                let before_level = ctx.frontlight;
                let before_power = ctx.power;
                let request = self.view.handle_touch(ctx, touch);
                if ctx.frontlight != before_level {
                    self.dirty_status = true;
                }
                if ctx.power == PowerState::Suspended && before_power != PowerState::Suspended {
                    self.sleep(ctx);
                    return RefreshRequest::Full;
                }
                request
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kon_host::{MemoryBattery, MemoryFrontlight, MemoryPower};
    use kon_sdk::{Battery, BatteryState, Frontlight, Power, TouchPhase};

    fn context<'a>(
        theme: &'a Theme,
        frontlight: &'a mut MemoryFrontlight,
        power: &'a mut MemoryPower,
        battery: &'a MemoryBattery,
    ) -> AppContext<'a> {
        AppContext::new(Size::new(1872, 1404), theme, frontlight, power, battery)
    }

    fn touch(phase: TouchPhase, rect: Rect) -> TouchEvent {
        TouchEvent {
            id: 1,
            phase,
            x: rect.x + rect.width / 2,
            y: rect.y + rect.height / 2,
        }
    }

    #[test]
    fn sliders_drive_the_virtual_frontlight() {
        let theme = Theme::default();
        let mut frontlight = MemoryFrontlight::default();
        let mut power = MemoryPower::default();
        let battery = MemoryBattery::default();
        let mut app = SettingsApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let cold_rect = app.view.cold().rect;
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            let x = cold_rect.right() - 15;
            app.on_event(
                &mut ctx,
                AppEvent::Touch(TouchEvent {
                    id: 1,
                    phase: TouchPhase::Down,
                    x,
                    y: cold_rect.y + cold_rect.height / 2,
                }),
            );
        }
        assert_eq!(frontlight.level().white, 255);
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(
                &mut ctx,
                AppEvent::Touch(TouchEvent {
                    id: 1,
                    phase: TouchPhase::Up,
                    x: cold_rect.right() - 15,
                    y: cold_rect.y + cold_rect.height / 2,
                }),
            );
        }
    }

    #[test]
    fn reset_dialog_restores_defaults() {
        let theme = Theme::default();
        let mut frontlight = MemoryFrontlight::default();
        frontlight.set_level(FrontlightLevel {
            white: 230,
            warm: 96,
        });
        let mut power = MemoryPower::default();
        let battery = MemoryBattery::default();
        let mut app = SettingsApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let reset = app.view.reset.rect;
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Down, reset)));
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Up, reset)));
        }
        assert!(app.view.has_dialog());
        let dialog = app.view.dialog.as_ref().unwrap();
        let restore = dialog.actions[1].rect;
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Down, restore)));
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Up, restore)));
        }
        assert!(!app.view.has_dialog());
        assert_eq!(frontlight.level().white, DEFAULT_COLD);
        assert_eq!(frontlight.level().warm, DEFAULT_WARM);
    }

    #[test]
    fn sleep_button_suspends_and_restores_light_on_wake() {
        let theme = Theme::default();
        let mut frontlight = MemoryFrontlight::default();
        frontlight.set_level(FrontlightLevel {
            white: 150,
            warm: 30,
        });
        let mut power = MemoryPower::default();
        let battery = MemoryBattery::default();
        let mut app = SettingsApp::new();
        let mut fb = Framebuffer::new(Size::new(1872, 1404));
        {
            let ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.draw(&ctx, &mut fb);
        }
        let sleep = app.view.sleep.rect;
        {
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Down, sleep)));
            app.on_event(&mut ctx, AppEvent::Touch(touch(TouchPhase::Up, sleep)));
        }
        assert!(app.sleeping);
        assert_eq!(power.state(), PowerState::Suspended);
        assert_eq!(frontlight.level(), FrontlightLevel::OFF);

        {
            power.request(PowerState::Active);
            let mut ctx = context(&theme, &mut frontlight, &mut power, &battery);
            let request = app.on_event(&mut ctx, AppEvent::Power(PowerState::Active));
            assert_eq!(request, RefreshRequest::Full);
        }
        assert!(!app.sleeping);
        assert_eq!(frontlight.level().white, 150);
    }

    #[test]
    fn battery_info_is_available_from_the_virtual_hal() {
        let battery = MemoryBattery::new(BatteryInfo::new(33, BatteryState::Charging));
        assert_eq!(battery.info().percent, 33);
        assert_eq!(battery.info().state, BatteryState::Charging);
    }
}
