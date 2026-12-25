//! Starting with the system, through whatever the system has for that: an autostart entry on
//! Linux, the registry on Windows, and the login items on macOS.

use rune::login_item::{self, LoginItemOptions, LoginItemStatus};

use crate::app::APP_ID;

fn options() -> LoginItemOptions {
    // macOS passes no arguments, so the settings window opens there.
    LoginItemOptions::new().app_id(APP_ID).display_name("Crosshair").arg("start")
}

/// Turns the start at login on or off. Blocks.
pub fn set(on: bool) -> Result<(), String> {
    match login_item::set_enabled_with(on, &options()) {
        Ok(LoginItemStatus::RequiresApproval) if on => Err("Allow Crosshair in your system's startup settings.".into()),
        Ok(_) => Ok(()),
        Err(error) => Err(format!("The start at login couldn't be changed: {error}")),
    }
}

/// Registers the start at login if the system knows nothing about it, as after moving the config
/// file to another computer. If someone turned it off in the system's settings, it stays off.
/// Blocks.
pub fn restore() -> Result<(), String> {
    if login_item::status_with(&options()) == LoginItemStatus::Disabled { set(true) } else { Ok(()) }
}
