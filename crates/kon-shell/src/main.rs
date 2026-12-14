//! KontikiOS home screen launcher.

fn main() {
    if let Err(error) = kon_cli::run("kon-shell", kon_shell::ShellApp::new) {
        eprintln!("kon-shell: {error}");
        std::process::exit(1);
    }
}
