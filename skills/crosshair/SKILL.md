---
name: crosshair
description: Change or inspect the Crosshair overlay from the command line - its colour, size, gap, dot, outline, position and profiles, and what it does in certain programs. Use when asked to make, tweak, switch, show or hide a crosshair, or to hide it while aiming.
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

## Settings for one program

They apply while that program is in front.

```sh
crosshair programs --json                       # the open programs; use "program" as the name
crosshair set apps.game.program=game.exe apps.game.crosshair=dot apps.game.while_aiming=hide
crosshair remove apps.game
```

A new app needs `program` in the same `set`. Every other setting starts without an effect: `crosshair` is `current`,
`while_aiming` is `nothing`, and the hotkeys are `global`. `only_in_apps=true` hides the crosshair everywhere else.
A profile that an app uses can't be removed.

## Edit the file

For larger changes, edit the TOML file that `status` names, then run `crosshair check`. Comments survive changes made by
the app and by `set`. While the file has a mistake, the app keeps the last good settings and saves nothing.

`crosshair apply FILE` merges a whole config or a part of one, and `-` reads what is piped in. Everything it doesn't
mention stays.

## Good to know

- Lengths are in pixels. An even `thickness` and `dot` are exactly centred on an even-sized display.
- `resolution = "1280x960"` sizes a crosshair as in a game at that resolution. `stretch` and `filter` need it.
- With `--json`, every reply holds `version`, and `error.message` if it failed. Exit codes: 0 done, 1 failed, 2 wrong usage.
- In a Windows terminal, pipe the output to see it: `crosshair status | more`.
