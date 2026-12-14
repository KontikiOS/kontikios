//! Host simulator for KontikiOS applications.
//!
//! The simulator implements the same HAL traits as a future panel backend:
//! it owns a 1872x1404 `Gray8` surface, maps the mouse to a touchscreen, saves
//! screenshots and visualizes the damage rectangles sent with each refresh.
//!
//! It does not model waveform timing, ghosting, temperature or VCOM. Those
//! belong to the real display backend and must be verified on hardware.

#![forbid(unsafe_code)]

mod capture;
mod display;
mod raster;
mod runner;
mod scale;

pub use capture::write_pgm;
pub use display::SimDisplay;
pub use kon_host::{MemoryFrontlight as SimFrontlight, MemoryPower as SimPower};
pub use kon_render::{encode_png, write_png};
pub use runner::{run, SimConfig, SimError};
pub use scale::window_to_panel;
