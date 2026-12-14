//! Renders the demo reader's first frame without opening a window.
//!
//! Useful for CI, layout reviews and inspecting the UI over SSH. The output is
//! a binary PGM (1872x1404, 8-bit grayscale); open it with any image viewer.

use std::path::Path;

use kon_sdk::{App, AppContext, DisplayInfo, Framebuffer, Theme};
use kon_sim::{write_pgm, SimBattery, SimFrontlight, SimPower};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let screen = DisplayInfo::KONTIKI2.size;
    let theme = Theme::default();
    let mut app = kon_demo::DemoApp::new();
    let mut framebuffer = Framebuffer::new(screen);
    let mut frontlight = SimFrontlight::default();
    let mut power = SimPower::default();
    let battery = SimBattery::default();

    let ctx = AppContext::new(screen, &theme, &mut frontlight, &mut power, &battery);
    app.draw(&ctx, &mut framebuffer);

    let path = Path::new("headless-frame.pgm");
    write_pgm(path, screen.width, screen.height, framebuffer.pixels())?;
    println!("wrote {}", path.display());
    Ok(())
}
