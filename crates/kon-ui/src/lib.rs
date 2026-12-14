//! Small retained widget kit for event-driven E-Ink applications.
//!
//! Widgets do not hold timers and do not repaint themselves. `handle` reports
//! whether a redraw is needed, and the application chooses which rectangles to
//! draw. That is what keeps partial refresh honest on E-Ink.

#![forbid(unsafe_code)]

pub mod button;
pub mod label;
pub mod layout;
pub mod text;
pub mod theme;

pub use button::{Button, ButtonEvent, ButtonStyle};
pub use label::{Align, Label};
pub use layout::{columns, Stack};
pub use text::wrap_text;
pub use theme::Theme;
