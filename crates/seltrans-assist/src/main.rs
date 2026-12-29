#![cfg_attr(windows, windows_subsystem = "windows")]
fn main() {
    #[cfg(windows)]
    if seltrans_assist::run_helper().is_err() {
        std::process::exit(1);
    }
    #[cfg(not(windows))]
    eprintln!("The selection assistant requires Windows.");
}
