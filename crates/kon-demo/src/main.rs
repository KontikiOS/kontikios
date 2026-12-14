//! Launcher for the KontikiOS demo reader.

fn main() {
    if let Err(error) = kon_cli::run("kon-demo", kon_demo::DemoApp::new) {
        eprintln!("kon-demo: {error}");
        std::process::exit(1);
    }
}
