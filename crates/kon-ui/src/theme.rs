//! Grayscale design tokens shared by all built-in widgets.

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
    pub caption_scale: u32,
    pub body_scale: u32,
    pub heading_scale: u32,
    pub button_scale: u32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: 248,
            surface: 236,
            text: 18,
            muted: 104,
            border: 64,
            accent: 32,
            on_accent: 248,
            padding: 32,
            gap: 24,
            caption_scale: 2,
            body_scale: 3,
            heading_scale: 5,
            button_scale: 3,
        }
    }
}
