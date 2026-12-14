//! Backend-independent hardware contracts for KontikiOS applications.
//!
//! The HAL deliberately contains no Linux device nodes, ioctl numbers or
//! panel-register definitions. The simulator implements these traits today;
//! a future DRM/KMS backend, or a stock-kernel `sepdc`/fbdev backend, can be
//! added without changing applications.
//!
//! The only display format defined here is 8-bit grayscale. Packing, waveform
//! selection, VCOM, temperature compensation and power sequencing belong to
//! the display backend, not to the application or renderer.

#![forbid(unsafe_code)]

pub mod battery;
pub mod display;
pub mod frontlight;
pub mod geometry;
pub mod input;
pub mod power;

pub use battery::{Battery, BatteryInfo, BatteryState};
pub use display::{
    Display, DisplayError, DisplayInfo, PixelFormat, RefreshMode, Surface, PANEL_HEIGHT,
    PANEL_WIDTH,
};
pub use frontlight::{Frontlight, FrontlightLevel};
pub use geometry::{Point, Rect, Size};
pub use input::{InputEvent, TouchEvent, TouchPhase};
pub use power::{Power, PowerState};
