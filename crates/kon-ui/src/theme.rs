//! Grayscale design tokens shared by all built-in widgets.

use kon_render::TextStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub background: u8,
    pub surface: u8,
    pub text: u8,
    pub muted: u8,
    pub border: u8,
    pub accent: u8,
    pub on_accent: u8,
    pub padding: i32,
    pub gap: i32,
    pub caption: TextStyle,
    pub body: TextStyle,
    pub subheading: TextStyle,
    pub heading: TextStyle,
    pub button: TextStyle,
    pub reader: TextStyle,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: 248,
            surface: 232,
            text: 16,
            muted: 96,
            border: 56,
            accent: 24,
            on_accent: 248,
            padding: 32,
            gap: 24,
            caption: TextStyle::sans(24),
            body: TextStyle::sans(30),
            subheading: TextStyle::sans_bold(34),
            heading: TextStyle::sans_bold(52),
            button: TextStyle::sans_bold(28),
            reader: TextStyle::serif(40),
        }
    }
}
