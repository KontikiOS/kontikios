//! Host simulator for KontikiOS applications.
//!
//! The simulator implements the same HAL traits as a future panel backend:
//! it owns a 1872x1404 `Gray8` surface, maps the mouse to a touchscreen, saves
//! screenshots and visualizes the damage rectangles sent with each refresh.
//!
//! It does not model waveform timing, ghosting, temperature or VCOM. Those
//! belong to the real display backend and must be verified on hardware.
//!
//! The `desktop` feature (enabled by default) pulls in `minifb` for a windowed
//! runner. Disabling default features keeps PGM/PNG export and the memory
//! devices available for headless and cross-compiled builds.

#![forbid(unsafe_code)]

mod capture;
#[cfg(feature = "desktop")]
mod display;
#[cfg(feature = "desktop")]
mod raster;
#[cfg(feature = "desktop")]
mod runner;
#[cfg(feature = "desktop")]
mod scale;

pub use capture::write_pgm;
#[cfg(feature = "desktop")]
pub use display::SimDisplay;
pub use kon_host::{
    MemoryBattery as SimBattery, MemoryFrontlight as SimFrontlight, MemoryPower as SimPower,
};
pub use kon_render::{encode_png, write_png};
#[cfg(feature = "desktop")]
pub use runner::{run, SimConfig, SimError};
#[cfg(feature = "desktop")]
pub use scale::window_to_panel;
