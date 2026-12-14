//! Simulator launcher for the KontikiOS demo reader.

use std::io;

fn parse_config() -> Result<kon_sim::SimConfig, io::Error> {
    let mut config = kon_sim::SimConfig::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scale" => {
                let value = args.next().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "--scale needs a value")
                })?;
                config.scale = value.parse().map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "scale must be a positive integer",
                    )
                })?;
            }
            "--help" | "-h" => {
                println!("usage: kon-demo [--scale N]");
                println!("  --scale 2  show the 1872x1404 panel in a 936x702 window (default)");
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
    Ok(config)
}

fn main() {
    if let Err(error) = run_demo() {
        eprintln!("kon-demo: {error}");
        std::process::exit(1);
    }
}

fn run_demo() -> Result<(), Box<dyn std::error::Error>> {
    let config = parse_config()?;
    kon_sim::run(kon_demo::DemoApp::new(), config)?;
    Ok(())
}
