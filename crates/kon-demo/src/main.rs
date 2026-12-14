//! Launcher for the KontikiOS demo reader.

use std::io;
use std::path::PathBuf;

use kon_host::Host;
use kon_sdk::{DisplayInfo, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Desktop,
    Headless,
}

struct Cli {
    mode: Mode,
    scale: u32,
    out: PathBuf,
}

impl Default for Cli {
    fn default() -> Self {
        Self {
            mode: Mode::Desktop,
            scale: 2,
            out: PathBuf::from("kon-frame.png"),
        }
    }
}

fn parse() -> Result<Cli, io::Error> {
    let mut cli = Cli::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scale" => {
                let value = args.next().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "--scale needs a value")
                })?;
                cli.scale = value.parse().map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "scale must be a positive integer",
                    )
                })?;
            }
            "--headless" => cli.mode = Mode::Headless,
            "--out" => {
                let value = args.next().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "--out needs a path")
                })?;
                cli.out = PathBuf::from(value);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unknown argument: {other}"),
                ));
            }
        }
    }
    Ok(cli)
}

fn print_help() {
    println!("usage: kon-demo [MODE] [OPTIONS]");
    println!();
    println!("Modes:");
    println!("  (default)        desktop window (minifb)");
    println!("  --headless       render one frame to disk, no window");
    println!();
    println!("Options:");
    println!("  --scale N        desktop window scale (default 2)");
    println!("  --out PATH       headless output: .png (default) or .pgm");
}

fn main() {
    if let Err(error) = run() {
        eprintln!("kon-demo: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = parse()?;
    match cli.mode {
        Mode::Desktop => {
            let config = kon_sim::SimConfig {
                scale: cli.scale,
                ..kon_sim::SimConfig::default()
            };
            kon_sim::run(kon_demo::DemoApp::new(), config)?;
        }
        Mode::Headless => render_frame(&cli.out)?,
    }
    Ok(())
}

fn render_frame(path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let screen = DisplayInfo::KONTIKI2.size;
    let mut host = Host::new(
        kon_demo::DemoApp::new(),
        screen,
        Theme::default(),
        kon_sim::SimFrontlight::default(),
        kon_sim::SimPower::default(),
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
        kon_sim::write_png(
            path,
            screen.width,
            screen.height,
            host.framebuffer().pixels(),
        )?;
    }
    println!("wrote {}", path.display());
    Ok(())
}
