---
name: crosshair
description: Change or inspect the Crosshair overlay from the command line - its colour, size, gap, dot, outline, position and profiles. Use when asked to make, tweak, switch, show or hide a crosshair.
---

# Crosshair

Crosshair draws a crosshair on top of games. The `crosshair` command changes everything the settings window can, whether
or not the app runs. A running app applies changes at once. If `crosshair` isn't on the PATH, ask where the program is.

## Look first

```sh
crosshair status --json   # running, visible, profile, path of the config file, mistakes in it
crosshair list --json     # every setting: path, value, allowed values, meaning
```

## Change

```sh
crosshair set profiles.dot.color=#FF0000 profiles.dot.dot=6   # all or none
crosshair set profiles.sniper.length=0 profiles.sniper.dot=2  # an unknown id adds a profile
crosshair use sniper
crosshair remove sniper
crosshair start | show | hide | toggle | next | quit
```

`start`, `show`, `hide`, `toggle` and `next` start the app if it isn't running. Start it in the background, because it keeps
running.

Look at the result before you report it:

```sh
crosshair render /tmp/crosshair.png sniper
```

The image is enlarged, on grey, and shows the size on a 2560x1440 display.

## Edit the file

For larger changes, edit the TOML file that `status` names, then run `crosshair check`. Comments survive changes made by
the app and by `set`. While the file has a mistake, the app keeps the last good settings and saves nothing.

## Good to know

- Lengths are in pixels. An even `thickness` and `dot` are exactly centred on an even-sized display.
- `resolution = "1280x960"` sizes a crosshair as in a game at that resolution. `stretch` and `filter` need it.
- With `--json`, every reply holds `version`, and `error.message` if it failed. Exit codes: 0 done, 1 failed, 2 wrong usage.
- In a Windows terminal, pipe the output to see it: `crosshair status | more`.
