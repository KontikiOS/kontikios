//! Simulated E-Ink panel backed by a minifb window.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kon_hal::{Display, DisplayError, DisplayInfo, Rect, RefreshMode, Surface};
use minifb::{Window, WindowOptions};

use crate::capture;
use crate::raster;
use crate::runner::{SimConfig, SimError};

/// A simulator display that shows the panel at `1/scale` size.
pub struct SimDisplay {
    window: Window,
    base_title: String,
    info: DisplayInfo,
    scale: u32,
    window_size: (usize, usize),
    rgb: Vec<u32>,
    last_frame: Vec<u8>,
    last_damage: Vec<Rect>,
    overlay: bool,
    screenshot_dir: PathBuf,
    screenshot_index: u32,
}

impl SimDisplay {
    pub fn new(config: &SimConfig) -> Result<Self, SimError> {
        if config.scale == 0 {
            return Err(SimError::InvalidScale);
        }
        let info = DisplayInfo::KONTIKI2;
        let window_size = (
            (info.size.width / config.scale).max(1) as usize,
            (info.size.height / config.scale).max(1) as usize,
        );
        let mut window = Window::new(
            &config.title,
            window_size.0,
            window_size.1,
            WindowOptions::default(),
        )?;
        window.set_target_fps(60);

        let mut display = Self {
            window,
            base_title: config.title.clone(),
            info,
            scale: config.scale,
            window_size,
            rgb: vec![0; window_size.0 * window_size.1],
            last_frame: vec![255; info.size.area()],
            last_damage: vec![Rect::from_size(info.size)],
            overlay: false,
            screenshot_dir: config.screenshot_dir.clone(),
            screenshot_index: 0,
        };
        display.render_rgb();
        Ok(display)
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn info(&self) -> DisplayInfo {
        self.info
    }

    pub fn window_size(&self) -> (usize, usize) {
        self.window_size
    }

    pub fn overlay(&self) -> bool {
        self.overlay
    }

    pub fn toggle_overlay(&mut self) -> bool {
        self.overlay = !self.overlay;
        self.render_rgb();
        self.overlay
    }

    /// Polls window events and keeps the window texture current. This is not a
    /// panel refresh: the simulated panel only updates in `Display::present`.
    pub fn pump(&mut self) -> Result<(), SimError> {
        self.window
            .update_with_buffer(&self.rgb, self.window_size.0, self.window_size.1)?;
        Ok(())
    }

    /// Saves the last panel frame as a binary PGM. The visual overlay is not
    /// included.
    pub fn screenshot(&mut self) -> Result<PathBuf, SimError> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        self.screenshot_index += 1;
        let path = self
            .screenshot_dir
            .join(format!("kon-{stamp}-{:03}.pgm", self.screenshot_index));
        capture::write_pgm(
            &path,
            self.info.size.width,
            self.info.size.height,
            &self.last_frame,
        )?;
        Ok(path)
    }

    fn panel_bounds(&self) -> Rect {
        Rect::from_size(self.info.size)
    }

    fn render_rgb(&mut self) {
        self.rgb = raster::render(
            &self.last_frame,
            self.info.size,
            self.window_size,
            self.scale,
            &self.last_damage,
            self.overlay,
        );
    }
}

impl Display for SimDisplay {
    fn info(&self) -> DisplayInfo {
        self.info
    }

    fn present(
        &mut self,
        frame: Surface<'_>,
        damage: &[Rect],
        mode: RefreshMode,
    ) -> Result<(), DisplayError> {
        if frame.size() != self.info.size {
            return Err(DisplayError::InvalidSurface(
                "surface does not match the simulated panel",
            ));
        }

        let row_width = self.info.size.width as usize;
        for y in 0..self.info.size.height as usize {
            let source = frame
                .row(y as u32)
                .ok_or(DisplayError::InvalidSurface("missing row"))?;
            self.last_frame[y * row_width..(y + 1) * row_width].copy_from_slice(source);
        }

        self.last_damage = if mode == RefreshMode::Full {
            vec![self.panel_bounds()]
        } else {
            damage
                .iter()
                .copied()
                .filter(|rect| !rect.is_empty())
                .collect()
        };

        if mode == RefreshMode::Partial && self.last_damage.is_empty() {
            return Ok(());
        }

        self.render_rgb();
        self.window
            .update_with_buffer(&self.rgb, self.window_size.0, self.window_size.1)
            .map_err(|error| DisplayError::Backend(error.to_string()))?;

        let label = match mode {
            RefreshMode::Partial => "partial",
            RefreshMode::Full => "full",
        };
        self.window.set_title(&format!(
            "{} | {} | {} rect(s)",
            self.base_title,
            label,
            self.last_damage.len()
        ));

        let area: usize = self
            .last_damage
            .iter()
            .map(|rect| rect.width.max(0) as usize * rect.height.max(0) as usize)
            .sum();
        println!(
            "refresh: {label} | {} rect(s) | {area} px",
            self.last_damage.len()
        );
        Ok(())
    }
}
