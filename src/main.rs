//! An open crosshair overlay for games.
//!
//! The overlay is an ordinary transparent, click-through window that the desktop draws above the
//! game. It never opens, reads, hooks or injects into another process.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod autostart;
mod cli;
mod config;
mod model;
mod reticle;
mod ui;
mod update;

use std::process::ExitCode;

use app::Command;
use cli::USAGE;

fn main() -> ExitCode {
    // Rune's own headless flags (--snap, --tree, ...) pass through untouched.
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if let Some(code) = cli::run(&args) {
        return code;
    }
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let command = match words.first().copied() {
        Some("-h" | "--help" | "help") => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        // The updater asks this of a new version before it installs it.
        Some("-V" | "--version") => {
            println!("crosshair {}", update::VERSION);
            return ExitCode::SUCCESS;
        }
        Some(arg) if !arg.starts_with("--") => match Command::parse(&words) {
            Some(command) => Some(command),
            None => {
                eprint!("crosshair: unknown command '{arg}'\n\n{USAGE}");
                return ExitCode::from(2);
            }
        },
        _ => None,
    };
    app::run(command);
    ExitCode::SUCCESS
}
