//! CPU-first grayscale rendering for E-Ink.
//!
//! The renderer owns no window, device node or refresh policy. It draws into a
//! `Gray8` framebuffer and records damaged rectangles; a HAL `Display`
//! implementation decides how those rectangles reach the panel.
//!
//! Text is rasterized from bundled DejaVu TrueType fonts through `fontdue`,
//! covering Latin, Cyrillic, Greek and common punctuation. It is a single-run
//! rasterizer with kerning; complex-script shaping remains out of scope.

#![forbid(unsafe_code)]

pub mod damage;
pub mod dither;
pub mod font;
mod framebuffer;
pub mod png;

pub use damage::Damage;
pub use dither::{dither_to_mono, MonoBitmap};
pub use font::{ascent, line_height, FontFamily, FontWeight, TextStyle};
pub use framebuffer::{measure_text, Framebuffer};
pub use kon_hal::{Rect, Size, Surface};
pub use png::{encode_png, write_png};
