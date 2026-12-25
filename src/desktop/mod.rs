//! What happens outside the app's own windows: which program is in front, and whether a mouse
//! button is held. It only asks the system, a few times a second, and never touches a program.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use rune::Shortcut;

#[cfg(target_os = "linux")]
pub mod hyprland;
#[cfg(target_os = "linux")]
mod icons;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

/// How often to look which program is in front.
const LOOK: Duration = Duration::from_millis(250);
/// How often to look at a mouse button that a program in front uses.
const POLL: Duration = Duration::from_millis(8);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// What the config file calls it: `RustClient.exe`, a window class, or a bundle id.
    pub name: String,
    /// Another name it goes by.
    pub alias: Option<String>,
    /// The title of its window, or empty.
    pub title: String,
    /// A file that `ImageCache::app_icon` reads its icon from. Only [`open_programs`] looks for it.
    pub icon: Option<PathBuf>,
}

impl Program {
    pub fn is(&self, wanted: &str) -> bool {
        // A game has the same name everywhere, except for the ending.
        let plain = |name: &str| {
            let name = name.trim().to_lowercase();
            name.strip_suffix(".exe").map(Into::into).unwrap_or(name)
        };
        let wanted = plain(wanted);
        plain(&self.name) == wanted || self.alias.as_ref().is_some_and(|alias| plain(alias) == wanted)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Right,
    Middle,
    Back,
    Forward,
}

impl Button {
    pub const ALL: [Self; 4] = [Self::Right, Self::Middle, Self::Back, Self::Forward];
}

/// What the app wants to know about at the moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Which program is in front.
    pub programs: bool,
    /// Whether this button is held.
    pub button: Option<Button>,
    /// Hotkeys, where the desktop takes them from here instead of from Rune.
    pub hotkeys: [Option<Shortcut>; 2],
}

#[derive(Clone, Debug)]
pub enum Event {
    Front(Option<Program>),
    Button(bool),
    /// The hotkey at this position of [`Plan::hotkeys`].
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Hotkey(usize),
}

pub type Send = Arc<dyn Fn(Event) + std::marker::Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Every program with a window, except this one.
pub fn open_programs() -> Vec<Program> {
    let mut programs = system::System::new(None).open();
    programs.retain(|p| !p.name.is_empty() && !p.is("crosshair") && !p.is(crate::app::APP_ID));
    programs.sort_by_key(|p| p.name.to_lowercase());
    programs.dedup_by(|a, b| a.name == b.name);
    #[cfg(target_os = "linux")]
    {
        let icons = icons::Icons::new();
        programs.iter_mut().for_each(|p| p.icon = icons.of(p));
    }
    programs
}

/// The icon of a program that isn't open, where the system knows it by its name alone.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
pub fn icons_by_name<'a>(names: impl Iterator<Item = &'a String>) -> Vec<(String, PathBuf)> {
    #[cfg(target_os = "linux")]
    {
        let icons = icons::Icons::new();
        names.filter_map(|name| Some((name.clone(), icons.named(name)?))).collect()
    }
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

/// Gives back what the desktop holds for this app. Call it before the process ends.
pub fn release() {
    #[cfg(target_os = "linux")]
    hyprland::release();
}

/// Watches from a thread of its own, which sleeps while there is nothing to watch.
pub struct Watcher {
    plan: Arc<Mutex<Plan>>,
    thread: Thread,
}

impl Watcher {
    pub fn start(send: Send) -> Self {
        let plan = Arc::<Mutex<Plan>>::default();
        let theirs = plan.clone();
        let thread = thread::spawn(move || watch(&theirs, &send)).thread().clone();
        Self { plan, thread }
    }

    pub fn set(&self, plan: Plan) {
        let mut current = lock(&self.plan);
        if *current != plan {
            *current = plan;
            drop(current);
            self.thread.unpark();
        }
    }
}

fn watch(plan: &Mutex<Plan>, send: &Send) {
    let mut system = system::System::new(Some(send.clone()));
    let mut current = Plan::default();
    let mut front = None;
    let mut held = false;
    let mut looked: Option<Instant> = None;
    loop {
        let wanted = lock(plan).clone();
        held &= wanted.button == current.button;
        current = wanted;
        system.prepare(&current);
        if !current.programs {
            if front.take().is_some() {
                send(Event::Front(None));
            }
            thread::park();
            continue;
        }
        let button = current.button.filter(|_| system.polls_buttons());
        if button.is_none() || looked.is_none_or(|t| t.elapsed() >= LOOK) {
            looked = Some(Instant::now());
            let seen = system.front();
            if seen != front {
                front.clone_from(&seen);
                send(Event::Front(seen));
            }
        }
        if let Some(button) = button
            && system.pressed(button) != held
        {
            held = !held;
            send(Event::Button(held));
        }
        thread::park_timeout(if button.is_some() { POLL } else { LOOK });
    }
}

#[cfg(test)]
mod tests {
    use super::Program;

    #[test]
    fn a_program_is_known_by_either_name_in_any_case() {
        let game =
            Program { name: "RustClient.exe".into(), alias: Some("steam_app_252490".into()), ..Default::default() };
        for name in ["RustClient.exe", "rustclient", "RUSTCLIENT.EXE", " steam_app_252490"] {
            assert!(game.is(name), "{name}");
        }
        assert!(!game.is("Rust") && !game.is(""));
    }
}
