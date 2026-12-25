//! Where a program's icon is on Linux: named by a `.desktop` entry, or in Steam's cache.

use std::fs;
use std::path::{Path, PathBuf};

use super::Program;

/// What the installed `.desktop` entries say about one program.
struct Entry {
    path: PathBuf,
    /// Names it goes by, best one first, in lower case.
    names: [String; 3],
}

pub struct Icons {
    entries: Vec<Entry>,
    home: PathBuf,
}

fn entry(path: PathBuf) -> Option<Entry> {
    let text = fs::read_to_string(&path).ok()?;
    // The rest describes extra actions such as "New window".
    let main = text.split("\n[").next()?;
    let value = |key: &str| main.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(str::trim);
    value("Icon")?;
    let program = value("Exec").and_then(|exec| exec.split_whitespace().next()).unwrap_or_default().trim_matches('"');
    let names = [
        value("StartupWMClass").unwrap_or_default(),
        path.file_stem()?.to_str()?,
        Path::new(program).file_name().and_then(|name| name.to_str()).unwrap_or_default(),
    ]
    .map(str::to_lowercase);
    Some(Entry { path, names })
}

fn data_folders(home: &Path) -> Vec<PathBuf> {
    let set = |key: &str| std::env::var_os(key).filter(|value| !value.is_empty());
    let own = set("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
    let shared = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::iter::once(own).chain(std::env::split_paths(&shared)).collect()
}

impl Icons {
    pub fn new() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let files = data_folders(&home).into_iter().filter_map(|folder| fs::read_dir(folder.join("applications")).ok());
        let mut paths: Vec<PathBuf> = files.flatten().flatten().map(|file| file.path()).collect();
        paths.retain(|path| path.extension().is_some_and(|e| e == "desktop"));
        Self { entries: paths.into_iter().filter_map(entry).collect(), home }
    }

    /// The `.desktop` entry of the program with this name.
    pub fn named(&self, name: &str) -> Option<PathBuf> {
        let name = name.to_lowercase();
        let entry = (0..3).find_map(|i| self.entries.iter().find(|e| !name.is_empty() && e.names[i] == name))?;
        Some(entry.path.clone())
    }

    pub fn of(&self, program: &Program) -> Option<PathBuf> {
        let names = || std::iter::once(&program.name).chain(&program.alias);
        names().find_map(|name| self.steam(name)).or_else(|| names().find_map(|name| self.named(name)))
    }

    /// The small icon that Steam's library shows for a game. Proton calls its windows
    /// `steam_app_` and the game's number.
    fn steam(&self, class: &str) -> Option<PathBuf> {
        let number = class.strip_prefix("steam_app_").filter(|n| n.bytes().all(|b| b.is_ascii_digit()))?;
        let homes = [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"];
        homes.iter().find_map(|steam| {
            let folder = self.home.join(steam).join("appcache/librarycache").join(number);
            let mut files = fs::read_dir(folder).ok()?.flatten().map(|file| file.path());
            files.find(|path| {
                let name = path.file_name().and_then(|name| name.to_str()).and_then(|name| name.strip_suffix(".jpg"));
                name.is_some_and(|name| name.len() == 40 && name.bytes().all(|b| b.is_ascii_hexdigit()))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_find_their_icon() {
        let home = std::env::temp_dir().join(format!("crosshair-icons-{}", std::process::id()));
        let game = home.join(".local/share/Steam/appcache/librarycache/42");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("header.jpg"), "").unwrap();
        fs::write(game.join(format!("{}.jpg", "a1".repeat(20))), "").unwrap();
        let file = home.join("org.example.Editor.desktop");
        fs::write(&file, "[Desktop Entry]\nIcon=e\nExec=/opt/editor %F\n\n[Desktop Action x]\nExec=other\n").unwrap();
        let icons = Icons { entries: entry(file.clone()).into_iter().collect(), home: home.clone() };

        for name in ["org.example.editor", "Editor"] {
            assert_eq!(icons.named(name).as_ref(), Some(&file), "{name}");
        }
        assert!(icons.named("other").is_none() && icons.named("").is_none());
        let program =
            |alias: &str| Program { name: "Game.exe".into(), alias: Some(alias.into()), ..Default::default() };
        assert!(icons.of(&program("steam_app_42")).is_some_and(|path| path.starts_with(&game)));
        assert!(icons.of(&program("steam_app_43")).is_none() && icons.of(&program("steam_app_../42")).is_none());
        fs::remove_dir_all(home).unwrap();
    }
}
