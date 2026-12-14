//! Shared CLI and launch modes for KontikiOS applications.
//!
//! Keeps `kon-demo`, `kon-shell` and `kon-settings` consistent: desktop window
//! (optional `desktop` feature), browser simulator, or one headless PNG/PGM
//! frame. The public SDK and application crates do not depend on this crate.

#![forbid(unsafe_code)]

use std::io;
use std::path::PathBuf;

use kon_host::Host;
use kon_sdk::{App, DisplayInfo, Theme};
use kon_sim::{SimBattery, SimFrontlight, SimPower};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Desktop,
    Web,
    Headless,
}

#[derive(Debug, Clone)]
pub struct Cli {
    pub mode: Mode,
    pub scale: u32,
    pub out: PathBuf,
    pub bind: String,
    pub port: u16,
    pub token: Option<String>,
}

impl Default for Cli {
    fn default() -> Self {
        Self {
            mode: Mode::Desktop,
            scale: 2,
            out: PathBuf::from("kon-frame.png"),
            bind: String::from("127.0.0.1"),
            port: 7800,
            token: None,
        }
    }
}

impl Cli {
    pub fn parse(program: &str, args: impl IntoIterator<Item = String>) -> io::Result<Self> {
        let mut cli = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--scale" => {
                    cli.scale = value(&mut args, "--scale")?
                        .parse()
                        .map_err(|_| invalid("scale must be a positive integer"))?
                }
                "--headless" => cli.mode = Mode::Headless,
                "--web" => cli.mode = Mode::Web,
                "--out" => cli.out = PathBuf::from(value(&mut args, "--out")?),
                "--bind" => cli.bind = value(&mut args, "--bind")?,
                "--port" => {
                    cli.port = value(&mut args, "--port")?
                        .parse()
                        .map_err(|_| invalid("port must be an integer between 0 and 65535"))?
                }
                "--token" => cli.token = Some(value(&mut args, "--token")?),
                "--help" | "-h" => {
                    print_help(program);
                    std::process::exit(0);
                }
                other => return Err(invalid(format!("unknown argument: {other}"))),
            }
        }
        if cli.scale == 0 {
            return Err(invalid("scale must be a positive integer"));
        }
        Ok(cli)
    }
}

fn value(args: &mut impl Iterator<Item = String>, name: &str) -> io::Result<String> {
    args.next()
        .ok_or_else(|| invalid(format!("{name} needs a value")))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

pub fn print_help(program: &str) {
    println!("usage: {program} [MODE] [OPTIONS]");
    println!();
    println!("Modes:");
    println!("  (default)        desktop window (minifb, when built with `desktop`)");
    println!("  --web            browser simulator over HTTP/WebSocket");
    println!("  --headless       render one frame to disk, no window");
    println!();
    println!("Options:");
    println!("  --scale N        desktop window scale (default 2)");
    println!("  --out PATH       headless output: .png (default) or .pgm");
    println!("  --bind ADDR      web bind address (default 127.0.0.1)");
    println!("  --port PORT      web port (default 7800, 0 = pick one)");
    println!("  --token TOKEN    require ?token=TOKEN on every web route");
}

/// Parses arguments, constructs the app and runs the selected mode.
pub fn run<A: App + Send + 'static>(
    program: &str,
    make_app: impl FnOnce() -> A,
) -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse(program, std::env::args().skip(1))?;
    match cli.mode {
        Mode::Desktop => run_desktop(cli, make_app),
        Mode::Web => {
            let config = kon_sim_web::WebConfig {
                bind: cli.bind,
                port: cli.port,
                token: cli.token,
            };
            kon_sim_web::run(make_app(), config)?;
            Ok(())
        }
        Mode::Headless => render_frame(make_app(), &cli.out),
    }
}

#[cfg(feature = "desktop")]
fn run_desktop<A: App>(
    cli: Cli,
    make_app: impl FnOnce() -> A,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = kon_sim::SimConfig {
        scale: cli.scale,
        ..kon_sim::SimConfig::default()
    };
    kon_sim::run(make_app(), config)?;
    Ok(())
}

#[cfg(not(feature = "desktop"))]
fn run_desktop<A: App>(
    _cli: Cli,
    _make_app: impl FnOnce() -> A,
) -> Result<(), Box<dyn std::error::Error>> {
    Err("desktop window support was not compiled; use --web or --headless".into())
}

/// Renders one frame through the same host path as the simulators.
pub fn render_frame<A: App>(
    app: A,
    path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let screen = DisplayInfo::KONTIKI2.size;
    let mut host = Host::new(
        app,
        screen,
        Theme::default(),
        SimFrontlight::default(),
        SimPower::default(),
        SimBattery::default(),
    );
    host.start();

    if path.extension().is_some_and(|ext| ext == "pgm") {
        kon_sim::write_pgm(
            path,
            screen.width,
            screen.height,
            host.framebuffer().pixels(),
        )?;
    } else {
        kon_render::write_png(
            path,
            screen.width,
            screen.height,
            host.framebuffer().pixels(),
        )?;
    }
    println!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modes_and_options() {
        let cli = Cli::parse(
            "app",
            [
                "--web", "--bind", "0.0.0.0", "--port", "9000", "--token", "t",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();
        assert_eq!(cli.mode, Mode::Web);
        assert_eq!(cli.bind, "0.0.0.0");
        assert_eq!(cli.port, 9000);
        assert_eq!(cli.token.as_deref(), Some("t"));
    }

    #[test]
    fn rejects_bad_values() {
        assert!(Cli::parse("app", ["--scale", "0"].into_iter().map(String::from)).is_err());
        assert!(Cli::parse("app", ["--unknown"].into_iter().map(String::from)).is_err());
    }
}
