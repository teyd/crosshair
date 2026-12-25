<p align="center">
  <img src="assets/crosshair.png" alt="" width="112">
</p>

<p align="center">
  <img src="docs/screenshots/settings.png" alt="The Crosshair settings window with a white cross in front of a landscape" width="820">
</p>

<p align="center">
  <a href="https://github.com/teyd/crosshair/releases/latest"><img src="https://img.shields.io/github/v/release/teyd/crosshair?label=release" alt="Latest release"></a>
  <a href="https://github.com/teyd/crosshair/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/teyd/crosshair/ci.yml?branch=main&label=CI" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

# Crosshair

> Your crosshair, on top of any borderless game. Free and open source for Linux, Windows, and macOS.

- **Pixel-exact.** Set the length, gap, thickness, dot, outline, colour, and opacity. A lens shows every pixel.
- **The 4:3 crosshair on a 1440p display.** Size it as in 1280×960 or 1920×1080, with sharp, pixelated, or soft edges.
- **Out of the way.** Clicks go through it, it never takes focus, and its window is only as large as the crosshair.
- **Profiles.** Switch with a hotkey. Share a crosshair as a short text code.
- **Its own settings in every game.** Another crosshair, other hotkeys, or hidden while you aim.
- **Made for config files and agents.** Every setting is in one TOML file and on the command line.
- **Signed updates.** A new version installs in the background and never interrupts you.

Crosshair doesn't inject code, hook the renderer, or read another program's memory.

## Install

Download the file for your system from the [latest release](https://github.com/teyd/crosshair/releases/latest).

| System              | File                            | Before the first start                      |
| ------------------- | ------------------------------- | ------------------------------------------- |
| Windows x64         | `crosshair-windows-x64.exe`     | Confirm the SmartScreen warning.            |
| Linux x64           | `crosshair-linux-x64`           | Run `chmod +x crosshair-linux-x64`.         |
| macOS Apple silicon | `crosshair-macos-arm64.app.zip` | Allow the app under **Privacy & Security**. |

Windows and macOS show a warning because the files carry no paid developer certificate.

## Screenshots

| Dot                                              | Apps                                                                                   | Settings                                                                   |
| ------------------------------------------------ | -------------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| ![A cyan dot at night](docs/screenshots/dot.png) | ![A program with its own crosshair that hides while aiming](docs/screenshots/apps.png) | ![Hotkeys, startup, updates and the config file](docs/screenshots/app.png) |

## Apps

Give a program its own settings under **Apps**. They apply while it is in front:

- its own crosshair, or none
- its own hotkeys
- hide the crosshair while you aim, or show it only then, with the mouse button you choose, held or pressed again

You can also show the crosshair only in these programs. Nothing changes in a program until you choose it.

```toml
only_in_apps = false

[apps.game]
name = "Game"
program = "game.exe" # `crosshair programs` lists the open ones
crosshair = "dot" # the id of a profile, "current", or "none"
while_aiming = "hide" # "nothing", "hide", or "show"
aim_button = "right" # "right", "middle", "back", or "forward"
aim_mode = "hold" # "hold" or "toggle"
toggle_hotkey = "global" # keys, "global", or "none"
next_hotkey = "global"
```

Crosshair only asks the system which program is in front and whether the button is held.

## Config file

Every setting is in one TOML file, which the settings window edits too. Crosshair applies your changes as soon as you
save the file, and it keeps your comments.

```toml
autostart = true
auto_update = true
toggle_hotkey = "Ctrl+Shift+X"
next_hotkey = "none"
display = "primary"

[profiles.night]
name = "Night"
color = "#00FFFF"
length = 6
gap = 2 # just enough for the dot
dot = 2
resolution = "1280x960"
filter = "pixelated"
```

Settings you leave out keep their default. If the file has a mistake, Crosshair names the line and keeps the last good
settings.

To take your settings elsewhere, copy the file, or use **Copy config** and **Paste config** under **Settings**. You can
paste a part of a config too, such as one app or one profile. Everything it doesn't mention stays. `crosshair apply FILE`
does the same.

| System  | Path                                                  |
| ------- | ----------------------------------------------------- |
| Linux   | `~/.config/crosshair/config.toml`                     |
| Windows | `%APPDATA%\crosshair\config.toml`                     |
| macOS   | `~/Library/Application Support/crosshair/config.toml` |

The file names its [JSON schema](docs/config.schema.json), so editors that support it complete and check the settings.

## Commands

Run `crosshair` to open the settings window.

| Command            | Hotkey         | Effect                                               |
| ------------------ | -------------- | ---------------------------------------------------- |
| `crosshair toggle` | `Ctrl+Shift+X` | Shows or hides the crosshair.                        |
| `crosshair next`   | `Ctrl+Shift+C` | Switches to the next profile.                        |
| `crosshair start`  |                | Runs in the background, without the settings window. |
| `crosshair show`   |                | Shows the crosshair without the settings window.     |
| `crosshair hide`   |                | Hides the crosshair.                                 |
| `crosshair quit`   |                | Quits the app.                                       |

You can choose other hotkeys under **Settings**. The crosshair stays on screen when you close the settings window. To quit, use the tray icon or `crosshair quit`.

These commands change the settings, whether or not the app runs:

```sh
crosshair list                                  # every setting, its value, and what it takes
crosshair set profiles.night.color=#FF0000      # a new id adds a profile or an app
crosshair use night
crosshair programs                              # the open programs, by the names that apps use
crosshair apply part.toml                       # takes over a config or a part of one
crosshair check                                 # finds mistakes in the config file
crosshair render night.png night                # draws a profile into an enlarged image
```

`crosshair help` lists them all. In a Windows terminal, pipe the output to see it: `crosshair list | more`.

## AI agents

Agents can do everything the settings window can. Every settings command takes `--json` and ends with a stable exit
code, and `render` lets an agent look at its work. `crosshair skill` prints instructions for agents, which you can save
as a skill:

```sh
mkdir -p ~/.agents/skills/crosshair
crosshair skill > ~/.agents/skills/crosshair/SKILL.md
```

## Updates

Crosshair asks GitHub for a new version 10 seconds after the start and then every six hours.
It checks the signature before it replaces its own file. The new version runs from the next start on.

To turn updates off, open **Settings** and switch off **Update automatically**.

[docs/releases](docs/releases) lists what changed in each version.

## What doesn't work

- **Exclusive fullscreen.** The crosshair can't appear above it. Use borderless or windowed mode.
- **Some things on Wayland.** Hyprland with a Lua config does everything. Other desktops may refuse hotkeys, so bind `crosshair toggle` in
  their settings. They only tell Crosshair about programs that run through XWayland, as most games do, and they don't
  let a program have its own hotkeys.
- **Dynamic crosshairs.** The crosshair doesn't react when you move or shoot.
- **ARM on Linux and Windows, and Intel Macs.** There are no builds for them.
- **Anti-cheat software.** We can't promise that it accepts an overlay. Check the rules first.

## Contributing

Crosshair is written in Rust with [Rune](https://github.com/anomalyco/rune).
[CONTRIBUTING.md](CONTRIBUTING.md) explains how to build it and publish a release.

## License

[MIT](LICENSE)
