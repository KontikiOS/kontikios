//! Public interface for native KontikiOS applications.
//!
//! An application implements [`App`]. The platform runner owns the display,
//! frontlight and power backends, delivers [`AppEvent`]s and calls [`App::draw`]
//! only when the application asks for a refresh. This is the same contract the
//! simulator implements today and a future `kon-display` / DRM-KMS runner can
//! implement without changing applications.
//!
//! ```
//! use kon_sdk::{App, AppContext, AppEvent, Button, ButtonStyle, Framebuffer, RefreshRequest};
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
//!             fb.draw_text(48, 200, &format!("{} clicks", self.clicks), 3, ctx.theme.text);
//!             self.dirty = false;
//!         }
//!     }
//!
//!     fn on_event(&mut self, _ctx: &mut AppContext<'_>, event: AppEvent) -> RefreshRequest {
//!         if let AppEvent::Touch(touch) = event {
//!             match self.button.handle(touch) {
//!                 kon_sdk::ButtonEvent::Clicked => {
//!                     self.clicks += 1;
//!                     self.dirty = true;
//!                     RefreshRequest::Partial
//!                 }
//!                 kon_sdk::ButtonEvent::Changed => {
//!                     self.dirty = true;
//!                     RefreshRequest::Partial
//!                 }
//!                 kon_sdk::ButtonEvent::Ignored => RefreshRequest::None,
//!             }
//!         } else {
//!             RefreshRequest::None
//!         }
//!     }
//! }
//! ```

#![forbid(unsafe_code)]

pub use kon_hal::{
    Display, DisplayError, DisplayInfo, Frontlight, FrontlightLevel, InputEvent, Point, Power,
    PowerState, Rect, RefreshMode, Size, Surface, TouchEvent, TouchPhase,
};
pub use kon_render::{dither_to_mono, measure_text, Damage, Framebuffer, MonoBitmap};
pub use kon_ui::{
    columns, wrap_text, Align, Button, ButtonEvent, ButtonStyle, Label, Stack, Theme,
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
}

/// Backends and design tokens available while handling an event or drawing.
pub struct AppContext<'a> {
    pub screen: Size,
    pub theme: &'a Theme,
    pub frontlight: &'a mut dyn Frontlight,
    pub power: &'a mut dyn Power,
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
    use super::RefreshRequest;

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
