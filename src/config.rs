//! The config file, `config.toml`: what it may hold, reading it, and changing it in place.
//!
//! [`GLOBAL`], [`PROFILE`] and [`APP`] describe every setting once. The file, the command line and
//! the JSON schema are all made from these three tables.

use std::fmt;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use rune::Shortcut;
use rune::prefs::Prefs;
use rune_json::Value as Json;
use rune_toml::{DocumentMut, Value};

use crate::apps::{Aiming, Pick, Rule};
use crate::desktop::Button;
use crate::model::{self, Crosshair, FULL_HD, Filter, Profile, Resolution};

const SCHEMA_URL: &str = concat!(
    "https://raw.githubusercontent.com/teyd/crosshair/v",
    env!("CARGO_PKG_VERSION"),
    "/docs/config.schema.json"
);
const FILTERS: [&str; 3] = ["sharp", "pixelated", "soft"];
const AIMING: [&str; 3] = ["nothing", "hide", "show"];
const BUTTONS: [&str; 4] = ["right", "middle", "back", "forward"];
const AIM_MODES: [&str; 2] = ["hold", "toggle"];
/// What an app's `crosshair` may say instead of a profile's id.
const WORDS: [&str; 2] = ["current", "none"];

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub autostart: bool,
    pub auto_update: bool,
    /// Name of the display to draw on; `None` is the primary one.
    pub display: Option<String>,
    /// To show or hide the crosshair, and to switch to the next profile.
    pub hotkeys: [Option<Shortcut>; 2],
    /// Show the crosshair only while one of `apps` is in front.
    pub only_in_apps: bool,
    /// Never empty.
    pub profiles: Vec<Profile>,
    pub apps: Vec<Rule>,
}

/// What values a setting takes.
pub enum Kind {
    Text,
    Switch,
    Number(RangeInclusive<i32>),
    /// `#RRGGBB`
    Color,
    /// `native` or a size such as `1280x960`
    Size,
    Choice(&'static [&'static str]),
    /// `none` or keys such as `Ctrl+Shift+X`
    Hotkey,
    /// The same, or `global`
    OwnHotkey,
    /// A profile's id, `current` or `none`
    Pick,
}

pub struct Setting<T> {
    pub key: &'static str,
    pub kind: Kind,
    pub about: &'static str,
    /// `None` when another setting makes this one meaningless.
    pub get: fn(&T) -> Option<Value>,
    /// Only gets values that `kind` accepts.
    set: fn(&mut T, &Value),
}

pub static GLOBAL: [Setting<Config>; 6] = [
    Setting {
        key: "autostart",
        kind: Kind::Switch,
        about: "Start Crosshair at login",
        get: |c| Some(c.autostart.into()),
        set: |c, v| c.autostart = on(v),
    },
    Setting {
        key: "auto_update",
        kind: Kind::Switch,
        about: "Install new versions in the background",
        get: |c| Some(c.auto_update.into()),
        set: |c, v| c.auto_update = on(v),
    },
    Setting {
        key: "display",
        kind: Kind::Text,
        about: "Name of the display to draw on, or primary",
        get: |c| Some(c.display.as_deref().unwrap_or("primary").into()),
        set: |c, v| c.display = Some(text(v)).filter(|name| *name != "primary").map(Into::into),
    },
    Setting {
        key: "toggle_hotkey",
        kind: Kind::Hotkey,
        about: "Keys that show or hide the crosshair",
        get: |c| Some(keys(c.hotkeys[0].as_ref()).into()),
        set: |c, v| c.hotkeys[0] = hotkey(text(v)).flatten(),
    },
    Setting {
        key: "next_hotkey",
        kind: Kind::Hotkey,
        about: "Keys that switch to the next profile",
        get: |c| Some(keys(c.hotkeys[1].as_ref()).into()),
        set: |c, v| c.hotkeys[1] = hotkey(text(v)).flatten(),
    },
    Setting {
        key: "only_in_apps",
        kind: Kind::Switch,
        about: "Show the crosshair only while a program under apps is in front",
        get: |c| Some(c.only_in_apps.into()),
        set: |c, v| c.only_in_apps = on(v),
    },
];

pub static PROFILE: [Setting<Profile>; 14] = [
    Setting {
        key: "name",
        kind: Kind::Text,
        about: "Name shown in the settings window",
        get: |p| Some(p.name.as_str().into()),
        set: |p, v| p.name = text(v).into(),
    },
    Setting {
        key: "color",
        kind: Kind::Color,
        about: "Colour as #RRGGBB",
        get: |p| Some(format!("#{:06X}", p.crosshair.color).into()),
        set: |p, v| p.crosshair.color = color(text(v)).unwrap_or_default(),
    },
    Setting {
        key: "opacity",
        kind: Kind::Number(model::OPACITY),
        about: "Opacity in percent",
        get: |p| Some(p.crosshair.opacity.into()),
        set: |p, v| p.crosshair.opacity = number(v),
    },
    Setting {
        key: "length",
        kind: Kind::Number(model::LENGTH),
        about: "Length of each line in pixels; 0 draws none",
        get: |p| Some(p.crosshair.length.into()),
        set: |p, v| p.crosshair.length = number(v),
    },
    Setting {
        key: "gap",
        kind: Kind::Number(model::GAP),
        about: "Distance from the centre to each line in pixels",
        get: |p| Some(p.crosshair.gap.into()),
        set: |p, v| p.crosshair.gap = number(v),
    },
    Setting {
        key: "thickness",
        kind: Kind::Number(model::THICKNESS),
        about: "Thickness of the lines in pixels",
        get: |p| Some(p.crosshair.thickness.into()),
        set: |p, v| p.crosshair.thickness = number(v),
    },
    Setting {
        key: "dot",
        kind: Kind::Number(model::DOT),
        about: "Width of the centre dot in pixels; 0 draws none",
        get: |p| Some(p.crosshair.dot.into()),
        set: |p, v| p.crosshair.dot = number(v),
    },
    Setting {
        key: "round_dot",
        kind: Kind::Switch,
        about: "Draw the dot round instead of square",
        get: |p| Some(p.crosshair.round_dot.into()),
        set: |p, v| p.crosshair.round_dot = on(v),
    },
    Setting {
        key: "outline",
        kind: Kind::Number(model::OUTLINE),
        about: "Width of the black edge in pixels; 0 draws none",
        get: |p| Some(p.crosshair.outline.into()),
        set: |p, v| p.crosshair.outline = number(v),
    },
    Setting {
        key: "offset_x",
        kind: Kind::Number(model::OFFSET),
        about: "Distance to the right of the display's centre in pixels",
        get: |p| Some(p.crosshair.dx.into()),
        set: |p, v| p.crosshair.dx = number(v),
    },
    Setting {
        key: "offset_y",
        kind: Kind::Number(model::OFFSET),
        about: "Distance below the display's centre in pixels",
        get: |p| Some(p.crosshair.dy.into()),
        set: |p, v| p.crosshair.dy = number(v),
    },
    // Before the two settings that only mean something with it.
    Setting {
        key: "resolution",
        kind: Kind::Size,
        about: "Size the crosshair as in a game at this resolution, such as 1280x960, or native",
        get: |p| Some(p.crosshair.resolution.map_or("native".into(), |r| format!("{}x{}", r.width, r.height)).into()),
        set: |p, v| {
            let looks = p.crosshair.resolution.unwrap_or(FULL_HD);
            p.crosshair.resolution = size(text(v)).map(|[width, height]| Resolution { width, height, ..looks });
        },
    },
    Setting {
        key: "stretch",
        kind: Kind::Switch,
        about: "With a resolution: fill the screen, which widens 4:3",
        get: |p| p.crosshair.resolution.map(|r| r.stretch.into()),
        set: |p, v| {
            if let Some(r) = &mut p.crosshair.resolution {
                r.stretch = on(v);
            }
        },
    },
    Setting {
        key: "filter",
        kind: Kind::Choice(&FILTERS),
        about: "With a resolution: how the crosshair is enlarged",
        get: |p| p.crosshair.resolution.map(|r| FILTERS[r.filter as usize].into()),
        set: |p, v| {
            if let (Some(r), Some(i)) = (&mut p.crosshair.resolution, FILTERS.iter().position(|f| *f == text(v))) {
                r.filter = Filter::ALL[i];
            }
        },
    },
];

pub static APP: [Setting<Rule>; 8] = [
    Setting {
        key: "name",
        kind: Kind::Text,
        about: "Name shown in the settings window",
        get: |r| Some(r.name.as_str().into()),
        set: |r, v| r.name = text(v).into(),
    },
    Setting {
        key: "program",
        kind: Kind::Text,
        about: "The program's file, window class or bundle id; `crosshair programs` lists the open ones",
        get: |r| Some(r.program.as_str().into()),
        set: |r, v| r.program = text(v).trim().into(),
    },
    Setting {
        key: "crosshair",
        kind: Kind::Pick,
        about: "The profile to show in this program",
        get: |r| {
            Some(match &r.crosshair {
                Pick::Current => "current".into(),
                Pick::None => "none".into(),
                Pick::Profile(id) => id.as_str().into(),
            })
        },
        set: |r, v| {
            r.crosshair = match text(v) {
                "current" => Pick::Current,
                "none" => Pick::None,
                id => Pick::Profile(id.into()),
            }
        },
    },
    Setting {
        key: "while_aiming",
        kind: Kind::Choice(&AIMING),
        about: "Hide the crosshair while aiming, or show it only then",
        get: |r| Some(AIMING[r.aiming as usize].into()),
        set: |r, v| r.aiming = Aiming::ALL[position(&AIMING, v)],
    },
    Setting {
        key: "aim_button",
        kind: Kind::Choice(&BUTTONS),
        about: "The mouse button that aims",
        get: |r| Some(BUTTONS[r.button as usize].into()),
        set: |r, v| r.button = Button::ALL[position(&BUTTONS, v)],
    },
    Setting {
        key: "aim_mode",
        kind: Kind::Choice(&AIM_MODES),
        about: "Whether the program aims while the button is held, or from one press to the next",
        get: |r| Some(AIM_MODES[usize::from(r.toggle)].into()),
        set: |r, v| r.toggle = position(&AIM_MODES, v) == 1,
    },
    Setting {
        key: "toggle_hotkey",
        kind: Kind::OwnHotkey,
        about: "Keys that show or hide the crosshair in this program",
        get: |r| Some(own_keys(r.hotkeys[0].as_ref()).into()),
        set: |r, v| r.hotkeys[0] = hotkey(text(v)),
    },
    Setting {
        key: "next_hotkey",
        kind: Kind::OwnHotkey,
        about: "Keys that switch to the next profile in this program",
        get: |r| Some(own_keys(r.hotkeys[1].as_ref()).into()),
        set: |r, v| r.hotkeys[1] = hotkey(text(v)),
    },
];

/// The tables under `[profiles]` or `[apps]`, each with its own id.
pub trait Entry: Clone + PartialEq + 'static {
    const TABLE: &'static str;
    fn settings() -> &'static [Setting<Self>];
    fn id(&self) -> &str;
    fn blank(id: &str) -> Self;
}

impl Entry for Profile {
    const TABLE: &'static str = "profiles";
    fn settings() -> &'static [Setting<Self>] {
        &PROFILE
    }
    fn id(&self) -> &str {
        &self.id
    }
    fn blank(id: &str) -> Self {
        Self { id: id.into(), name: id.into(), crosshair: Crosshair::default() }
    }
}

impl Entry for Rule {
    const TABLE: &'static str = "apps";
    fn settings() -> &'static [Setting<Self>] {
        &APP
    }
    fn id(&self) -> &str {
        &self.id
    }
    fn blank(id: &str) -> Self {
        Self::new(id.into(), id.into(), String::new())
    }
}

/// Which of `choices` a value that [`Kind::accepts`] names.
fn position(choices: &[&str], value: &Value) -> usize {
    choices.iter().position(|c| *c == text(value)).unwrap_or_default()
}

fn own_keys(own: Option<&Option<Shortcut>>) -> String {
    own.map_or("global".into(), |own| keys(own.as_ref()))
}

fn on(value: &Value) -> bool {
    matches!(value, Value::Bool(true))
}

fn number(value: &Value) -> i32 {
    if let Value::Integer(n) = value { i32::try_from(*n).unwrap_or_default() } else { 0 }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let hex = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

/// Reads keys such as `Ctrl+Shift+X`, or `none`.
fn hotkey(text: &str) -> Option<Option<Shortcut>> {
    if text == "none" {
        return Some(None);
    }
    let shortcut: Shortcut = text.parse().ok()?;
    shortcut.require_modifier().is_ok().then_some(Some(shortcut))
}

/// A hotkey the way the config file spells it.
pub fn keys(shortcut: Option<&Shortcut>) -> String {
    let capital = |word: &str| word[..1].to_ascii_uppercase() + &word[1..];
    shortcut.map_or("none".into(), |s| s.to_string().split('+').map(capital).collect::<Vec<_>>().join("+"))
}

/// Reads a size such as `1280x960`.
pub fn size(text: &str) -> Option<[i32; 2]> {
    let (width, height) = text.split_once('x')?;
    let side = |s: &str| s.parse().ok().filter(|n| model::SIDE.contains(n));
    Some([side(width)?, side(height)?])
}

impl Kind {
    fn accepts(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Text, Value::String(_)) | (Self::Switch, Value::Bool(_)) => true,
            (Self::Number(range), Value::Integer(n)) => i32::try_from(*n).is_ok_and(|n| range.contains(&n)),
            (Self::Color, Value::String(s)) => color(s).is_some(),
            (Self::Size, Value::String(s)) => s == "native" || size(s).is_some(),
            (Self::Choice(all), Value::String(s)) => all.contains(&s.as_str()),
            (Self::Hotkey, Value::String(s)) => hotkey(s).is_some(),
            (Self::OwnHotkey, Value::String(s)) => s == "global" || hotkey(s).is_some(),
            (Self::Pick, Value::String(s)) => valid_id(s),
            _ => false,
        }
    }

    /// Reads what someone typed on the command line.
    fn value(&self, typed: &str) -> Value {
        match (self, typed) {
            (Self::Switch, "true" | "on") => true.into(),
            (Self::Switch, "false" | "off") => false.into(),
            (Self::Number(_), _) => typed.parse::<i64>().map_or(typed.into(), Into::into),
            _ => typed.into(),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Switch => "switch",
            Self::Number(_) => "number",
            Self::Color => "color",
            Self::Size => "size",
            Self::Choice(_) => "choice",
            Self::Hotkey | Self::OwnHotkey => "hotkey",
            Self::Pick => "crosshair",
        }
    }

    /// The JSON schema of the values, which also goes into `list --json`.
    pub fn schema(&self) -> Vec<(String, Json)> {
        let kind = |name: &str| ("type".into(), name.into());
        match self {
            Self::Text | Self::Hotkey | Self::OwnHotkey | Self::Pick => vec![kind("string")],
            Self::Switch => vec![kind("boolean")],
            Self::Number(range) => vec![
                kind("integer"),
                ("minimum".into(), (*range.start()).into()),
                ("maximum".into(), (*range.end()).into()),
            ],
            Self::Color => vec![kind("string"), ("pattern".into(), "^#[0-9A-Fa-f]{6}$".into())],
            Self::Size => vec![kind("string"), ("pattern".into(), "^(native|[0-9]{3,4}x[0-9]{3,4})$".into())],
            Self::Choice(all) => {
                vec![kind("string"), ("enum".into(), Json::from(all.to_vec()))]
            }
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Text => f.write_str("text"),
            Self::Switch => f.write_str("true or false"),
            Self::Number(range) => write!(f, "a whole number from {} to {}", range.start(), range.end()),
            Self::Color => f.write_str("a colour such as \"#00FF00\""),
            Self::Size => {
                let (low, high) = (model::SIDE.start(), model::SIDE.end());
                write!(f, "\"native\" or a size such as \"1280x960\", with sides from {low} to {high}")
            }
            Self::Choice(all) => write!(f, "one of {}", all.join(", ")),
            Self::Pick => f.write_str("current, none, or the id of a profile"),
            Self::OwnHotkey => write!(f, "global, {}", Self::Hotkey),
            Self::Hotkey => f.write_str("none, or keys with Ctrl, Alt or Super such as \"Ctrl+Shift+X\""),
        }
    }
}

/// What is wrong with a config, for a person or an agent to fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: Option<usize>,
    pub message: String,
}

impl Problem {
    fn new(message: impl Into<String>) -> Self {
        Self { line: None, message: message.into() }
    }

    fn syntax(error: &rune_toml::TomlError) -> Self {
        Self { line: Some(error.line), message: error.kind.to_string() }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        f.write_str(&self.message)
    }
}

/// The line that sets `key` in the table `section`, if it's written the usual way.
fn line_of(source: &str, section: &str, key: &str) -> Option<usize> {
    let mut current = "";
    for (i, line) in source.lines().enumerate() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            current = header.split(']').next().unwrap_or_default().trim();
            if key.is_empty() && current == section {
                return Some(i + 1);
            }
        } else if current == section && line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            return Some(i + 1);
        }
    }
    None
}

fn read_table<T>(
    source: &str,
    settings: &[Setting<T>],
    section: &str,
    table: &[(String, Value)],
    target: &mut T,
) -> Result<(), Problem> {
    let problem = |key: &str, message: String| Err(Problem { line: line_of(source, section, key), message });
    if let Some((key, _)) = table.iter().find(|(key, _)| settings.iter().all(|s| s.key != key)) {
        let known = settings.iter().map(|s| s.key).collect::<Vec<_>>().join(", ");
        return problem(key, format!("there is no setting {key}; known here: {known}"));
    }
    for s in settings {
        let Some((_, value)) = table.iter().find(|(key, _)| key == s.key) else { continue };
        if !s.kind.accepts(value) {
            return problem(s.key, format!("{} must be {}", s.key, s.kind));
        }
        (s.set)(target, value);
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Turns a name into an id that `taken` doesn't hold yet.
pub fn new_id<T: Entry>(name: &str, taken: &[T]) -> String {
    let words: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let base = words.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    let base = if base.is_empty() { T::TABLE.trim_end_matches('s').into() } else { base };
    let free = |id: &String| find(taken, id).is_none() && !WORDS.contains(&id.as_str());
    std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(free).unwrap_or_default()
}

impl Default for Config {
    fn default() -> Self {
        let hotkeys = ["Ctrl+Shift+X", "Ctrl+Shift+C"].map(|keys| keys.parse().ok());
        Self {
            autostart: false,
            auto_update: true,
            display: None,
            hotkeys,
            only_in_apps: false,
            profiles: model::presets(),
            apps: Vec::new(),
        }
    }
}

fn find<'a, T: Entry>(entries: &'a [T], id: &str) -> Option<&'a T> {
    entries.iter().find(|e| e.id() == id)
}

fn wrong_id<T: Entry>(id: &str) -> Problem {
    let table = T::TABLE;
    Problem::new(format!("the id {id:?} under {table} may only hold letters, digits, - and _"))
}

/// The entry with this id, which is added if it doesn't exist yet.
fn entry<'a, T: Entry>(entries: &'a mut Vec<T>, id: &str) -> Result<&'a mut T, Problem> {
    if !valid_id(id) {
        return Err(wrong_id::<T>(id));
    }
    let index = entries.iter().position(|e| e.id() == id).unwrap_or_else(|| {
        entries.push(T::blank(id));
        entries.len() - 1
    });
    Ok(&mut entries[index])
}

fn read_entries<T: Entry>(source: &str, table: &Value, entries: &mut Vec<T>) -> Result<(), Problem> {
    let name = T::TABLE;
    let table = table.as_table().ok_or_else(|| Problem::new(format!("{name} must be a table")))?;
    for (id, table) in table {
        let section = format!("{name}.{id}");
        let target = entry(entries, id)?;
        let table = table.as_table().ok_or_else(|| Problem::new(format!("{section} must be a table")))?;
        read_table(source, T::settings(), &section, table, target)?;
    }
    Ok(())
}

impl Config {
    pub fn parse(source: &str) -> Result<Self, Problem> {
        let mut config = Self { profiles: Vec::new(), ..Self::default() };
        config.read(source)?;
        Ok(config)
    }

    /// Adds what `source` holds, which may be a whole config or a part of one. Everything it
    /// doesn't mention stays.
    pub fn merged(&self, source: &str) -> Result<Self, Problem> {
        let mut config = self.clone();
        if config.read(source)? { Ok(config) } else { Err(Problem::new("there are no settings in it")) }
    }

    /// Returns whether `source` had any settings.
    fn read(&mut self, source: &str) -> Result<bool, Problem> {
        let root = rune_toml::parse(source).map_err(|e| Problem::syntax(&e))?;
        let (tables, global): (Vec<_>, Vec<_>) = root
            .as_table()
            .unwrap_or_default()
            .iter()
            .cloned()
            .partition(|(key, _)| key == Profile::TABLE || key == Rule::TABLE);
        read_table(source, &GLOBAL, "", &global, self)?;
        for (key, table) in &tables {
            if key == Profile::TABLE {
                read_entries(source, table, &mut self.profiles)?;
            } else {
                read_entries(source, table, &mut self.apps)?;
            }
        }
        if self.profiles.is_empty() {
            self.profiles = model::presets();
        }
        self.check(source)?;
        Ok(!tables.is_empty() || !global.is_empty())
    }

    /// Looks for settings that are fine alone but not together.
    fn check(&self, source: &str) -> Result<(), Problem> {
        let problem = |section: &str, keys: &[&str], message: String| {
            Err(Problem { line: keys.iter().find_map(|key| line_of(source, section, key)), message })
        };
        let same = |keys: &[Option<Shortcut>; 2]| keys[0].is_some() && keys[0] == keys[1];
        if same(&self.hotkeys) {
            return problem("", &["next_hotkey", "toggle_hotkey"], "both hotkeys are the same".into());
        }
        if let Some(p) = self.profiles.iter().find(|p| WORDS.contains(&p.id.as_str())) {
            let message = format!("a profile can't have the id {}, which has a meaning under apps", p.id);
            return problem(&format!("profiles.{}", p.id), &[""], message);
        }
        for (i, rule) in self.apps.iter().enumerate() {
            let section = format!("apps.{}", rule.id);
            if rule.program.is_empty() {
                return problem(&section, &["program", ""], format!("{section} needs a program"));
            }
            if self.apps[..i].iter().any(|other| other.program.eq_ignore_ascii_case(&rule.program)) {
                return problem(&section, &["program"], format!("there are two apps for the program {}", rule.program));
            }
            if let Pick::Profile(id) = &rule.crosshair
                && self.profile(id).is_none()
            {
                return problem(
                    &section,
                    &["crosshair"],
                    format!("{section} uses the profile {id}, which doesn't exist"),
                );
            }
            if same(&rule.hotkeys(&self.hotkeys)) {
                return problem(
                    &section,
                    &["next_hotkey", "toggle_hotkey"],
                    format!("both hotkeys of {section} are the same"),
                );
            }
        }
        Ok(())
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        find(&self.profiles, id)
    }

    /// Sets the setting at `path`, such as `profiles.dot.color`, to what someone typed. A profile
    /// or app that doesn't exist yet is added.
    pub fn assign(&mut self, path: &str, typed: &str) -> Result<(), Problem> {
        fn put<T>(settings: &[Setting<T>], path: &str, key: &str, typed: &str, target: &mut T) -> Result<(), Problem> {
            let s = settings.iter().find(|s| s.key == key).ok_or_else(|| unknown(path))?;
            let value = s.kind.value(typed);
            if !s.kind.accepts(&value) {
                return Err(Problem::new(format!("{path} must be {}", s.kind)));
            }
            (s.set)(target, &value);
            match (s.get)(target) {
                Some(_) => Ok(()),
                None => Err(Problem::new(format!("{path} needs a resolution first"))),
            }
        }
        fn put_entry<T: Entry>(entries: &mut Vec<T>, path: &str, rest: &str, typed: &str) -> Result<(), Problem> {
            let (id, key) = rest.split_once('.').ok_or_else(|| unknown(path))?;
            put(T::settings(), path, key, typed, entry(entries, id)?)
        }
        match path.split_once('.') {
            Some(("profiles", rest)) => put_entry(&mut self.profiles, path, rest, typed),
            Some(("apps", rest)) => put_entry(&mut self.apps, path, rest, typed),
            _ => put(&GLOBAL, path, path, typed, self),
        }
    }

    /// Removes a profile (`profiles.dot`) or an app (`apps.rust`).
    pub fn remove(&mut self, path: &str) -> Result<(), Problem> {
        if let Some(id) = path.strip_prefix("apps.") {
            let index = self.apps.iter().position(|r| r.id == id).ok_or_else(|| unknown(path))?;
            self.apps.remove(index);
            return Ok(());
        }
        let id = path.strip_prefix("profiles.").unwrap_or(path);
        let index = self.profiles.iter().position(|p| p.id == id).ok_or_else(|| unknown(path))?;
        if self.profiles.len() == 1 {
            return Err(Problem::new("the last profile can't be removed"));
        }
        if let Some(rule) = self.apps.iter().find(|r| r.crosshair == Pick::Profile(id.into())) {
            return Err(Problem::new(format!("apps.{} still uses the profile {id}", rule.id)));
        }
        self.profiles.remove(index);
        Ok(())
    }

    /// Every setting with its path and value.
    pub fn list(&self) -> Vec<Listed> {
        fn rows<T>(prefix: &str, settings: &'static [Setting<T>], target: &T) -> Vec<Listed> {
            let row = |s: &'static Setting<T>| Listed {
                path: format!("{prefix}{}", s.key),
                value: (s.get)(target),
                kind: &s.kind,
                about: s.about,
            };
            settings.iter().map(row).collect()
        }
        fn entries<T: Entry>(entries: &[T]) -> impl Iterator<Item = Listed> {
            entries.iter().flat_map(|e| rows(&format!("{}.{}.", T::TABLE, e.id()), T::settings(), e))
        }
        rows("", &GLOBAL, self).into_iter().chain(entries(&self.profiles)).chain(entries(&self.apps)).collect()
    }
}

pub struct Listed {
    pub path: String,
    pub value: Option<Value>,
    pub kind: &'static Kind,
    pub about: &'static str,
}

fn unknown(path: &str) -> Problem {
    Problem::new(format!("there is nothing called {path}; `crosshair list` shows every setting"))
}

/// A new file's text, with every setting written out.
pub fn fresh(config: &Config) -> Result<String, Problem> {
    let header = format!(
        "#:schema {SCHEMA_URL}\n\
         # Crosshair applies changes to this file as soon as you save it.\n\
         # `crosshair list` explains every setting, `crosshair check` finds mistakes.\n\n\
         autostart = false\n\
         auto_update = true\n\
         toggle_hotkey = \"Ctrl+Shift+X\"\n\
         next_hotkey = \"Ctrl+Shift+C\"\n\
         only_in_apps = false\n"
    );
    edit(&header, &Config::default(), config)
}

/// Puts the differences between `old` and `new` into `source`. Everything else in it, comments
/// included, stays as it is.
pub fn edit(source: &str, old: &Config, new: &Config) -> Result<String, Problem> {
    fn failed(e: rune_toml::TomlError) -> Problem {
        Problem::syntax(&e)
    }
    fn edit_entries<T: Entry>(doc: &mut DocumentMut, old: &[T], new: &[T]) -> Result<(), Problem> {
        for e in old.iter().filter(|e| find(new, e.id()).is_none()) {
            doc.remove(&[T::TABLE, e.id()]).map_err(failed)?;
        }
        for e in new {
            let old = find(old, e.id()).filter(|_| doc.contains(&[T::TABLE, e.id()]));
            let Some(old) = old else {
                let all = T::settings().iter().filter_map(|s| Some((s.key.to_owned(), (s.get)(e)?))).collect();
                doc.set(&[T::TABLE, e.id()], Value::Table(all)).map_err(failed)?;
                continue;
            };
            for s in T::settings() {
                let path = [T::TABLE, e.id(), s.key];
                match (s.get)(e) {
                    value if value == (s.get)(old) => {}
                    Some(value) => drop(doc.set(&path, value).map_err(failed)?),
                    None => drop(doc.remove(&path).map_err(failed)?),
                }
            }
        }
        Ok(())
    }
    let mut doc = DocumentMut::parse(source).map_err(failed)?;
    for s in &GLOBAL {
        if let Some(value) = (s.get)(new).filter(|v| Some(v) != (s.get)(old).as_ref()) {
            doc.set(&[s.key], value).map_err(failed)?;
        }
    }
    edit_entries(&mut doc, &old.profiles, &new.profiles)?;
    edit_entries(&mut doc, &old.apps, &new.apps)?;
    Ok(doc.into_string())
}

/// Where the config file is. `None` when the system names no home folder.
pub fn path() -> Option<PathBuf> {
    Some(rune_core::dirs::AppDirs::new("crosshair")?.config().join("config.toml"))
}

/// The file's text, or `None` if there is no file.
fn read(path: &Path) -> Result<Option<String>, Problem> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text.trim_start_matches('\u{feff}').into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Problem::new(format!("can't read {}: {e}", path.display()))),
    }
}

fn write(path: &Path, text: &str) -> Result<(), Problem> {
    // Many people keep their config files elsewhere and link to them. Replace the file, not the link.
    let target = path.canonicalize().unwrap_or_else(|_| path.into());
    let result = rune_core::fs::write_atomic(&target, text.as_bytes());
    result.map_err(|e| Problem::new(format!("can't write {}: {e}", path.display())))
}

pub fn load(path: &Path) -> Result<Option<Config>, Problem> {
    read(path)?.map(|text| Config::parse(&text)).transpose()
}

/// Loads the config, and creates the file if there is none: from the settings of version 0.2,
/// which kept them elsewhere, or from the presets.
pub fn open(path: &Path, prefs: &Prefs) -> Result<Config, Problem> {
    if let Some(config) = load(path)? {
        return Ok(config);
    }
    let config = Config {
        auto_update: prefs.get("auto_update").unwrap_or(true),
        display: prefs.get("display"),
        profiles: model::load(&prefs.get::<String>("profiles").unwrap_or_default()),
        ..Config::default()
    };
    write(path, &fresh(&config)?)?;
    Ok(config)
}

/// Saves the change from `old` to `new` and returns what the file now says. Edits that someone
/// else made to other settings in the meantime survive.
pub fn save(path: &Path, old: &Config, new: &Config) -> Result<Config, Problem> {
    let text = match read(path)? {
        // Never touch a file that has a mistake in it.
        Some(text) => Config::parse(&text).and_then(|_| edit(&text, old, new))?,
        None => fresh(new)?,
    };
    let config = Config::parse(&text)?;
    write(path, &text)?;
    Ok(config)
}

pub fn object<const N: usize>(entries: [(&str, Json); N]) -> Json {
    Json::from(entries.map(|(key, value)| (key.to_owned(), value)).to_vec())
}

/// The JSON schema of the file, for editors and agents.
pub fn schema() -> Json {
    fn table<T>(settings: &[Setting<T>]) -> Vec<(String, Json)> {
        let entry = |s: &Setting<T>| {
            let mut schema = s.kind.schema();
            schema.push(("description".into(), s.about.into()));
            (s.key.to_owned(), Json::from(schema))
        };
        settings.iter().map(entry).collect()
    }
    fn entries<T: Entry>(about: &str) -> (String, Json) {
        let entry = object([
            ("type", "object".into()),
            ("additionalProperties", false.into()),
            ("properties", Json::from(table(T::settings()))),
        ]);
        let all = object([
            ("type", "object".into()),
            ("description", about.into()),
            ("patternProperties", object([("^[A-Za-z0-9_-]+$", entry)])),
            ("additionalProperties", false.into()),
        ]);
        (T::TABLE.into(), all)
    }
    let mut properties = table(&GLOBAL);
    properties.push(entries::<Profile>("The crosshairs, each under an id of letters, digits, - and _"));
    properties.push(entries::<Rule>("What changes while a program is in front, each under an id like the crosshairs"));
    object([
        ("$schema", "http://json-schema.org/draft-07/schema#".into()),
        ("title", "Crosshair config".into()),
        ("type", "object".into()),
        ("additionalProperties", false.into()),
        ("properties", Json::from(properties)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_file_reads_back_the_same() {
        let mut config = Config { auto_update: false, display: Some("DP-1".into()), ..Config::default() };
        config.assign("profiles.night.resolution", "1280x960").unwrap();
        config.assign("profiles.night.filter", "soft").unwrap();
        assert_eq!(Config::parse(&fresh(&config).unwrap()), Ok(config));
        assert_eq!(Config::parse(&fresh(&Config::default()).unwrap()), Ok(Config::default()));
        assert_eq!(Config::parse(""), Ok(Config::default()));
    }

    #[test]
    fn edits_keep_comments_and_everything_untouched() {
        let source = "# mine\nauto_update = true # yes\n\n[profiles.a] # first\nlength = 5 # long\ngap = 1\n\n\
                      # second\n[profiles.b]\ndot = 3\nresolution = \"1280x960\"\nfilter = \"soft\"\n";
        let old = Config::parse(source).unwrap();
        let mut new = old.clone();
        new.assign("profiles.a.length", "9").unwrap();
        new.assign("profiles.b.color", "#ff0000").unwrap();
        new.assign("profiles.b.resolution", "native").unwrap();
        let text = edit(source, &old, &new).unwrap();
        for kept in ["# mine\n", "= true # yes", "[profiles.a] # first\nlength = 9 # long\ngap = 1\n", "# second\n"] {
            assert!(text.contains(kept), "{kept:?} in\n{text}");
        }
        assert!(!text.contains("filter"), "{text}");
        assert_eq!(Config::parse(&text), Ok(new.clone()));

        new.remove("profiles.a").unwrap();
        let text = edit(source, &old, &new).unwrap();
        assert_eq!(Config::parse(&text), Ok(new.clone()));
        assert!(new.remove("profiles.b").is_err(), "the last one stays");
    }

    #[test]
    fn mistakes_name_the_line_and_what_is_allowed() {
        let error = |source: &str| Config::parse(source).unwrap_err().to_string();
        assert_eq!(error("[profiles.a]\ngap = 1\nlength = 99"), "line 3: length must be a whole number from 0 to 30");
        assert!(
            error("[profiles.a]\nlenght = 9")
                .starts_with("line 2: there is no setting lenght; known here: name, color")
        );
        assert!(error("auto_update = \"yes\"").starts_with("line 1: auto_update must be true or false"));
        assert!(error("[profiles.a]\ncolor = #FFF").starts_with("line 2: "));
        for bad in ["profiles = 1", "[profiles]\na = 1", "[profiles.\"a b\"]", "[profiles.a]\nresolution = \"1x1\""] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn assignments_are_checked() {
        let mut config = Config::default();
        for (path, typed) in
            [("nothing", "1"), ("profiles.dot", "1"), ("profiles.dot.gap", "x"), ("profiles.dot.filter", "soft")]
        {
            assert!(config.assign(path, typed).is_err(), "{path}={typed}");
        }
        assert_eq!(config, Config::default());
        for bad in ["X", "Ctrl+", "Shift+A", ""] {
            assert!(config.assign("next_hotkey", bad).is_err(), "{bad:?}");
        }
        config.assign("next_hotkey", "alt+f9").unwrap();
        assert_eq!(keys(config.hotkeys[1].as_ref()), "Alt+F9");
        config.assign("next_hotkey", "ctrl+shift+x").unwrap();
        assert!(Config::parse(&fresh(&config).unwrap()).is_err(), "both are the same");
        config.assign("next_hotkey", "none").unwrap();
        assert_eq!(Config::parse(&fresh(&config).unwrap()), Ok(config.clone()));
        config.assign("auto_update", "off").unwrap();
        config.assign("profiles.new.length", "7").unwrap();
        assert!(!config.auto_update && config.profile("new").unwrap().crosshair.length == 7);
    }

    #[test]
    fn a_change_by_someone_else_survives_and_a_broken_file_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("crosshair-config-{}", std::process::id()));
        let path = dir.join("config.toml");
        let seen = open(&path, &Prefs::memory()).unwrap();
        let theirs = read(&path).unwrap().unwrap().replace("length = 0", "length = 8");
        write(&path, &theirs).unwrap();
        let mut ours = seen.clone();
        ours.assign("profiles.normal.gap", "9").unwrap();
        let both = save(&path, &seen, &ours).unwrap();
        assert_eq!(both.profile("normal").unwrap().crosshair.gap, 9);
        assert_eq!(both.profile("dot").unwrap().crosshair.length, 8);

        write(&path, "length = [").unwrap();
        assert!(save(&path, &seen, &ours).is_err());
        assert_eq!(read(&path).unwrap().unwrap(), "length = [");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_of_version_0_2_move_over() {
        let dir = std::env::temp_dir().join(format!("crosshair-move-{}", std::process::id()));
        let mut prefs = Prefs::memory();
        prefs.set("profiles", "x1;c=FF0000;l=9\tMy Cross\nx1;l=3\tMy Cross").unwrap();
        prefs.set("auto_update", &false).unwrap();
        let config = open(&dir.join("config.toml"), &prefs).unwrap();
        let ids: Vec<_> = config.profiles.iter().map(|p| (p.id.as_str(), p.crosshair.length)).collect();
        assert_eq!((ids, config.auto_update), (vec![("my-cross", 9), ("my-cross-2", 3)], false));
        assert_eq!(load(&dir.join("config.toml")), Ok(Some(config)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_published_schema_is_current() {
        let schema = rune_json::to_string_pretty(&schema()).unwrap();
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/config.schema.json");
        let published = std::fs::read_to_string(file).unwrap_or_default().replace("\r\n", "\n");
        assert!(published.trim() == schema.trim(), "run `cargo run -- schema > docs/config.schema.json`");
    }

    #[test]
    fn apps_read_back_and_refer_to_profiles_that_exist() {
        let mut config = Config::default();
        for (key, value) in [
            ("program", "RustClient.exe"),
            ("crosshair", "dot"),
            ("while_aiming", "hide"),
            ("aim_button", "back"),
            ("aim_mode", "toggle"),
            ("toggle_hotkey", "none"),
            ("next_hotkey", "alt+f9"),
        ] {
            config.assign(&format!("apps.rust.{key}"), value).unwrap();
        }
        let text = fresh(&config).unwrap();
        assert_eq!(Config::parse(&text), Ok(config.clone()));
        assert!(text.contains("[apps.rust]\nname = \"rust\"\nprogram = \"RustClient.exe\"\n"), "{text}");
        assert_eq!(config.apps[0].hotkeys(&config.hotkeys).map(|k| keys(k.as_ref())), ["none", "Alt+F9"]);
        assert!(config.remove("dot").unwrap_err().message.contains("apps.rust still uses"));
        config.remove("apps.rust").unwrap();
        config.remove("dot").unwrap();

        let error = |source: &str| Config::parse(source).unwrap_err().to_string();
        let app = "[apps.a]\nprogram = \"a\"\n";
        assert_eq!(error("[apps.a]\nname = \"A\""), "line 1: apps.a needs a program");
        assert_eq!(error(&format!("{app}crosshair = \"x\"")), "line 3: apps.a uses the profile x, which doesn't exist");
        assert!(error(&format!("{app}[apps.b]\nprogram = \"A\"")).starts_with("line 4: there are two apps"));
        assert!(error(&format!("{app}next_hotkey = \"Ctrl+Shift+X\"")).starts_with("line 3: both hotkeys of apps.a"));
        assert!(error("[profiles.none]").starts_with("line 1: a profile can't have the id none"));
        assert_eq!(new_id("None", &config.profiles), "none-2");
    }

    #[test]
    fn a_pasted_part_changes_only_what_it_mentions() {
        let old = Config::default();
        let part =
            "only_in_apps = true\n[profiles.dot]\ndot = 9\n[apps.game]\nprogram = \"game\"\ncrosshair = \"dot\"\n";
        let new = old.merged(part).unwrap();
        assert!(new.only_in_apps && new.apps.len() == 1 && new.profiles.len() == old.profiles.len());
        let [before, after] = [&old, &new].map(|c| c.profile("dot").unwrap().crosshair);
        assert_eq!(after, Crosshair { dot: 9, ..before });
        assert_eq!(new.merged(&fresh(&old).unwrap()).unwrap().apps.len(), 1);
        for bad in ["", "# nothing", "hello", "x = 1", "[apps.game]"] {
            assert!(old.merged(bad).is_err(), "{bad:?}");
        }
    }
}
