//! Hyprland, through its sockets. It has no other way for an app to learn about a mouse button,
//! and many people run it without the portal that hotkeys need.
//!
//! The bindings only live in the running Hyprland. Its config files stay as they are.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rune::Shortcut;
use rune_json::Value as Json;

use super::system::program;
use super::{Button, Event, Plan, Program, Send};

/// What the bindings send, in the order of [`Plan::hotkeys`].
const HOTKEYS: [&str; 2] = ["crosshair toggle", "crosshair next"];
const DOWN: &str = "crosshair down";
const UP: &str = "crosshair up";

/// Removes what an earlier call, or an earlier run that crashed, has bound.
const UNBIND: &str = "for _, b in ipairs(crosshair_binds or {}) do pcall(function() b:unbind() end) end \
                      crosshair_binds = {}";

pub struct Hyprland {
    folder: PathBuf,
    bound: Plan,
    /// Hyprland forgets the bindings when it reads its config again.
    forgotten: Arc<AtomicBool>,
}

fn folder() -> Option<PathBuf> {
    let name = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|name| !name.is_empty())?;
    let folder = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("hypr").join(name);
    folder.join(".socket.sock").exists().then_some(folder)
}

/// Whether Hyprland binds keys for this app. Versions without Lua don't.
pub fn takes_bindings() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| {
        folder().is_some_and(|f| ask(&f, "/eval local _ = hl.dsp.event").is_ok_and(|a| a.trim() == "ok"))
    })
}

fn ask(folder: &std::path::Path, request: &str) -> std::io::Result<String> {
    let mut socket = UnixStream::connect(folder.join(".socket.sock"))?;
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    socket.write_all(request.as_bytes())?;
    let mut answer = String::new();
    socket.read_to_string(&mut answer)?;
    Ok(answer)
}

pub fn release() {
    if let Some(folder) = folder().filter(|_| takes_bindings()) {
        let _ = ask(&folder, &format!("/eval {UNBIND}"));
    }
}

/// Hyprland's name for keys, such as `CTRL + SHIFT + x`.
fn chord(keys: &Shortcut) -> String {
    let text = keys.to_string();
    let modifiers = text.rsplit_once('+').map_or("", |(modifiers, _)| modifiers);
    modifiers.split('+').map(|m| m.to_uppercase() + " + ").collect::<String>() + &keys.keysym_name()
}

/// The Lua code that binds what `plan` asks for.
fn bindings(plan: &Plan) -> String {
    let bind = |keys: &str, event: &str, options: &str| {
        format!("hl.bind(\"{keys}\", hl.dsp.event(\"{event}\"), {{ dont_inhibit = true{options} }})")
    };
    let hotkeys = plan.hotkeys.iter().zip(HOTKEYS);
    let mut all: Vec<String> = hotkeys.filter_map(|(k, event)| Some(bind(&chord(k.as_ref()?), event, ""))).collect();
    if let Some(button) = plan.button {
        let code = match button {
            Button::Right => 273,
            Button::Middle => 274,
            Button::Back => 275,
            Button::Forward => 276,
        };
        // The click still reaches the program.
        let mouse = format!("mouse:{code}");
        all.push(bind(&mouse, DOWN, ", non_consuming = true, ignore_mods = true"));
        all.push(bind(&mouse, UP, ", non_consuming = true, ignore_mods = true, release = true"));
    }
    format!("{UNBIND} crosshair_binds = {{ {} }}", all.join(", "))
}

impl Hyprland {
    pub fn new(send: Option<Send>) -> Option<Self> {
        let folder = folder()?;
        let forgotten = Arc::<AtomicBool>::default();
        if let Some(send) = send {
            let (events, forgotten) = (folder.join(".socket2.sock"), forgotten.clone());
            let watcher = std::thread::current();
            std::thread::spawn(move || {
                let Ok(events) = UnixStream::connect(events) else { return };
                for line in BufReader::new(events).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line);
                    match line.split_once(">>") {
                        Some(("custom", DOWN)) => send(Event::Button(true)),
                        Some(("custom", UP)) => send(Event::Button(false)),
                        Some(("custom", name)) => {
                            if let Some(i) = HOTKEYS.iter().position(|hotkey| *hotkey == name) {
                                send(Event::Hotkey(i));
                            }
                        }
                        Some(("activewindow", _)) => watcher.unpark(),
                        Some(("configreloaded", _)) => {
                            forgotten.store(true, Ordering::Relaxed);
                            watcher.unpark();
                        }
                        _ => {}
                    }
                }
            });
        }
        Some(Self { folder, bound: Plan::default(), forgotten })
    }

    pub fn bind(&mut self, plan: &Plan) {
        let wanted = Plan { programs: false, ..plan.clone() };
        let forgotten = self.forgotten.swap(false, Ordering::Relaxed);
        if wanted == self.bound && !forgotten || !takes_bindings() {
            return;
        }
        match ask(&self.folder, &format!("/eval {}", bindings(&wanted))) {
            Ok(answer) if answer.trim() == "ok" => {}
            Ok(answer) => eprintln!("crosshair: Hyprland refused the hotkeys: {}", answer.trim()),
            Err(error) => eprintln!("crosshair: Hyprland doesn't answer: {error}"),
        }
        self.bound = wanted;
    }

    fn json(&self, request: &str) -> Option<Json> {
        rune_json::parse_owned(&ask(&self.folder, request).ok()?).ok()
    }

    pub fn front(&self) -> Option<Program> {
        window(&self.json("j/activewindow")?, false)
    }

    pub fn open(&self) -> Vec<Program> {
        let windows = self.json("j/clients");
        windows.iter().filter_map(Json::as_array).flatten().filter_map(|w| window(w, true)).collect()
    }
}

fn window(window: &Json, titled: bool) -> Option<Program> {
    let text = |key: &str| window.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
    let pid = window.get("pid").and_then(Json::as_i64).and_then(|pid| u32::try_from(pid).ok());
    program(pid, text("class"), if titled { text("title") } else { String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_name_keys_the_way_hyprland_does() {
        let keys = |keys: &str| keys.parse::<Shortcut>().ok();
        let hotkeys = [keys("Ctrl+Shift+X"), keys("Super+PageUp")];
        let lua = bindings(&Plan { programs: true, button: Some(Button::Back), hotkeys });
        for part in ["\"CTRL + SHIFT + x\"", "\"SUPER + Prior\"", "\"mouse:275\"", "release = true"] {
            assert!(lua.contains(part), "{part} in {lua}");
        }
        assert!(bindings(&Plan::default()).ends_with("crosshair_binds = {  }"));
    }
}
