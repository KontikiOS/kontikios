//! Public interface for native KontikiOS applications.
//!
//! An application implements [`App`]. The platform runner owns the display,
//! frontlight, power and battery backends, delivers [`AppEvent`]s and calls
//! [`App::draw`] only when the application asks for a refresh. This is the same
//! contract the simulators implement today and a future `kon-display` /
//! DRM-KMS runner can implement without changing applications.
//!
//! ```
//! use kon_sdk::{
//!     App, AppContext, AppEvent, Button, ButtonEvent, ButtonStyle, Framebuffer,
//!     RefreshRequest, TextStyle,
//! };
//!
//! struct Counter {
//!     button: Button,
//!     clicks: u32,
//!     dirty: bool,
//! }
//!
//! impl Counter {
//!     fn new() -> Self {
//!         Self { button: Button::new("Tap", ButtonStyle::Filled), clicks: 0, dirty: true }
//!     }
//! }
//!
//! impl App for Counter {
//!     fn draw(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer) {
//!         if self.dirty {
//!             fb.clear(ctx.theme.background);
//!             self.button.rect = kon_sdk::Rect::new(48, 48, 320, 96);
//!             self.button.draw(fb, ctx.theme);
//!             fb.draw_text(
//!                 48,
//!                 200,
//!                 &format!("{} clicks", self.clicks),
//!                 TextStyle::sans(36),
//!                 ctx.theme.text,
//!             );
//!             self.dirty = false;
//!         }
//!     }
//!
//!     fn on_event(&mut self, _ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest {
//!         if let AppEvent::Touch(touch) = event {
//!             match self.button.handle(touch) {
//!                 ButtonEvent::Clicked => {
//!                     self.clicks += 1;
//!                     self.dirty = true;
//!                     RefreshRequest::Partial
//!                 }
//!                 ButtonEvent::Changed => {
//!                     self.dirty = true;
//!                     RefreshRequest::Partial
//!                 }
//!                 ButtonEvent::Ignored => RefreshRequest::None,
//!             }
//!         } else {
//!             RefreshRequest::None
//!         }
//!     }
//! }
//! ```

#![forbid(unsafe_code)]

pub use kon_hal::{
    Battery, BatteryInfo, BatteryState, Display, DisplayError, DisplayInfo, Frontlight,
    FrontlightLevel, InputEvent, Point, Power, PowerState, Rect, RefreshMode, Size, Surface,
    TouchEvent, TouchPhase,
};
pub use kon_render::{
    ascent as text_ascent, dither_to_mono, line_height as text_line_height, measure_text, Damage,
    FontFamily, FontWeight, Framebuffer, MonoBitmap, TextStyle,
};
pub use kon_ui::{
    centered_dialog_rect, columns, wrap_text, Align, Button, ButtonEvent, ButtonStyle, Dialog,
    DialogEvent, Icon, IconButton, Label, ListEvent, ListItem, ListView, ScrollEvent, ScrollView,
    Slider, SliderEvent, Stack, StatusBar, Theme,
};

/// What the runner should do after delivering an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RefreshRequest {
    /// Nothing on the panel changed.
    #[default]
    None,
    /// Redraw and update only damaged regions.
    Partial,
    /// Redraw and refresh the whole panel (page turns, ghosting cleanup).
    Full,
}

impl RefreshRequest {
    /// Combines multiple events handled in one batch, keeping the strongest
    /// request.
    pub fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Full, _) | (_, Self::Full) => Self::Full,
            (Self::Partial, _) | (_, Self::Partial) => Self::Partial,
            _ => Self::None,
        }
    }

    pub const fn is_some(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Platform events delivered to the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEvent {
    Touch(TouchEvent),
    Power(PowerState),
    /// The hardware/software back button.
    Back,
    /// The frontlight changed outside the application (hardware keys, web UI).
    Frontlight(FrontlightLevel),
}

/// Read-only hardware snapshot plus controlled device methods.
///
/// `draw` receives `&AppContext`, so it can read the snapshots but cannot
/// mutate devices. `on_event` receives `&mut AppContext` and changes devices
/// through [`Self::set_frontlight`] and [`Self::request_power`], which keep the
/// snapshot fields in sync.
pub struct AppContext<'a> {
    pub screen: Size,
    pub theme: &'a Theme,
    pub frontlight: FrontlightLevel,
    pub power: PowerState,
    pub battery: BatteryInfo,
    frontlight_device: &'a mut dyn Frontlight,
    power_device: &'a mut dyn Power,
}

impl<'a> AppContext<'a> {
    pub fn new(
        screen: Size,
        theme: &'a Theme,
        frontlight: &'a mut dyn Frontlight,
        power: &'a mut dyn Power,
        battery: &'a dyn Battery,
    ) -> Self {
        let frontlight_level = frontlight.level();
        let power_state = power.state();
        Self {
            screen,
            theme,
            frontlight: frontlight_level,
            power: power_state,
            battery: battery.info(),
            frontlight_device: frontlight,
            power_device: power,
        }
    }

    pub fn set_frontlight(&mut self, level: FrontlightLevel) {
        self.frontlight_device.set_level(level);
        self.frontlight = self.frontlight_device.level();
    }

    pub fn request_power(&mut self, state: PowerState) {
        self.power_device.request(state);
        self.power = self.power_device.state();
    }
}

/// A native KontikiOS application.
pub trait App {
    /// Draws the scene into the persistent framebuffer. Applications should
    /// draw only regions they marked dirty; the framebuffer records them.
    fn draw(&mut self, ctx: &AppContext<'_>, fb: &mut Framebuffer);

    /// Handles one platform event and states how the panel should update.
    fn on_event(&mut self, ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest;
}

#[cfg(test)]
mod tests {
    use super::{
        AppContext, Battery, BatteryInfo, BatteryState, Frontlight, FrontlightLevel, Power,
        PowerState, RefreshRequest, TextStyle, Theme,
    };

    struct TestFrontlight(FrontlightLevel);
    struct TestPower(PowerState);
    struct TestBattery(BatteryInfo);

    impl Frontlight for TestFrontlight {
        fn level(&self) -> FrontlightLevel {
            self.0
        }
        fn set_level(&mut self, level: FrontlightLevel) {
            self.0 = level;
        }
    }

    impl Power for TestPower {
        fn state(&self) -> PowerState {
            self.0
        }
        fn request(&mut self, state: PowerState) {
            self.0 = state;
        }
    }

    impl Battery for TestBattery {
        fn info(&self) -> BatteryInfo {
            self.0
        }
    }

    #[test]
    fn context_keeps_snapshots_in_sync_with_device_mutations() {
        let theme = Theme::default();
        let mut frontlight = TestFrontlight(FrontlightLevel::OFF);
        let mut power = TestPower(PowerState::Active);
        let battery = TestBattery(BatteryInfo::new(64, BatteryState::Discharging));
        let level = FrontlightLevel {
            white: 120,
            warm: 30,
        };
        {
            let mut ctx = AppContext::new(
                super::Size::new(800, 600),
                &theme,
                &mut frontlight,
                &mut power,
                &battery,
            );
            assert_eq!(ctx.frontlight, FrontlightLevel::OFF);
            assert_eq!(ctx.battery.percent, 64);
            ctx.set_frontlight(level);
            assert_eq!(ctx.frontlight, level);
            ctx.request_power(PowerState::Suspended);
            assert_eq!(ctx.power, PowerState::Suspended);
            assert!(ctx.theme.caption.size > 0);
        }
        assert_eq!(frontlight.level(), level);
        assert_eq!(power.state(), PowerState::Suspended);
        let _ = TextStyle::sans(24);
    }

    #[test]
    fn refresh_requests_merge_to_the_strongest_intent() {
        use RefreshRequest::{Full, None, Partial};
        assert_eq!(None.merge(Partial), Partial);
        assert_eq!(Partial.merge(None), Partial);
        assert_eq!(Partial.merge(Full), Full);
        assert_eq!(Full.merge(Partial), Full);
        assert_eq!(None.merge(None), None);
        assert!(!None.is_some());
    }
}
