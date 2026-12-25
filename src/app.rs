//! The app's state and everything that changes it: profiles, the overlay, hotkeys, tray, disk.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::prefs::{FromPrefsValue, Prefs, PrefsError, ToPrefsValue};
use rune::{
    App, AppHandle, AppSpec, Cx, Display, DisplayTarget, El, ExclusiveZone, Image, ImageCache, OverlayHandle,
    OverlayInput, OverlayOptions, OverlayPlacement, OverlaySpec, Shape, Shortcut, ShortcutError, ShortcutId, TextEdit,
    Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx, canvas_with, el,
};
use rune_kit::{ShortcutRecorderState, shortcut_error_message};

use crate::apps::{Aiming, Pick, Rule};
use crate::config::{self, Config};
use crate::desktop::{self, Event, Plan, Program, Watcher};
use crate::model::{Crosshair, Filter, Profile, Resolution, STRETCHED};
use crate::update::{Outcome, Updater};
use crate::{autostart, cli, reticle, ui};

pub const APP_ID: &str = "io.github.teyd.Crosshair";

/// Something a hotkey does. In the order of [`Config::hotkeys`].
pub struct Hotkey {
    id: &'static str,
    pub about: &'static str,
    run: fn(&mut Studio, &mut Tx),
}

pub const HOTKEYS: [Hotkey; 2] = [
    Hotkey { id: "toggle", about: "Show or hide the crosshair", run: |s, _| s.run(Command::Toggle) },
    Hotkey { id: "next", about: "Switch to the next profile", run: |s, _| s.run(Command::Next) },
];

/// Who listens for the hotkeys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeysFrom {
    Rune,
    Hyprland,
    /// The desktop itself, which asks the user about them. It takes all of an app's hotkeys at
    /// once and may ask each time they change, so they're only sent at the start.
    Desktop,
}

pub fn hotkeys_from() -> HotkeysFrom {
    #[cfg(target_os = "linux")]
    {
        if desktop::hyprland::takes_bindings() {
            return HotkeysFrom::Hyprland;
        }
        let set = |name| std::env::var(name).unwrap_or_default();
        let wayland = match set("XDG_SESSION_TYPE").as_str() {
            "wayland" => true,
            "x11" => false,
            _ => !set("WAYLAND_DISPLAY").is_empty(),
        };
        if wayland {
            return HotkeysFrom::Desktop;
        }
    }
    HotkeysFrom::Rune
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Run without the settings window, with the crosshair shown or hidden as it was.
    Start,
    Toggle,
    Show,
    Hide,
    Next,
    /// Switch to the profile with this id.
    Use(String),
    Quit,
}

impl Command {
    pub fn parse(args: &[&str]) -> Option<Self> {
        Some(match args {
            ["start"] => Self::Start,
            ["toggle"] => Self::Toggle,
            ["show"] => Self::Show,
            ["hide"] => Self::Hide,
            ["next"] => Self::Next,
            ["use", id] => Self::Use((*id).into()),
            ["quit"] => Self::Quit,
            _ => return None,
        })
    }
}

/// What the overlay window shows.
#[derive(Clone, Copy)]
struct Drawn {
    crosshair: Crosshair,
    /// Draw nothing for now. This takes effect sooner than closing the window.
    hidden: bool,
    scale: [f32; 2],
}

/// The pages of the settings window's side panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Crosshair,
    Apps,
    Settings,
}

impl Panel {
    pub const ALL: [Self; 3] = [Self::Crosshair, Self::Apps, Self::Settings];
}

/// What the settings window says about updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Updates {
    /// Not an official release, so it can't update itself.
    Unsupported,
    Idle,
    Checking,
    Failed,
    Found(Outcome),
}

pub struct Studio {
    pub profiles: Vec<Profile>,
    pub selected: usize,
    pub visible: bool,
    /// The selected profile's name while it is edited.
    pub name: TextEdit,
    pub scene: usize,
    pub panel: Panel,
    /// What the last action did.
    pub notice: Option<String>,
    /// The settings and the profile in use before the last change that can be undone.
    before: Option<(Config, String)>,
    pub displays: Vec<Display>,
    /// Name of the display to draw on; `None` is the primary one.
    pub display: Option<String>,
    /// In the order of [`HOTKEYS`].
    pub hotkeys: [Option<Shortcut>; 2],
    /// The fields that record a new hotkey.
    pub recorders: [ShortcutRecorderState; 2],
    /// Why a hotkey doesn't work.
    pub hotkey_errors: [Option<String>; 2],
    registered: [Option<(Shortcut, ShortcutId)>; 2],
    /// The desktop has refused all hotkeys.
    pub hotkeys_refused: bool,
    /// New hotkeys work from the next start on.
    pub hotkeys_wait: bool,
    pub only_in_apps: bool,
    pub apps: Vec<Rule>,
    /// The one whose settings the window shows, by position.
    pub open_app: Option<usize>,
    pub app_recorders: [ShortcutRecorderState; 2],
    /// The open programs, while the user picks one to add.
    pub programs: Option<Vec<Program>>,
    /// A program's name as the user types it.
    pub program: TextEdit,
    /// Icons of the programs in both lists, by the program's name.
    pub icons: HashMap<String, Image>,
    images: Option<ImageCache>,
    watcher: Option<Watcher>,
    front: Option<Program>,
    /// The id of the rule for the program in front.
    in_app: Option<String>,
    /// The profile shown there, if it's not the one in use.
    app_profile: Option<String>,
    aiming: bool,
    pub updates: Updates,
    pub autostart: bool,
    /// Why the last change to the start at login failed.
    pub autostart_error: Option<String>,
    updater: Option<Arc<Updater>>,
    auto_update: Arc<AtomicBool>,
    handle: Option<AppHandle<Studio>>,
    overlay: Option<OverlayHandle<Drawn>>,
    tray: Arc<Mutex<Option<Tray>>>,
    /// What is on screen: the profile in use and whether it shows. Settings are in the config file.
    prefs: Prefs,
    /// `None` in screenshots, which leave the disk alone.
    config_path: Option<PathBuf>,
    /// What the config file said when it was last read or written.
    saved: Config,
    /// The mistake in the config file, if there is one.
    pub config_error: Option<String>,
    /// Tells the command line that the app is running.
    running: Option<std::fs::File>,
}

/// The position of the profile in use.
pub fn selected(prefs: &Prefs, profiles: &[Profile]) -> usize {
    match prefs.get::<String>("profile") {
        Some(id) => profiles.iter().position(|p| p.id == id).unwrap_or(0),
        // Version 0.2 saved the position.
        None => prefs.get("selected").filter(|i| *i < profiles.len()).unwrap_or(0),
    }
}

impl Studio {
    fn new(prefs: Prefs, config_path: Option<PathBuf>) -> Self {
        let loaded = config_path.as_ref().map_or_else(|| Ok(Config::default()), |path| config::open(path, &prefs));
        let (saved, config_error) = match loaded {
            Ok(config) => (config, None),
            Err(problem) => (Config::default(), Some(problem.to_string())),
        };
        let profiles = saved.profiles.clone();
        let selected = selected(&prefs, &profiles);
        Self {
            name: TextEdit::new(&profiles[selected].name),
            profiles,
            selected,
            visible: prefs.get("visible").unwrap_or(true),
            scene: 0,
            panel: Panel::Crosshair,
            notice: None,
            before: None,
            displays: Vec::new(),
            display: saved.display.clone(),
            recorders: saved.hotkeys.clone().map(ShortcutRecorderState::new),
            hotkeys: saved.hotkeys.clone(),
            hotkey_errors: [None, None],
            registered: [None, None],
            hotkeys_refused: false,
            hotkeys_wait: false,
            only_in_apps: saved.only_in_apps,
            apps: saved.apps.clone(),
            open_app: None,
            app_recorders: Default::default(),
            programs: None,
            program: TextEdit::new(""),
            icons: HashMap::new(),
            images: None,
            watcher: None,
            front: None,
            in_app: None,
            app_profile: None,
            aiming: false,
            updates: Updates::Unsupported,
            autostart: saved.autostart,
            autostart_error: None,
            updater: None,
            auto_update: Arc::new(AtomicBool::new(saved.auto_update)),
            handle: None,
            overlay: None,
            tray: Arc::default(),
            prefs,
            config_path,
            saved,
            config_error,
            running: None,
        }
    }

    pub fn crosshair(&self) -> &Crosshair {
        &self.profiles[self.selected].crosshair
    }

    /// Physical pixels per pixel of `c` on the chosen display.
    pub fn scale(&self, c: &Crosshair) -> [f32; 2] {
        c.scale(self.target().map_or((2560, 1440), |d| d.size))
    }

    pub fn auto_update(&self) -> bool {
        self.auto_update.load(Ordering::Relaxed)
    }

    /// Changes the selected crosshair. `done` is false while a slider is still being dragged,
    /// which redraws the overlay but doesn't touch the disk.
    pub fn edit(&mut self, done: bool, f: impl FnOnce(&mut Crosshair)) {
        f(&mut self.profiles[self.selected].crosshair);
        self.notice = None;
        self.sync_overlay();
        if done {
            self.save();
        }
    }

    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.profiles.len() - 1);
        self.name = TextEdit::new(&self.profiles[self.selected].name);
        self.notice = None;
        self.sync_overlay();
        self.save();
    }

    fn insert(&mut self, name: String, crosshair: Crosshair) {
        self.profiles.push(Profile { id: config::new_id(&name, &self.profiles), name, crosshair });
        self.select(self.profiles.len() - 1);
    }

    pub fn duplicate(&mut self) {
        let Profile { name, crosshair, .. } = self.profiles[self.selected].clone();
        self.insert(format!("{name} copy"), crosshair);
    }

    pub fn delete(&mut self) {
        if self.profiles.len() < 2 {
            return;
        }
        let notice = format!("Deleted {}.", self.profiles[self.selected].name);
        self.undoable(notice, |s| {
            let id = s.profiles.remove(s.selected).id;
            for rule in s.apps.iter_mut().filter(|rule| rule.crosshair == Pick::Profile(id.clone())) {
                rule.crosshair = Pick::Current;
            }
            s.select(s.selected);
        });
    }

    /// Adds the crosshair in a share code as a new profile.
    pub fn import(&mut self, code: &str) {
        match Crosshair::parse(code) {
            Some(crosshair) => {
                self.insert("Imported".into(), crosshair);
                self.notice = Some("Added as a new profile.".into());
            }
            None => self.notice = Some("The clipboard doesn't hold a crosshair code.".into()),
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.sync_overlay();
        self.save();
        self.sync_tray();
    }

    pub fn set_display(&mut self, name: Option<String>) {
        self.display = name;
        self.sync_overlay();
        self.save();
    }

    pub fn set_autostart(&mut self, on: bool) {
        self.autostart = on;
        self.save();
        self.register_autostart(autostart_task(on));
    }

    /// Runs `task` beside the window, because the system may take its time.
    fn register_autostart(&self, task: fn() -> Result<(), String>) {
        let Some(handle) = self.handle.clone() else { return };
        std::thread::spawn(move || {
            let error = task().inspect_err(|error| eprintln!("crosshair: {error}")).err();
            handle.update(move |s, _| s.autostart_error = error);
        });
    }

    pub fn set_auto_update(&mut self, on: bool) {
        self.auto_update.store(on, Ordering::Relaxed);
        self.save();
        if on {
            self.check_for_updates();
        }
    }

    pub fn check_for_updates(&mut self) {
        let (Some(updater), Some(handle)) = (self.updater.clone(), self.handle.clone()) else { return };
        self.updates = Updates::Checking;
        std::thread::spawn(move || check(&updater, &handle));
    }

    /// Starts the installed update in place of this process, with or without the settings window.
    pub fn restart(&mut self, windowless: bool) {
        let Some(updater) = &self.updater else { return };
        let args: &[&str] = if windowless { &["start"] } else { &[] };
        rune::release_instance();
        desktop::release();
        self.running = None;
        match updater.launch(args) {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("crosshair: can't restart: {error}");
                self.updates = Updates::Failed;
            }
        }
    }

    /// Asks for the hotkeys that apply right now, and for news about the program in front.
    /// Returns why a hotkey doesn't work.
    fn sync_hotkeys(&mut self) -> [Option<ShortcutError>; 2] {
        let rule = self.rule();
        let wanted = rule.map_or_else(|| self.hotkeys.clone(), |rule| rule.hotkeys(&self.hotkeys));
        let button = rule.filter(|rule| rule.aiming != Aiming::Nothing).map(|rule| rule.button);
        let hyprland = hotkeys_from() == HotkeysFrom::Hyprland;
        if let Some(watcher) = &self.watcher {
            let hotkeys = if hyprland { wanted.clone() } else { [None, None] };
            watcher.set(Plan { programs: !self.apps.is_empty(), button, hotkeys });
        }
        let mut errors = [None, None];
        let Some(handle) = self.handle.as_ref().filter(|_| hotkeys_from() == HotkeysFrom::Rune) else { return errors };
        // Release all that change first, because the two may have swapped their keys.
        for (registered, wanted) in self.registered.iter_mut().zip(&wanted) {
            if let Some((_, id)) = registered.take_if(|(keys, _)| Some(&*keys) != wanted.as_ref()) {
                let _ = handle.unregister_shortcut(id);
            }
        }
        for (i, keys) in wanted.into_iter().enumerate() {
            let Hotkey { id, about, run } = HOTKEYS[i];
            self.hotkey_errors[i] = None;
            let Some(keys) = keys.filter(|_| self.registered[i].is_none()) else { continue };
            match handle.register_shortcut_named(keys.clone(), id, about, run) {
                Ok(id) => self.registered[i] = Some((keys, id)),
                Err(error) => {
                    let message = shortcut_error_message(&error, Some(&keys));
                    eprintln!("crosshair: {message}");
                    self.hotkey_errors[i] = Some(message);
                    self.recorders[i].mark_unregistered();
                    errors[i] = Some(error);
                }
            }
        }
        errors
    }

    /// Changes a hotkey from the settings window. One that doesn't work isn't kept.
    pub fn set_hotkey(&mut self, i: usize, keys: Option<&Shortcut>) -> Result<(), ShortcutError> {
        if keys.is_some() && self.hotkeys[1 - i].as_ref() == keys {
            return Err(ShortcutError::Conflict);
        }
        let old = std::mem::replace(&mut self.hotkeys[i], keys.cloned());
        if let Some(error) = self.sync_hotkeys()[i].take() {
            self.hotkeys[i] = old;
            self.sync_hotkeys();
            return Err(error);
        }
        self.hotkeys_wait = hotkeys_from() == HotkeysFrom::Desktop;
        self.save();
        Ok(())
    }

    /// The settings for the program in front, if it has any.
    fn rule(&self) -> Option<&Rule> {
        self.apps.iter().find(|rule| Some(&rule.id) == self.in_app.as_ref())
    }

    /// Brings everything in line after the program in front or the settings changed.
    fn sync(&mut self) {
        let rule = self.front.as_ref().and_then(|front| self.apps.iter().find(|rule| front.is(&rule.program)));
        let id = rule.map(|rule| rule.id.clone());
        if id != self.in_app {
            self.app_profile = rule.and_then(|rule| match &rule.crosshair {
                Pick::Profile(id) => Some(id.clone()),
                Pick::Current | Pick::None => None,
            });
            self.aiming = false;
            self.in_app = id;
        }
        self.sync_hotkeys();
        self.sync_overlay();
    }

    fn observe(&mut self, event: Event, tx: &mut Tx) {
        match event {
            Event::Front(front) => {
                self.front = front;
                self.sync();
            }
            Event::Button(held) => {
                let toggle = self.rule().is_some_and(|rule| rule.toggle);
                let aiming = if toggle { self.aiming != held } else { held };
                if aiming != self.aiming {
                    self.aiming = aiming;
                    self.sync_overlay();
                }
            }
            Event::Hotkey(i) => (HOTKEYS[i].run)(self, tx),
        }
    }

    /// Changes the settings of a program.
    pub fn edit_app(&mut self, index: usize, f: impl FnOnce(&mut Rule)) {
        f(&mut self.apps[index]);
        self.notice = None;
        self.sync();
        self.save();
    }

    pub fn set_app_hotkey(&mut self, app: usize, i: usize, keys: Option<&Shortcut>) -> Result<(), ShortcutError> {
        if keys.is_some() && self.apps[app].hotkeys(&self.hotkeys)[1 - i].as_ref() == keys {
            return Err(ShortcutError::Conflict);
        }
        self.edit_app(app, |rule| rule.hotkeys[i] = Some(keys.cloned()));
        Ok(())
    }

    /// Gives a program its own hotkeys, which start out as the ones that apply everywhere.
    pub fn set_own_hotkeys(&mut self, app: usize, own: bool) {
        let everywhere = self.hotkeys.clone();
        self.edit_app(app, |rule| rule.hotkeys = if own { everywhere.map(Some) } else { [None, None] });
        self.unfold_app(Some(app));
    }

    /// Shows the settings of a program in the window.
    pub fn unfold_app(&mut self, index: Option<usize>) {
        self.open_app = index.filter(|i| *i < self.apps.len());
        if let Some(rule) = self.open_app.map(|i| &self.apps[i]) {
            self.app_recorders = rule.hotkeys(&self.hotkeys).map(ShortcutRecorderState::new);
        }
    }

    /// Lists the open programs to pick one from.
    pub fn find_programs(&mut self) {
        self.programs = Some(Vec::new());
        let Some(handle) = self.handle.clone() else { return };
        std::thread::spawn(move || {
            let mut found = desktop::open_programs();
            handle.update(move |s, _| {
                s.show_icons(found.iter().filter_map(|p| Some((p.name.clone(), p.icon.clone()?))));
                found.retain(|p| s.apps.iter().all(|rule| !p.is(&rule.program)));
                s.programs = Some(found);
            });
        });
    }

    pub fn show_panel(&mut self, panel: Panel) {
        self.panel = panel;
        if panel == Panel::Apps {
            self.find_icons();
        }
    }

    /// Looks for the icons of the programs in the config. One that isn't open may only be found
    /// where it was the last time, so that is remembered.
    fn find_icons(&self) {
        let Some(handle) = self.handle.clone().filter(|_| !self.apps.is_empty()) else { return };
        let names: Vec<String> = self.apps.iter().map(|rule| rule.program.clone()).collect();
        let mut paths: BTreeMap<String, String> = self.prefs.get("icons").unwrap_or_default();
        paths.retain(|name, _| names.contains(name));
        std::thread::spawn(move || {
            let open = desktop::open_programs();
            let open = names.iter().filter_map(|name| {
                let program = open.iter().find(|p| p.is(name))?;
                Some((name.clone(), program.icon.clone()?))
            });
            let found = desktop::icons_by_name(names.iter()).into_iter().chain(open);
            paths.extend(found.filter_map(|(name, path)| Some((name, path.to_str()?.to_owned()))));
            handle.update(move |s, _| {
                let _ = store(&mut s.prefs, "icons", &paths);
                s.show_icons(paths.into_iter().map(|(name, path)| (name, path.into())));
            });
        });
    }

    fn show_icons(&mut self, paths: impl Iterator<Item = (String, PathBuf)>) {
        let Some(handle) = self.handle.clone() else { return };
        let images = self.images.get_or_insert_with(|| ImageCache::new(Arc::new(move || handle.update(|_, _| {}))));
        self.icons.extend(paths.map(|(name, path)| (name, images.app_icon(path, ui::ICON))));
    }

    pub fn add_app(&mut self, program: &str) {
        let program = program.trim();
        if program.is_empty() {
            return;
        }
        self.programs = None;
        self.program = TextEdit::new("");
        self.notice = None;
        if let Some(i) = self.apps.iter().position(|rule| rule.program.eq_ignore_ascii_case(program)) {
            return self.unfold_app(Some(i));
        }
        let name = program.strip_suffix(".exe").unwrap_or(program);
        self.apps.push(Rule::new(config::new_id(name, &self.apps), name.into(), program.into()));
        self.unfold_app(Some(self.apps.len() - 1));
        self.sync();
        self.save();
        self.find_icons();
    }

    pub fn remove_app(&mut self, index: usize) {
        let notice = format!("Removed {}.", self.apps[index].name);
        self.undoable(notice, |s| {
            s.apps.remove(index);
            s.unfold_app(None);
        });
    }

    pub fn set_only_in_apps(&mut self, only: bool) {
        self.only_in_apps = only;
        self.sync();
        self.save();
    }

    /// Makes a change that [`Self::undo`] takes back.
    fn undoable(&mut self, notice: String, change: impl FnOnce(&mut Self)) {
        let before = (self.config(), self.profiles[self.selected].id.clone());
        self.notice = None;
        change(self);
        self.sync();
        self.save();
        if self.config_error.is_none() {
            self.notice = Some(notice);
            self.before = Some(before);
        }
    }

    pub fn can_undo(&self) -> bool {
        self.before.is_some()
    }

    pub fn undo(&mut self) {
        let Some((config, selected)) = self.before.take() else { return };
        self.apply(&config);
        self.select(self.profiles.iter().position(|p| p.id == selected).unwrap_or(0));
        self.notice = Some("Undone.".into());
    }

    /// The whole config, to paste elsewhere.
    pub fn config_text(&self) -> String {
        let saved = self.config_path.as_ref().and_then(|path| std::fs::read_to_string(path).ok());
        saved.or_else(|| config::fresh(&self.config()).ok()).unwrap_or_default()
    }

    /// Takes over a config, or a part of one, from the clipboard.
    pub fn paste_config(&mut self, text: &str) {
        match self.config().merged(text) {
            Ok(config) if config == self.config() => self.notice = Some("Everything in it is already set.".into()),
            Ok(config) => self.undoable("Config applied.".into(), |s| s.apply(&config)),
            Err(problem) => self.notice = Some(format!("The clipboard doesn't hold a config: {problem}")),
        }
    }

    fn sync_tray(&self) {
        if let Ok(tray) = self.tray.lock()
            && let Some(tray) = tray.as_ref()
        {
            tray.set_menu(tray_menu(self.visible, matches!(self.updates, Updates::Found(Outcome::Installed(_)))));
        }
    }

    fn run(&mut self, command: Command) {
        match command {
            Command::Start => {}
            Command::Toggle => self.set_visible(!self.visible),
            Command::Show => self.set_visible(true),
            Command::Hide => self.set_visible(false),
            Command::Next => {
                let after = |id: &str| self.profiles.iter().position(|p| p.id == id).map_or(0, |i| i + 1);
                match &self.app_profile {
                    // Only until the program is left.
                    Some(id) => {
                        self.app_profile = Some(self.profiles[after(id) % self.profiles.len()].id.clone());
                        self.sync_overlay();
                    }
                    None => self.select((self.selected + 1) % self.profiles.len()),
                }
            }
            Command::Use(id) => {
                if let Some(index) = self.profiles.iter().position(|p| p.id == id) {
                    self.app_profile = self.app_profile.take().map(|_| id);
                    self.select(index);
                }
            }
            Command::Quit => quit(),
        }
    }

    /// The chosen display, or the primary one while the chosen one is unplugged.
    fn target(&self) -> Option<&Display> {
        let chosen = self.displays.iter().find(|d| self.display.is_some() && d.name == self.display);
        chosen.or_else(|| self.displays.iter().find(|d| d.primary)).or_else(|| self.displays.first())
    }

    /// The crosshair for the program in front, if any.
    fn shown(&self) -> Option<Crosshair> {
        let rule = self.rule();
        let nowhere = rule.map_or(self.only_in_apps, |rule| rule.crosshair == Pick::None);
        if !self.visible || nowhere {
            return None;
        }
        let own = self.profiles.iter().find(|p| Some(&p.id) == self.app_profile.as_ref());
        Some(own.map_or(*self.crosshair(), |own| own.crosshair))
    }

    /// Brings the overlay window in line with the state.
    fn sync_overlay(&self) {
        let Some(overlay) = &self.overlay else { return };
        let Some(crosshair) = self.shown() else {
            overlay.hide();
            return;
        };
        let Some(display) = self.target() else { return };
        let hidden = self.rule().is_some_and(|rule| match rule.aiming {
            Aiming::Nothing => false,
            Aiming::Hide => self.aiming,
            Aiming::Show => !self.aiming,
        });
        let [x, y, width, height] = reticle::window_rect(&crosshair, display.size, display.scale);
        overlay.set_display(display.id.clone().map_or(DisplayTarget::Primary, DisplayTarget::Id));
        overlay.set_placement(Some(OverlayPlacement::Rect { x, y, width, height }));
        let drawn = Drawn { crosshair, hidden, scale: crosshair.scale(display.size) };
        overlay.update(move |d, _| *d = drawn);
        overlay.show();
    }

    fn set_displays(&mut self, displays: Vec<Display>) {
        if !displays.is_empty() {
            self.displays = displays;
        }
        self.sync_overlay();
    }

    fn config(&self) -> Config {
        Config {
            autostart: self.autostart,
            auto_update: self.auto_update(),
            display: self.display.clone(),
            hotkeys: self.hotkeys.clone(),
            only_in_apps: self.only_in_apps,
            profiles: self.profiles.clone(),
            apps: self.apps.clone(),
        }
    }

    fn save(&mut self) {
        let results = [
            store(&mut self.prefs, "profile", &self.profiles[self.selected].id),
            store(&mut self.prefs, "visible", &self.visible),
        ];
        if let Some(error) = results.into_iter().find_map(Result::err) {
            eprintln!("crosshair: can't save what is on screen: {error}");
        }
        let config = self.config();
        let Some(path) = self.config_path.as_ref().filter(|_| config != self.saved) else { return };
        let path = path.clone();
        self.before = None;
        match config::save(&path, &self.saved, &config) {
            Ok(written) => self.adopt(written),
            Err(problem) => {
                eprintln!("crosshair: can't save {}: {problem}", path.display());
                self.config_error = Some(problem.to_string());
                self.notice = Some("Not saved. See the Settings tab.".into());
            }
        }
    }

    fn apply(&mut self, config: &Config) {
        let id = &self.profiles[self.selected].id;
        self.selected = config.profiles.iter().position(|p| p.id == *id).unwrap_or(0);
        self.profiles.clone_from(&config.profiles);
        self.display.clone_from(&config.display);
        if self.hotkeys != config.hotkeys {
            self.hotkeys.clone_from(&config.hotkeys);
            self.recorders = self.hotkeys.clone().map(ShortcutRecorderState::new);
            self.hotkeys_wait = hotkeys_from() == HotkeysFrom::Desktop;
        }
        self.only_in_apps = config.only_in_apps;
        if self.apps != config.apps {
            self.apps.clone_from(&config.apps);
            // Start over with the program in front.
            self.in_app = None;
            self.unfold_app(self.open_app);
            self.find_icons();
        }
        if self.autostart != config.autostart {
            self.autostart = config.autostart;
            self.register_autostart(autostart_task(config.autostart));
        }
        self.auto_update.store(config.auto_update, Ordering::Relaxed);
        if self.name.text != self.profiles[self.selected].name {
            self.name = TextEdit::new(&self.profiles[self.selected].name);
        }
        self.sync();
    }

    /// Takes over settings that were just read from or written to the config file.
    fn adopt(&mut self, config: Config) {
        self.config_error = None;
        if config != self.config() {
            self.apply(&config);
        }
        self.saved = config;
    }

    /// Reads the config file again after a change. With a mistake in it, the settings stay.
    fn reload(&mut self) {
        match self.config_path.as_deref().map(config::load) {
            Some(Ok(Some(config))) if config != self.saved => self.adopt(config),
            Some(Ok(Some(_))) => self.config_error = None,
            Some(Err(problem)) => {
                eprintln!("crosshair: mistake in the config file: {problem}");
                self.config_error = Some(problem.to_string());
            }
            // Deleted. The next change writes it again.
            Some(Ok(None)) | None => {}
        }
    }

    pub fn config_path(&self) -> Option<&std::path::Path> {
        self.config_path.as_deref()
    }
}

fn autostart_task(on: bool) -> fn() -> Result<(), String> {
    if on { || autostart::set(true) } else { || autostart::set(false) }
}

/// Reloads the config file whenever it changes, for as long as the app runs.
fn watch(path: PathBuf, handle: AppHandle<Studio>) {
    std::thread::spawn(move || {
        let (changed, changes) = std::sync::mpsc::channel();
        let result = rune_fs_watch::Watcher::new(move |_| {
            let _ = changed.send(());
        })
        .and_then(|mut watcher| {
            // Editors often replace a file instead of writing to it, so watch its folder. A link
            // changes where it points to.
            let folders =
                [Some(path.clone()), path.canonicalize().ok()].map(|p| p.and_then(|p| Some(p.parent()?.to_owned())));
            let [folder, linked] = folders;
            for folder in folder.iter().chain(linked.iter().filter(|_| linked != folder)) {
                watcher.watch(folder, rune_fs_watch::RecursiveMode::NonRecursive)?;
            }
            Ok(watcher)
        });
        let _watcher = match result {
            Ok(watcher) => watcher,
            Err(error) => return eprintln!("crosshair: can't watch the config file: {error}"),
        };
        while changes.recv().is_ok() {
            // Let the editor finish writing.
            std::thread::sleep(Duration::from_millis(50));
            while changes.try_recv().is_ok() {}
            handle.update(|s, _| s.reload());
        }
    });
}

/// Saves a setting if it changed. Each `Prefs::set` rewrites the file and waits for the disk, which
/// a hotkey pressed during a game shouldn't do more often than needed.
fn store<T: ToPrefsValue + FromPrefsValue + PartialEq>(
    prefs: &mut Prefs,
    key: &str,
    value: &T,
) -> Result<(), PrefsError> {
    if prefs.get::<T>(key).as_ref() == Some(value) { Ok(()) } else { prefs.set(key, value) }
}

/// Ends the process. Every change is already on disk.
///
/// `Tx::quit` won't do: when Rune's loop ends, it starts the app again for each recent launch
/// that no window has shown. With only the overlay up, that is every `crosshair toggle`.
fn quit() -> ! {
    desktop::release();
    rune::release_instance();
    std::process::exit(0)
}

/// Picks up edits to the name field, which writes into [`Studio::name`] by itself, and learns
/// whether the desktop refused the hotkeys.
fn poll(s: &mut Studio, _: f64, _: &mut Tx) -> bool {
    let refused = s.handle.as_ref().is_some_and(|h| !h.take_shortcut_errors().is_empty());
    s.hotkeys_refused |= refused;
    if s.profiles[s.selected].name == s.name.text {
        return refused;
    }
    s.profiles[s.selected].name = s.name.text.to_string();
    s.save();
    true
}

/// Looks for an update and shows the result. Blocks.
fn check(updater: &Updater, handle: &AppHandle<Studio>) {
    let result = updater.check();
    if let Err(error) = &result {
        eprintln!("crosshair: update failed: {error}");
    }
    handle.update(move |s, _| {
        s.updates = result.map_or(Updates::Failed, Updates::Found);
        s.sync_tray();
    });
}

/// Checks shortly after the start and then a few times a day, while the user allows it.
fn check_regularly(updater: Arc<Updater>, handle: AppHandle<Studio>, allowed: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        loop {
            if allowed.load(Ordering::Relaxed) {
                check(&updater, &handle);
            }
            std::thread::sleep(Duration::from_secs(6 * 60 * 60));
        }
    });
}
fn overlay_view(drawn: &Drawn, _: &mut Cx<Drawn>) -> El {
    let Drawn { crosshair: c, scale, hidden } = *drawn;
    if hidden {
        return el();
    }
    canvas_with(move |[w, h], density| reticle::draw(Shape::new(), &c, scale, [w / 2.0, h / 2.0], 1.0 / density))
        .w_full()
        .h_full()
        .opacity(c.opacity as f32 / 100.0)
}

fn tray_menu(visible: bool, updated: bool) -> Vec<TrayItem> {
    let mut items = vec![
        TrayItem::check("toggle", "Show crosshair", visible),
        TrayItem::action("next", "Next profile"),
        TrayItem::action("open", "Settings"),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit"),
    ];
    if updated {
        items.insert(3, TrayItem::action("restart", "Restart to update"));
    }
    items
}

/// A white cross with a centre gap.
#[cfg(target_os = "macos")]
fn tray_icon() -> TrayIcon {
    const SIZE: i32 = 44;
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = ((2 * x + 1 - SIZE).abs(), (2 * y + 1 - SIZE).abs());
            let on = dx.min(dy) < 5 && (12..36).contains(&dx.max(dy));
            pixels.extend([255, 255, 255, if on { 255 } else { 0 }]);
        }
    }
    TrayIcon::rgba(SIZE as u32, SIZE as u32, pixels).template(true)
}

#[cfg(not(target_os = "macos"))]
fn tray_icon() -> TrayIcon {
    let limits = rune_codecs::DecodeLimits::default();
    let png = rune_codecs::png::decode_rgba8(include_bytes!("../assets/tray.png"), limits);
    let png = png.expect("a test decodes this file");
    TrayIcon::rgba(png.info.width, png.info.height, png.pixels)
}

/// Shows the app's icon on its window. The macOS app has it too, but copies from before 0.5 that
/// updated themselves don't.
fn set_icon() {
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    #[cfg(not(target_os = "windows"))]
    if let Err(error) = rune::set_app_icon(include_bytes!("../assets/crosshair.png").as_slice()) {
        eprintln!("crosshair: no icon: {error}");
    }
}

/// Shows what `filter` does to a round shape, for screenshots.
fn enlarged_dot(s: &mut Studio, filter: Filter) {
    s.select(2);
    s.edit(false, |c| c.resolution = Some(Resolution { filter, ..STRETCHED }));
}

pub fn run(command: Option<Command>) {
    let headless = rune::is_headless();
    rune::set_app_id(APP_ID);
    set_icon();
    // A second launch hands its arguments to the first one (`on_open_args`) and ends here.
    if !headless && !rune::single_instance(APP_ID) {
        return;
    }
    if command == Some(Command::Quit) {
        return;
    }

    let spec = AppSpec::<Studio> {
        min_size: Some((860.0, 600.0)),
        poll: Some(poll),
        scenes: &[
            ("forest", |_| {}),
            ("normal", |s| {
                s.scene = 1;
                s.select(1);
            }),
            ("dot", |s| {
                s.scene = 2;
                s.select(2);
            }),
            ("sharp", |s| enlarged_dot(s, Filter::Sharp)),
            ("pixelated", |s| enlarged_dot(s, Filter::Pixelated)),
            ("soft", |s| enlarged_dot(s, Filter::Soft)),
            ("updated", |s| {
                s.panel = Panel::Settings;
                s.updates = Updates::Found(Outcome::Installed("1.0.0".into()));
            }),
            ("apps", |s| {
                s.panel = Panel::Apps;
                for (program, pick) in [("game.exe", "dot"), ("shooter", "no-gap")] {
                    s.add_app(program);
                    let i = s.apps.len() - 1;
                    s.edit_app(i, |rule| {
                        rule.crosshair = Pick::Profile(pick.into());
                        rule.aiming = Aiming::Hide;
                    });
                }
                s.unfold_app(Some(0));
            }),
            ("add-app", |s| {
                s.panel = Panel::Apps;
                let program =
                    |name: &str, title: &str| Program { name: name.into(), title: title.into(), ..Program::default() };
                s.programs = Some(vec![program("browser", "Start page"), program("game.exe", "My game")]);
            }),
            ("deleted", |s| s.delete()),
            ("no-hotkeys", |s| {
                s.panel = Panel::Settings;
                s.hotkeys_refused = true;
            }),
            ("mistake", |s| {
                s.panel = Panel::Settings;
                s.config_path = Some("~/.config/crosshair/config.toml".into());
                s.config_error = Some("line 11: length must be a whole number from 0 to 30".into());
            }),
        ],
        ..AppSpec::new(
            "Crosshair",
            (1040.0, 720.0),
            || {
                if rune::is_headless() {
                    Studio::new(Prefs::memory(), None)
                } else {
                    Studio::new(Prefs::open(APP_ID), config::path())
                }
            },
            ui::view,
        )
    };
    let mut app = App::new(spec).keep_running();
    if !headless && hotkeys_from() == HotkeysFrom::Desktop {
        let config = config::path().and_then(|path| config::load(&path).ok()?).unwrap_or_default();
        for (Hotkey { id, about, run }, keys) in HOTKEYS.into_iter().zip(config.hotkeys) {
            if let Some(keys) = keys {
                app = app.global_shortcut_named(&keys.to_string(), id, about, run);
            }
        }
    }
    let handle = app.handle();

    let opener = handle.clone();
    app = app.on_open_args(move |s, launch, _| {
        let args: Vec<&str> = launch.args.iter().filter_map(|a| a.to_str()).collect();
        match Command::parse(&args) {
            Some(command) => s.run(command),
            None => opener.open(),
        }
    });
    if command.is_some() {
        app = app.windowless();
    }
    let watcher = handle.clone();
    app = app.on_displays(move |_, displays| {
        let displays = displays.to_vec();
        watcher.update(move |s, _| s.set_displays(displays));
    });

    if !headless {
        let options = OverlayOptions { input: OverlayInput::None, ..OverlayOptions::default() };
        let app_handle = handle.clone();
        let overlay = app.overlay(
            OverlaySpec::new("crosshair", (32.0, 32.0), overlay_view)
                .options(options)
                // Bars reserve space at the screen edges; the centre must ignore them.
                .exclusive_zone(ExclusiveZone::Ignore),
            Drawn { crosshair: Crosshair::default(), scale: [1.0, 1.0], hidden: false },
        );
        let updater = Updater::official().map(Arc::new);
        let watcher = handle.clone();
        let observer = handle.clone();
        let tray = start_tray(handle.clone());
        handle.update(move |s, _| {
            s.running = cli::mark_running();
            if let Some(path) = s.config_path.clone() {
                watch(path, app_handle.clone());
            }
            s.handle = Some(app_handle);
            if s.autostart {
                s.register_autostart(autostart::restore);
            }
            let events = observer.clone();
            s.watcher = Some(Watcher::start(Arc::new(move |event| {
                events.update(move |s, tx| s.observe(event, tx));
            })));
            s.sync();
            if let Some(updater) = updater {
                s.updater = Some(updater.clone());
                s.updates = Updates::Idle;
                check_regularly(updater, watcher, s.auto_update.clone());
            }
            s.overlay = Some(overlay);
            s.tray = tray;
            s.set_displays(rune::displays());
            if let Some(command) = command {
                s.run(command);
            }
            s.set_visible(s.visible);
        });
    }
    app.run();
}

fn start_tray(handle: AppHandle<Studio>) -> Arc<Mutex<Option<Tray>>> {
    let spec = TraySpec::new(APP_ID, "Crosshair", tray_icon()).tooltip("Crosshair").menu(tray_menu(true, false));
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token: Some(token) } => handle.activate(token),
        TrayEvent::Activate { token: None } => handle.open(),
        TrayEvent::Menu(id) if id == "open" => handle.open(),
        TrayEvent::Menu(id) if id == "restart" => {
            handle.update(|s, _| s.restart(true));
        }
        TrayEvent::Menu(id) => {
            if let Some(command) = Command::parse(&[&id]) {
                handle.update(move |s, _| s.run(command));
            }
        }
        _ => {}
    });
    let tray = tray.inspect_err(|error| eprintln!("crosshair: no tray icon: {error}")).ok();
    Arc::new(Mutex::new(tray))
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_tray_icon_is_a_readable_image() {
        super::tray_icon();
    }
}
