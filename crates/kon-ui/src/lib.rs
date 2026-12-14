//! Small retained widget kit for event-driven E-Ink applications.
//!
//! Widgets do not hold timers and do not repaint themselves. `handle` reports
//! whether a redraw is needed, and the application chooses which rectangles to
//! draw. That is what keeps partial refresh honest on E-Ink.

#![forbid(unsafe_code)]

pub mod button;
mod capture;
pub mod dialog;
pub mod icon;
pub mod icon_button;
pub mod label;
pub mod layout;
pub mod list_view;
pub mod scroll;
pub mod slider;
pub mod status_bar;
pub mod text;
pub mod theme;

pub use button::{Button, ButtonEvent, ButtonStyle};
pub use dialog::{centered_rect as centered_dialog_rect, Dialog, DialogEvent};
pub use icon::Icon;
pub use icon_button::IconButton;
pub use label::{Align, Label};
pub use layout::{columns, Stack};
pub use list_view::{ListEvent, ListItem, ListView};
pub use scroll::{ScrollEvent, ScrollView};
pub use slider::{Slider, SliderEvent};
pub use status_bar::StatusBar;
pub use text::wrap_text;
pub use theme::Theme;
