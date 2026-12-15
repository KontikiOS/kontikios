//! Event loop and simulator configuration.

use std::fmt;
use std::path::PathBuf;

use kon_hal::{Display, Point, RefreshMode};
use kon_host::{Host, Update};
use kon_sdk::{App, Battery, Frontlight, Power, Theme};
use minifb::{Key, KeyRepeat, MouseButton, MouseMode};

use crate::display::SimDisplay;
use crate::scale::window_to_panel;
use crate::{SimBattery, SimFrontlight, SimPower};

#[derive(Debug, Clone)]
pub struct SimConfig {
    /// Display scale: 2 shows the 1872x1404 panel in a 936x702 window.
    pub scale: u32,
    /// Directory for PGM screenshots. Relative paths use the process cwd.
    pub screenshot_dir: PathBuf,
    pub title: String,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            scale: 2,
            screenshot_dir: PathBuf::from("screenshots"),
            title: String::from("KontikiOS Simulator"),
        }
    }
}

#[derive(Debug)]
pub enum SimError {
    Window(String),
    Io(std::io::Error),
    Display(kon_hal::DisplayError),
    InvalidScale,
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Window(reason) => write!(f, "window error: {reason}"),
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::Display(error) => write!(f, "{error}"),
            Self::InvalidScale => write!(f, "simulator scale must be at least 1"),
        }
    }
}

impl std::error::Error for SimError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Display(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for SimError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<kon_hal::DisplayError> for SimError {
    fn from(error: kon_hal::DisplayError) -> Self {
        Self::Display(error)
    }
}

impl From<minifb::Error> for SimError {
    fn from(error: minifb::Error) -> Self {
        Self::Window(error.to_string())
    }
}

/// Runs an application in the desktop simulator until the window is closed.
pub fn run<A: App>(app: A, config: SimConfig) -> Result<(), SimError> {
    let mut display = SimDisplay::new(&config)?;
    let screen = display.info().size;
    let mut host = Host::new(
        app,
        screen,
        Theme::default(),
        SimFrontlight::default(),
        SimPower::default(),
        SimBattery::default(),
    );
    let update = host.start();
    present(&mut display, &mut host, &update)?;

    println!(
        "KontikiOS Simulator | {}x{} Gray8 | window {}x{} | overdraw at {}x",
        screen.width,
        screen.height,
        display.window_size().0,
        display.window_size().1,
        config.scale
    );
    println!(
        "mouse = touchscreen | S screenshot | D damage overlay | F full refresh | P power | B back | Q/Esc quit"
    );

    loop {
        display.pump()?;
        if !display.window().is_open() {
            break;
        }

        let mut quit = false;
        let mut take_screenshot = false;
        let mut toggle_overlay = false;
        let mut full_refresh = false;
        let mut power_button = false;
        let mut back_button = false;
        {
            let window = display.window();
            for key in window.get_keys_pressed(KeyRepeat::No) {
                match key {
                    Key::Q | Key::Escape => quit = true,
                    Key::S => take_screenshot = true,
                    Key::D => toggle_overlay = true,
                    Key::F => full_refresh = true,
                    Key::P => power_button = true,
                    Key::B => back_button = true,
                    _ => {}
                }
            }
        }
        if quit {
            break;
        }
        if toggle_overlay {
            let enabled = display.toggle_overlay();
            println!("damage overlay: {}", if enabled { "on" } else { "off" });
        }
        if take_screenshot {
            let path = display.screenshot()?;
            println!("screenshot: {}", path.display());
        }
        if full_refresh {
            let update = host.force_full();
            present(&mut display, &mut host, &update)?;
        }
        if power_button {
            let update = host.press_power();
            present(&mut display, &mut host, &update)?;
        }
        if back_button {
            let update = host.back();
            present(&mut display, &mut host, &update)?;
        }

        let window_size = display.window_size();
        let (down, panel_point) = {
            let window = display.window();
            let down = window.get_mouse_down(MouseButton::Left);
            let point = window
                .get_mouse_pos(MouseMode::Clamp)
                .map(|position| window_to_panel(position, window_size, screen))
                .unwrap_or(Point::default());
            (down, point)
        };

        let update = host.pointer(panel_point, down);
        present(&mut display, &mut host, &update)?;
    }

    Ok(())
}

fn present<A: App, F: Frontlight, P: Power, B: Battery>(
    display: &mut SimDisplay,
    host: &mut Host<A, F, P, B>,
    update: &Update,
) -> Result<(), SimError> {
    if let Some(mode) = update.mode {
        let damage = if mode == RefreshMode::Full {
            &[][..]
        } else {
            update.damage.rects()
        };
        let result = host
            .framebuffer()
            .surface()
            .map_err(SimError::Display)
            .and_then(|surface| {
                display
                    .present(surface, damage, mode)
                    .map_err(SimError::Display)
            })
            .and_then(|()| display.wait().map_err(SimError::Display));
        match result {
            Ok(()) => host.present_succeeded(),
            Err(e) => {
                // Never drop unconfirmed damage: re-queue it for the next
                // commit before surfacing the backend error.
                host.present_failed();
                return Err(e);
            }
        }
    }
    Ok(())
}
