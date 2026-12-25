//! The app's state and everything that changes it: profiles, the overlay, hotkeys, tray, disk.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::prefs::{FromPrefsValue, Prefs, PrefsError, ToPrefsValue};
use rune::{
    App, AppHandle, AppSpec, Cx, Display, DisplayTarget, El, ExclusiveZone, OverlayHandle, OverlayInput,
    OverlayOptions, OverlayPlacement, OverlaySpec, Shape, Shortcut, ShortcutError, ShortcutId, TextEdit, Tray,
    TrayEvent, TrayIcon, TrayItem, TraySpec, Tx, canvas_with,
};
use rune_kit::{ShortcutRecorderState, shortcut_error_message};

use crate::config::{self, Config};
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

/// Whether the desktop itself assigns hotkeys and asks the user about them. It takes all of an
/// app's hotkeys at once and may ask each time they change, so they're only sent at the start.
fn desktop_assigns_hotkeys() -> bool {
    let set = |name| std::env::var(name).unwrap_or_default();
    cfg!(target_os = "linux")
        && match set("XDG_SESSION_TYPE").as_str() {
            "wayland" => true,
            "x11" => false,
            _ => !set("WAYLAND_DISPLAY").is_empty(),
        }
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
    scale: [f32; 2],
}

/// The two halves of the settings window's side panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Crosshair,
    App,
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
    /// Result of the last share-code action.
    pub notice: Option<&'static str>,
    pub displays: Vec<Display>,
    /// Name of the display to draw on; `None` is the primary one.
    pub display: Option<String>,
    /// In the order of [`HOTKEYS`].
    pub hotkeys: [Option<Shortcut>; 2],
    /// The fields that record a new hotkey.
    pub recorders: [ShortcutRecorderState; 2],
    /// Why a hotkey doesn't work.
    pub hotkey_errors: [Option<String>; 2],
    registered: [Option<ShortcutId>; 2],
    /// The desktop has refused all hotkeys.
    pub hotkeys_refused: bool,
    /// New hotkeys work from the next start on.
    pub hotkeys_wait: bool,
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
            displays: Vec::new(),
            display: saved.display.clone(),
            recorders: saved.hotkeys.clone().map(ShortcutRecorderState::new),
            hotkeys: saved.hotkeys.clone(),
            hotkey_errors: [None, None],
            registered: [None, None],
            hotkeys_refused: false,
            hotkeys_wait: false,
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
        if self.profiles.len() > 1 {
            self.profiles.remove(self.selected);
            self.select(self.selected);
        }
    }

    /// Adds the crosshair in a share code as a new profile.
    pub fn import(&mut self, code: &str) {
        match Crosshair::parse(code) {
            Some(crosshair) => {
                self.insert("Imported".into(), crosshair);
                self.notice = Some("Added as a new profile.");
            }
            None => self.notice = Some("The clipboard doesn't hold a crosshair code."),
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
        self.running = None;
        match updater.launch(args) {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("crosshair: can't restart: {error}");
                self.updates = Updates::Failed;
            }
        }
    }

    /// Registers hotkey `i` as `keys` and releases the one it had. On an error it keeps that one.
    fn register(&mut self, i: usize, keys: Option<&Shortcut>) -> Result<(), ShortcutError> {
        let Some(handle) = &self.handle else { return Ok(()) };
        if desktop_assigns_hotkeys() {
            self.hotkeys_wait = true;
            return Ok(());
        }
        let Hotkey { id, about, run } = HOTKEYS[i];
        let new = keys.map(|keys| handle.register_shortcut_named(keys.clone(), id, about, run)).transpose()?;
        if let Some(old) = std::mem::replace(&mut self.registered[i], new) {
            let _ = handle.unregister_shortcut(old);
        }
        self.hotkey_errors[i] = None;
        Ok(())
    }

    /// Changes a hotkey from the settings window.
    pub fn set_hotkey(&mut self, i: usize, keys: Option<&Shortcut>) -> Result<(), ShortcutError> {
        if keys.is_some() && self.hotkeys[1 - i].as_ref() == keys {
            return Err(ShortcutError::Conflict);
        }
        self.register(i, keys)?;
        self.hotkeys[i] = keys.cloned();
        self.save();
        Ok(())
    }

    /// Registers the hotkeys as they are in the settings.
    fn register_hotkeys(&mut self, which: impl IntoIterator<Item = usize>) {
        for i in which {
            let keys = self.hotkeys[i].clone();
            self.recorders[i] = ShortcutRecorderState::new(keys.clone());
            if let Err(error) = self.register(i, keys.as_ref()) {
                let message = shortcut_error_message(&error, keys.as_ref());
                eprintln!("crosshair: {message}");
                self.hotkey_errors[i] = Some(message);
                self.recorders[i].mark_unregistered();
            }
        }
    }

    fn adopt_hotkeys(&mut self, new: &[Option<Shortcut>; 2]) {
        let changed: Vec<usize> = (0..new.len()).filter(|i| self.hotkeys[*i] != new[*i]).collect();
        self.hotkeys.clone_from(new);
        // Release them all first, because the two may have swapped their keys.
        for i in &changed {
            if let (Some(old), Some(handle)) = (self.registered[*i].take(), &self.handle) {
                let _ = handle.unregister_shortcut(old);
            }
        }
        self.register_hotkeys(changed);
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
            Command::Next => self.select((self.selected + 1) % self.profiles.len()),
            Command::Use(id) => {
                if let Some(index) = self.profiles.iter().position(|p| p.id == id) {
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

    /// Brings the overlay window in line with the state.
    fn sync_overlay(&self) {
        let Some(overlay) = &self.overlay else { return };
        if !self.visible {
            overlay.hide();
            return;
        }
        let Some(display) = self.target() else { return };
        let crosshair = *self.crosshair();
        let [x, y, width, height] = reticle::window_rect(&crosshair, display.size, display.scale);
        overlay.set_display(display.id.clone().map_or(DisplayTarget::Primary, DisplayTarget::Id));
        overlay.set_placement(Some(OverlayPlacement::Rect { x, y, width, height }));
        let drawn = Drawn { crosshair, scale: crosshair.scale(display.size) };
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
            profiles: self.profiles.clone(),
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
        match config::save(path, &self.saved, &config) {
            Ok(written) => self.adopt(written),
            Err(problem) => {
                eprintln!("crosshair: can't save {}: {problem}", path.display());
                self.config_error = Some(problem.to_string());
                self.notice = Some("Not saved. See the App tab.");
            }
        }
    }

    /// Takes over settings that were just read from or written to the config file.
    fn adopt(&mut self, config: Config) {
        self.config_error = None;
        if config != self.config() {
            let id = &self.profiles[self.selected].id;
            self.selected = config.profiles.iter().position(|p| p.id == *id).unwrap_or(0);
            self.profiles.clone_from(&config.profiles);
            self.display.clone_from(&config.display);
            self.adopt_hotkeys(&config.hotkeys);
            if self.autostart != config.autostart {
                self.autostart = config.autostart;
                self.register_autostart(autostart_task(config.autostart));
            }
            self.auto_update.store(config.auto_update, Ordering::Relaxed);
            if self.name.text != self.profiles[self.selected].name {
                self.name = TextEdit::new(&self.profiles[self.selected].name);
            }
            self.sync_overlay();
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
    let Drawn { crosshair: c, scale } = *drawn;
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

/// Shows what `filter` does to a round shape, for screenshots.
fn enlarged_dot(s: &mut Studio, filter: Filter) {
    s.select(2);
    s.edit(false, |c| c.resolution = Some(Resolution { filter, ..STRETCHED }));
}

pub fn run(command: Option<Command>) {
    let headless = rune::is_headless();
    rune::set_app_id(APP_ID);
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
                s.panel = Panel::App;
                s.updates = Updates::Found(Outcome::Installed("1.0.0".into()));
            }),
            ("no-hotkeys", |s| {
                s.panel = Panel::App;
                s.hotkeys_refused = true;
            }),
            ("mistake", |s| {
                s.panel = Panel::App;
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
    if !headless && desktop_assigns_hotkeys() {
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
            Drawn { crosshair: Crosshair::default(), scale: [1.0, 1.0] },
        );
        let updater = Updater::official().map(Arc::new);
        let watcher = handle.clone();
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
            if !desktop_assigns_hotkeys() {
                s.register_hotkeys(0..HOTKEYS.len());
            }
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
