//! What the crosshair does while a certain program is in front.

use rune::Shortcut;

use crate::desktop::Button;

/// Which crosshair a program gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The one in use everywhere else.
    Current,
    None,
    /// The profile with this id.
    Profile(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aiming {
    Nothing,
    /// Hide the crosshair while aiming.
    Hide,
    /// Show it only while aiming.
    Show,
}

impl Aiming {
    pub const ALL: [Self; 3] = [Self::Nothing, Self::Hide, Self::Show];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The key under `[apps]` in the config file.
    pub id: String,
    pub name: String,
    pub program: String,
    pub crosshair: Pick,
    pub aiming: Aiming,
    pub button: Button,
    /// The button switches aiming on and off, instead of being held.
    pub toggle: bool,
    /// To show or hide the crosshair, and to switch to the next profile. The outer `None` keeps
    /// the hotkey that applies everywhere.
    pub hotkeys: [Option<Option<Shortcut>>; 2],
}

impl Rule {
    /// A rule that changes nothing yet.
    pub fn new(id: String, name: String, program: String) -> Self {
        Self {
            id,
            name,
            program,
            crosshair: Pick::Current,
            aiming: Aiming::Nothing,
            button: Button::Right,
            toggle: false,
            hotkeys: [None, None],
        }
    }

    /// The hotkeys that work while this program is in front.
    pub fn hotkeys(&self, everywhere: &[Option<Shortcut>; 2]) -> [Option<Shortcut>; 2] {
        [0, 1].map(|i| self.hotkeys[i].clone().unwrap_or_else(|| everywhere[i].clone()))
    }
}
