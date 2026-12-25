//! An open crosshair overlay for games.
//!
//! The overlay is an ordinary transparent, click-through window that the desktop draws above the
//! game. It never opens, reads, hooks or injects into another process.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod model;
mod reticle;
mod ui;
mod update;

use std::process::ExitCode;

use app::Command;

const USAGE: &str = "\
Usage: crosshair [COMMAND]

Without a command, opens the settings window. Commands also reach a running instance,
so you can bind them to keys in your desktop:

  toggle   show or hide the crosshair
  show     show the crosshair
  hide     hide the crosshair
  next     switch to the next profile
  quit     quit
";

fn main() -> ExitCode {
    // Rune's own headless flags (--snap, --tree, ...) pass through untouched.
    let command = match std::env::args().nth(1).as_deref() {
        Some("-h" | "--help" | "help") => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        // The updater asks this of a new version before it installs it.
        Some("-V" | "--version") => {
            println!("crosshair {}", update::VERSION);
            return ExitCode::SUCCESS;
        }
        Some(arg) if !arg.starts_with("--") => match Command::parse(arg) {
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
