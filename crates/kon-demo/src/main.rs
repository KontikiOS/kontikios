//! Launcher for the KontikiOS demo reader.

use std::io;
use std::path::PathBuf;

use kon_host::Host;
use kon_sdk::{DisplayInfo, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Desktop,
    Web,
    Headless,
}

struct Cli {
    mode: Mode,
    scale: u32,
    out: PathBuf,
    bind: String,
    port: u16,
    token: Option<String>,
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

fn parse() -> Result<Cli, io::Error> {
    let mut cli = Cli::default();
    let mut args = std::env::args().skip(1);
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
                print_help();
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

fn value(args: &mut impl Iterator<Item = String>, name: &str) -> Result<String, io::Error> {
    args.next()
        .ok_or_else(|| invalid(format!("{name} needs a value")))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn print_help() {
    println!("usage: kon-demo [MODE] [OPTIONS]");
    println!();
    println!("Modes:");
    println!("  (default)        desktop window (minifb)");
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
        Mode::Web => {
            let config = kon_sim_web::WebConfig {
                bind: cli.bind,
                port: cli.port,
                token: cli.token,
            };
            kon_sim_web::run(kon_demo::DemoApp::new(), config)?;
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
