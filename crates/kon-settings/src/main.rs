//! Standalone settings application launcher.

fn main() {
    if let Err(error) = kon_cli::run("kon-settings", kon_settings::SettingsApp::new) {
        eprintln!("kon-settings: {error}");
        std::process::exit(1);
    }
}
