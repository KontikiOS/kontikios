//! CPU-first grayscale rendering for E-Ink.
//!
//! The renderer owns no window, device node or refresh policy. It draws into a
//! `Gray8` framebuffer and records damaged rectangles; a HAL `Display`
//! implementation decides how those rectangles reach the panel.
//!
//! Text uses the bundled 8x8 monochrome font and is drawn scaled. This is
//! intentionally a small embedded bitmap renderer, not a shaping engine.

#![forbid(unsafe_code)]

pub mod damage;
pub mod dither;
mod framebuffer;
pub mod png;

pub use damage::Damage;
pub use dither::{dither_to_mono, MonoBitmap};
pub use framebuffer::{measure_text, Framebuffer};
pub use kon_hal::{Rect, Size, Surface};
pub use png::{encode_png, write_png};
