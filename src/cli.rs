//! The commands that answer in the terminal. They read and change the config file themselves, so
//! they work whether or not the app is running. A running app notices the change.

use std::fs::File;
use std::path::Path;
use std::process::ExitCode;

use rune::prefs::Prefs;
use rune_core::dirs::AppDirs;
use rune_json::Value as Json;
use rune_toml::Value;

use crate::app::{self, APP_ID, Command};
use crate::config::{self, Config, Problem, object};
use crate::{autostart, desktop, reticle, update};

pub const USAGE: &str = "\
Usage: crosshair [COMMAND]

Without a command, opens the settings window.

Control the crosshair, and start the app if it isn't running:
  start                   run in the background, without the settings window
  toggle                  show or hide the crosshair
  show | hide             show or hide it
  next                    switch to the next profile
  quit                    quit

Settings, with or without the app running (add --json for scripts and agents):
  status                  what is on screen, and where the config file is
  list                    every setting, its value and what it takes
  get PATH                one setting, or all under a path such as profiles.dot
  set PATH=VALUE...       change settings, all or none; a new id adds a profile or an app
  remove PATH             remove a profile or an app, such as apps.rust
  use PROFILE             switch to a profile
  apply FILE              take over a config or a part of one; - reads what is piped in
  programs                the open programs, by the names that apps use
  check [FILE]            look for mistakes in the config file
  render FILE [PROFILE]   draw a profile into an enlarged PNG image
  changelog               what is new in this version
  schema                  the JSON schema of the config file
  skill                   instructions for AI agents

Example: crosshair set profiles.dot.color=#FF0000 profiles.dot.dot=6

Exit codes: 0 done, 1 failed, 2 wrong usage.
";

/// Bump it when a reply changes in a way that breaks a script.
const REPLY_VERSION: i32 = 1;
/// What `render` assumes, since a crosshair sized for a resolution depends on the display.
const DISPLAY: (u32, u32) = (2560, 1440);

struct Reply {
    text: String,
    json: Vec<(String, Json)>,
}

impl Reply {
    fn new<const N: usize>(text: impl Into<String>, json: [(&str, Json); N]) -> Self {
        Self { text: text.into(), json: json.map(|(k, v)| (k.to_owned(), v)).to_vec() }
    }
}

enum Failure {
    Usage(String),
    Problem(Problem),
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

/// Runs a terminal command. `None` when `args` isn't one.
pub fn run(args: &[String]) -> Option<ExitCode> {
    let json = args.iter().any(|a| a == "--json");
    let args: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--json").collect();
    let (command, args) = args.split_first()?;
    let result = match (*command, args) {
        ("status", []) => status(),
        ("list", []) => list(""),
        ("get", [path]) => list(path),
        ("set", [_, ..]) => set(args),
        ("remove", [path]) => remove(path),
        ("use", [profile]) => switch(profile),
        ("apply", [file]) => apply(file),
        ("programs", []) => Ok(programs()),
        ("check", []) => settings_path().and_then(|path| check(&path)),
        ("check", [file]) => check(Path::new(file)),
        ("render", [file]) => render(file, None),
        ("render", [file, profile]) => render(file, Some(profile)),
        ("changelog", []) => {
            println!("Crosshair {}\n\n{}", update::VERSION, update::CHANGELOG.trim_end());
            return Some(ExitCode::SUCCESS);
        }
        ("schema", []) => {
            println!("{}", rune_json::to_string_pretty(&config::schema()).unwrap_or_default());
            return Some(ExitCode::SUCCESS);
        }
        ("skill", []) => {
            print!("{}", include_str!("../skills/crosshair/SKILL.md"));
            return Some(ExitCode::SUCCESS);
        }
        (
            "status" | "list" | "get" | "set" | "remove" | "use" | "apply" | "programs" | "check" | "render"
            | "changelog" | "schema" | "skill",
            _,
        ) => Err(Failure::Usage(format!("wrong arguments for '{command}'"))),
        _ => return None,
    };
    let (text, mut fields, code) = match result {
        Ok(reply) => (Ok(reply.text), reply.json, 0),
        Err(Failure::Usage(message)) => {
            (Err(format!("{message}\n\n{USAGE}")), vec![("error".into(), object([("message", message.into())]))], 2)
        }
        Err(Failure::Problem(p)) => {
            let line = p.line.map_or(Json::Null, Json::from);
            let error = object([("message", p.message.as_str().into()), ("line", line)]);
            (Err(p.to_string()), vec![("error".into(), error)], 1)
        }
    };
    if json {
        fields.insert(0, ("version".into(), REPLY_VERSION.into()));
        println!("{}", rune_json::to_string_pretty(&Json::from(fields)).unwrap_or_default());
    } else {
        match text {
            Ok(text) => println!("{}", text.trim_end()),
            Err(text) => eprintln!("crosshair: {}", text.trim_end()),
        }
    }
    Some(ExitCode::from(code))
}

fn settings_path() -> Result<std::path::PathBuf, Failure> {
    config::path().ok_or_else(|| Problem { line: None, message: "this system names no config folder".into() }.into())
}

/// The config, its path, and the state the app keeps beside it.
fn open() -> Result<(std::path::PathBuf, Config, Prefs), Failure> {
    let (path, prefs) = (settings_path()?, Prefs::open(APP_ID));
    let config = config::open(&path, &prefs)?;
    Ok((path, config, prefs))
}

fn json(value: Option<&Value>) -> Json {
    match value {
        Some(Value::Bool(b)) => (*b).into(),
        Some(Value::Integer(n)) => (*n).into(),
        Some(Value::String(s)) => s.as_str().into(),
        _ => Json::Null,
    }
}

fn status() -> Result<Reply, Failure> {
    let (path, prefs, running) = (settings_path()?, Prefs::open(APP_ID), is_running());
    let config = config::open(&path, &prefs);
    let visible = running && prefs.get("visible").unwrap_or(true);
    // A running app keeps its last good settings while the file has a mistake.
    let profile = match &config {
        Ok(config) => Some(config.profiles[app::selected(&prefs, &config.profiles)].id.clone()),
        Err(_) => prefs.get("profile"),
    };
    let error = config.err().map(|p| p.to_string());
    let shown = profile.as_deref().unwrap_or("unknown");
    let mut text = format!(
        "Running:  {}\nVisible:  {}\nProfile:  {shown}\nConfig:   {}\nVersion:  {}",
        if running { "yes" } else { "no" },
        if visible { "yes" } else { "no" },
        path.display(),
        update::VERSION
    );
    if let Some(error) = &error {
        text += &format!("\nProblem:  {error}");
    }
    Ok(Reply::new(
        text,
        [
            ("app_version", update::VERSION.into()),
            ("running", running.into()),
            ("visible", visible.into()),
            ("profile", profile.map_or(Json::Null, Json::from)),
            ("config", path.display().to_string().into()),
            ("problem", error.map_or(Json::Null, Json::from)),
        ],
    ))
}

/// Every setting at or under `path`; an empty path is all of them.
fn list(path: &str) -> Result<Reply, Failure> {
    let (_, config, _) = open()?;
    let mut rows = config.list();
    rows.retain(|r| path.is_empty() || r.path == path || r.path.strip_prefix(path).is_some_and(|r| r.starts_with('.')));
    let shown = |v: Option<&Value>| match v {
        Some(Value::String(s)) => s.clone(),
        Some(v) => rune_toml::format_value(v),
        None => "-".into(),
    };
    let text = match &rows[..] {
        [] => return Err(Problem { line: None, message: format!("there is nothing called {path}") }.into()),
        [only] if only.path == path => shown(only.value.as_ref()),
        rows => {
            let width = rows.iter().map(|r| r.path.len()).max().unwrap_or_default();
            let line = |r: &config::Listed| {
                format!("{:width$}  {:10}  {} ({})\n", r.path, shown(r.value.as_ref()), r.about, r.kind)
            };
            rows.iter().map(line).collect()
        }
    };
    let row = |r: &config::Listed| {
        object([
            ("path", r.path.as_str().into()),
            ("value", json(r.value.as_ref())),
            ("kind", r.kind.name().into()),
            ("schema", Json::from(r.kind.schema())),
            ("about", r.about.into()),
        ])
    };
    Ok(Reply::new(text, [("settings", Json::from(rows.iter().map(row).collect::<Vec<_>>()))]))
}

fn changed(path: &Path, old: &Config, new: &Config) -> Result<Reply, Failure> {
    let changed = old != new;
    if changed {
        config::save(path, old, new)?;
        // A running app does this itself.
        if old.autostart != new.autostart && !is_running() {
            autostart::set(new.autostart).map_err(|message| Problem { line: None, message })?;
        }
    }
    Ok(Reply::new(if changed { "Saved." } else { "Nothing to change." }, [("changed", changed.into())]))
}

fn set(assignments: &[&str]) -> Result<Reply, Failure> {
    let (path, old, _) = open()?;
    let mut new = old.clone();
    for assignment in assignments {
        let (key, value) = assignment
            .split_once('=')
            .ok_or_else(|| Failure::Usage(format!("'{assignment}' isn't of the form PATH=VALUE")))?;
        new.assign(key.trim(), value.trim())?;
    }
    changed(&path, &old, &new)
}

/// Merges a config, or a part of one, into the settings.
fn apply(file: &str) -> Result<Reply, Failure> {
    let (path, old, _) = open()?;
    let text = if file == "-" { std::io::read_to_string(std::io::stdin()) } else { std::fs::read_to_string(file) };
    let text = text.map_err(|e| Problem { line: None, message: format!("can't read {file}: {e}") })?;
    changed(&path, &old, &old.merged(text.trim_start_matches('\u{feff}'))?)
}

fn programs() -> Reply {
    let found = desktop::open_programs();
    let width = found.iter().map(|p| p.name.len()).max().unwrap_or_default();
    let text = found.iter().map(|p| format!("{:width$}  {}\n", p.name, p.title)).collect::<String>();
    let row = |p: &desktop::Program| object([("program", p.name.as_str().into()), ("title", p.title.as_str().into())]);
    let text = if found.is_empty() { "No open programs found.".into() } else { text };
    Reply::new(text, [("programs", Json::from(found.iter().map(row).collect::<Vec<_>>()))])
}

fn remove(profile: &str) -> Result<Reply, Failure> {
    let (path, old, _) = open()?;
    let mut new = old.clone();
    new.remove(profile)?;
    changed(&path, &old, &new)
}

fn find<'a>(config: &'a Config, id: &str) -> Result<&'a crate::model::Profile, Failure> {
    let known = || config.profiles.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ");
    let missing = || Problem { line: None, message: format!("there is no profile {id}; known: {}", known()) };
    config.profile(id.strip_prefix("profiles.").unwrap_or(id)).ok_or_else(|| missing().into())
}

fn switch(id: &str) -> Result<Reply, Failure> {
    let (_, config, mut prefs) = open()?;
    let id = find(&config, id)?.id.clone();
    if is_running() {
        // This process only hands the command over.
        app::run(Some(Command::Use(id.clone())));
    } else {
        let saved = prefs.set("profile", &id);
        saved.map_err(|e| Problem { line: None, message: format!("can't save the choice: {e}") })?;
    }
    Ok(Reply::new(format!("Using {id}."), [("profile", id.as_str().into())]))
}

fn check(path: &Path) -> Result<Reply, Failure> {
    let missing = || Problem { line: None, message: format!("there is no file {}", path.display()) };
    let config = config::load(path)?.ok_or_else(missing)?;
    let count = config.profiles.len();
    Ok(Reply::new(format!("No mistakes. {count} profiles."), [("profiles", count.into())]))
}

fn render(file: &str, profile: Option<&str>) -> Result<Reply, Failure> {
    let (_, config, prefs) = open()?;
    let profile = match profile {
        Some(id) => find(&config, id)?,
        None => &config.profiles[app::selected(&prefs, &config.profiles)],
    };
    let c = &profile.crosshair;
    let scale = c.scale(DISPLAY);
    let [rx, ry] = reticle::reach(c, scale);
    let zoom = (256 / rx.max(ry)).clamp(1, 16);
    let ([width, height], pixels) = reticle::image(c, scale, zoom);
    let failed = |e: String| Problem { line: None, message: format!("can't write {file}: {e}") };
    let png = rune_codecs::png::encode_rgba8(width, height, &pixels).map_err(|e| failed(format!("{e:?}")))?;
    std::fs::write(file, png).map_err(|e| failed(e.to_string()))?;
    let text = format!("Drew {} into {file}, {zoom} times enlarged.", profile.id);
    Ok(Reply::new(text, [("file", file.into()), ("profile", profile.id.as_str().into()), ("zoom", zoom.into())]))
}

fn lock_file() -> Option<File> {
    let dir = AppDirs::new(APP_ID)?.state().to_owned();
    std::fs::create_dir_all(&dir).ok()?;
    File::create(dir.join("running.lock")).ok()
}

/// Marks the app as running until the returned file is dropped.
pub fn mark_running() -> Option<File> {
    let file = lock_file()?;
    // `is_running` in another process may hold it for a moment.
    let locked = (0..20).any(|_| {
        file.try_lock().is_ok() || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            false
        }
    });
    locked.then_some(file)
}

fn is_running() -> bool {
    lock_file().is_some_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}
