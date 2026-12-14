//! Event loop and simulator configuration.

use std::fmt;
use std::path::PathBuf;

use kon_hal::{Display, Point, Power, PowerState, RefreshMode, TouchEvent, TouchPhase};
use kon_sdk::{App, AppContext, AppEvent, Framebuffer, RefreshRequest, Theme};
use minifb::{Key, KeyRepeat, MouseButton, MouseMode};

use crate::display::SimDisplay;
use crate::scale::window_to_panel;
use crate::{SimFrontlight, SimPower};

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
pub fn run<A: App>(mut app: A, config: SimConfig) -> Result<(), SimError> {
    let mut display = SimDisplay::new(&config)?;
    let screen = display.info().size;
    let mut frontlight = SimFrontlight::default();
    let mut power = SimPower::default();
    let theme = Theme::default();
    let mut framebuffer = Framebuffer::new(screen);

    {
        let ctx = AppContext {
            screen,
            theme: &theme,
            frontlight: &mut frontlight,
            power: &mut power,
        };
        app.draw(&ctx, &mut framebuffer);
    }
    let initial_damage = framebuffer.take_damage();
    display.present(
        framebuffer.surface(),
        initial_damage.rects(),
        RefreshMode::Full,
    )?;

    println!(
        "KontikiOS Simulator | {}x{} Gray8 | window {}x{} | overdraw at {}x",
        screen.width,
        screen.height,
        display.window_size().0,
        display.window_size().1,
        config.scale
    );
    println!("mouse = touchscreen | S screenshot | D damage overlay | F full refresh | Q/Esc quit");

    let mut pointer_down = false;
    let mut last_panel_point = Point::default();

    loop {
        display.pump()?;
        if !display.window().is_open() {
            break;
        }

        let mut quit = false;
        let mut take_screenshot = false;
        let mut toggle_overlay = false;
        let mut full_refresh = false;
        {
            let window = display.window();
            for key in window.get_keys_pressed(KeyRepeat::No) {
                match key {
                    Key::Q | Key::Escape => quit = true,
                    Key::S => take_screenshot = true,
                    Key::D => toggle_overlay = true,
                    Key::F => full_refresh = true,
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
            display.present(framebuffer.surface(), &[], RefreshMode::Full)?;
        }

        let window_size = display.window_size();
        let (down, panel_point) = {
            let window = display.window();
            let down = window.get_mouse_down(MouseButton::Left);
            let point = window
                .get_mouse_pos(MouseMode::Clamp)
                .map(|position| window_to_panel(position, window_size, screen))
                .unwrap_or(last_panel_point);
            (down, point)
        };

        let wake = down && !pointer_down && power.state() == PowerState::Suspended;
        if wake {
            power.request(PowerState::Active);
        }

        let mut request = RefreshRequest::None;
        {
            let mut ctx = AppContext {
                screen,
                theme: &theme,
                frontlight: &mut frontlight,
                power: &mut power,
            };

            if wake {
                request =
                    request.merge(app.on_event(&mut ctx, AppEvent::Power(PowerState::Active)));
            }

            if down && !pointer_down {
                if !wake {
                    request = request.merge(app.on_event(
                        &mut ctx,
                        AppEvent::Touch(TouchEvent {
                            id: 0,
                            phase: TouchPhase::Down,
                            x: panel_point.x,
                            y: panel_point.y,
                        }),
                    ));
                }
                pointer_down = true;
            } else if down && pointer_down && panel_point != last_panel_point {
                request = request.merge(app.on_event(
                    &mut ctx,
                    AppEvent::Touch(TouchEvent {
                        id: 0,
                        phase: TouchPhase::Move,
                        x: panel_point.x,
                        y: panel_point.y,
                    }),
                ));
            } else if !down && pointer_down {
                request = request.merge(app.on_event(
                    &mut ctx,
                    AppEvent::Touch(TouchEvent {
                        id: 0,
                        phase: TouchPhase::Up,
                        x: panel_point.x,
                        y: panel_point.y,
                    }),
                ));
                pointer_down = false;
            }
            last_panel_point = panel_point;

            if request.is_some() {
                app.draw(&ctx, &mut framebuffer);
                let mode = if request == RefreshRequest::Full {
                    RefreshMode::Full
                } else {
                    RefreshMode::Partial
                };
                let damage = framebuffer.take_damage();
                if mode == RefreshMode::Full || !damage.is_empty() {
                    display.present(framebuffer.surface(), damage.rects(), mode)?;
                }
            }
        }
    }

    Ok(())
}
