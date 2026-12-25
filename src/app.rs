//! The app's state and everything that changes it: profiles, the overlay, hotkeys, tray, disk.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::prefs::{FromPrefsValue, Prefs, PrefsError, ToPrefsValue};
use rune::{
    App, AppHandle, AppSpec, Cx, Display, DisplayTarget, El, ExclusiveZone, OverlayHandle, OverlayInput,
    OverlayOptions, OverlayPlacement, OverlaySpec, Shape, TextEdit, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx,
    canvas_with,
};

use crate::model::{self, Crosshair, Filter, Profile, Resolution, STRETCHED};
use crate::update::{Outcome, Updater};
use crate::{reticle, ui};

pub const APP_ID: &str = "io.github.teyd.Crosshair";
pub const TOGGLE_KEY: &str = "Ctrl+Shift+X";
pub const NEXT_KEY: &str = "Ctrl+Shift+C";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Show,
    Hide,
    Next,
    Quit,
}

impl Command {
    pub fn parse(arg: &str) -> Option<Self> {
        Some(match arg {
            "toggle" => Self::Toggle,
            "show" => Self::Show,
            "hide" => Self::Hide,
            "next" => Self::Next,
            "quit" => Self::Quit,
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
    /// False once the desktop has refused the global hotkeys.
    pub hotkeys: bool,
    pub updates: Updates,
    updater: Option<Arc<Updater>>,
    auto_update: Arc<AtomicBool>,
    handle: Option<AppHandle<Studio>>,
    overlay: Option<OverlayHandle<Drawn>>,
    tray: Arc<Mutex<Option<Tray>>>,
    prefs: Prefs,
}

impl Studio {
    fn new(prefs: Prefs) -> Self {
        let profiles = model::load(&prefs.get::<String>("profiles").unwrap_or_default());
        let selected = prefs.get::<usize>("selected").unwrap_or(0).min(profiles.len() - 1);
        Self {
            name: TextEdit::new(&profiles[selected].name),
            profiles,
            selected,
            visible: prefs.get("visible").unwrap_or(true),
            scene: 0,
            panel: Panel::Crosshair,
            notice: None,
            displays: Vec::new(),
            display: prefs.get("display"),
            hotkeys: true,
            updates: Updates::Unsupported,
            updater: None,
            auto_update: Arc::new(AtomicBool::new(prefs.get("auto_update").unwrap_or(true))),
            handle: None,
            overlay: None,
            tray: Arc::default(),
            prefs,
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
        self.profiles.insert(self.selected + 1, Profile { name, crosshair });
        self.select(self.selected + 1);
    }

    pub fn duplicate(&mut self) {
        let Profile { name, crosshair } = self.profiles[self.selected].clone();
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
        let args: &[&str] = match (windowless, self.visible) {
            (false, _) => &[],
            (true, true) => &["show"],
            (true, false) => &["hide"],
        };
        rune::release_instance();
        match updater.launch(args) {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("crosshair: can't restart: {error}");
                self.updates = Updates::Failed;
            }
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
            Command::Toggle => self.set_visible(!self.visible),
            Command::Show => self.set_visible(true),
            Command::Hide => self.set_visible(false),
            Command::Next => self.select((self.selected + 1) % self.profiles.len()),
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

    fn save(&mut self) {
        let results = [
            store(&mut self.prefs, "profiles", &model::save(&self.profiles)),
            store(&mut self.prefs, "selected", &self.selected),
            store(&mut self.prefs, "visible", &self.visible),
            store(&mut self.prefs, "auto_update", &self.auto_update.load(Ordering::Relaxed)),
            match &self.display {
                Some(name) => store(&mut self.prefs, "display", name),
                None if self.prefs.contains("display") => self.prefs.remove("display"),
                None => Ok(()),
            },
        ];
        if let Some(error) = results.into_iter().find_map(Result::err) {
            eprintln!("crosshair: can't save settings: {error}");
            self.notice = Some("Settings couldn't be saved.");
        }
    }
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
    s.hotkeys &= !refused;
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
                s.updates = Updates::Found(Outcome::Installed("0.3.0".into()));
            }),
            ("no-hotkeys", |s| s.hotkeys = false),
        ],
        ..AppSpec::new(
            "Crosshair",
            (1040.0, 720.0),
            || Studio::new(if rune::is_headless() { Prefs::memory() } else { Prefs::open(APP_ID) }),
            ui::view,
        )
    };
    let mut app = App::new(spec)
        .keep_running()
        .global_shortcut_named(TOGGLE_KEY, "toggle", "Show or hide the crosshair", |s, _| s.run(Command::Toggle))
        .global_shortcut_named(NEXT_KEY, "next", "Switch to the next profile", |s, _| s.run(Command::Next));
    let handle = app.handle();

    let opener = handle.clone();
    app = app.on_open_args(move |s, launch, _| {
        match launch.args.first().and_then(|a| a.to_str()).and_then(Command::parse) {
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
            s.handle = Some(app_handle);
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
            if let Some(command) = Command::parse(&id) {
                handle.update(move |s, _| s.run(command));
            }
        }
        _ => {}
    });
    let tray = tray.inspect_err(|error| eprintln!("crosshair: no tray icon: {error}")).ok();
    Arc::new(Mutex::new(tray))
}
