//! The settings window: a stage that shows the crosshair in a landscape, and its controls.

use std::ops::RangeInclusive;

use rune::{Color, Cx, El, ScrollSpec, Shape, TextStyle, Tx, canvas_with, col, el, row, text, text_input};
use rune_kit::{Button, ButtonVariant, Kit, PaletteSeed, SegmentedControl, ShortcutRecorder, Slider, Switch};

use crate::app::{HOTKEYS, Panel, Studio, Updates};
use crate::config::keys;
use crate::model::{self, Crosshair, FULL_HD, Filter, Resolution, STRETCHED};
use crate::reticle;
use crate::update::{CHANGELOG, DOWNLOAD_PAGE, Outcome, VERSION};

const TITLE: TextStyle = TextStyle::new(17.0, 650.0);
const HEADING: TextStyle = TextStyle::new(13.0, 650.0);
const BODY: TextStyle = TextStyle::new(13.0, 450.0);
const SMALL: TextStyle = TextStyle::new(12.0, 450.0);

const BACKGROUND: u32 = 0x101312;
const PANEL: u32 = 0x181C1A;
const INK: u32 = 0xE8ECE9;
const MUTED: u32 = 0x98A29C;
const NEUTRAL: u32 = 0x6F7D76;
const EDGE: u32 = 0x2A302D;

const SWATCHES: [(u32, &str); 8] = [
    (0x00FF00, "Green"),
    (0x00FFFF, "Cyan"),
    (0x00FF87, "Mint"),
    (0xFFFFFF, "White"),
    (0xFFFF00, "Yellow"),
    (0xFF3232, "Red"),
    (0xFF3DCB, "Pink"),
    (0x000000, "Black"),
];

/// A backdrop to judge contrast against: sky top and bottom, then hills from far to near.
struct Scene {
    name: &'static str,
    sky: [u32; 2],
    hills: [u32; 3],
}

const SCENES: [Scene; 3] = [
    Scene { name: "Forest", sky: [0x7FA6B8, 0xC9D3C4], hills: [0x7E9684, 0x4E6B4C, 0x2F4630] },
    Scene { name: "Snow", sky: [0xBFD0DE, 0xECF1F5], hills: [0xC5D2DD, 0xDFE7EE, 0xF7F9FB] },
    Scene { name: "Night", sky: [0x0A0F1C, 0x1B2740], hills: [0x141D30, 0x0E1524, 0x080C15] },
];

/// The crosshair's own colour is the only accent in the window. Near white it would hide the
/// light knobs of switches and sliders, and near black the dark panel would hide it.
fn accent(color: u32) -> Color {
    let [_, channels @ ..] = color.to_be_bytes();
    let unusable = channels.iter().all(|c| *c > 0xB0) || channels.iter().all(|c| *c < 0x50);
    Color::srgb(if unusable { NEUTRAL } else { color })
}

pub fn view(s: &Studio, _: &mut Cx<Studio>) -> El {
    let accent = accent(s.crosshair().color);
    let k = &Kit::from_palette(PaletteSeed { bg: Color::srgb(BACKGROUND), fg: Color::srgb(INK), accent });
    row()
        .key("window")
        .w_full()
        .h_full()
        .fill(Color::srgb(BACKGROUND))
        .child(
            col()
                .key("main")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .padding(20.0)
                .gap(16.0)
                .child(header(s, k))
                .child(stage(s, k))
                .child(profiles(s, k)),
        )
        .child(panel(s, k))
}

fn header(s: &Studio, k: &Kit) -> El {
    let hint = if s.hotkeys_refused {
        "To use hotkeys, bind 'crosshair toggle' in your desktop's settings".into()
    } else {
        let hints = s.hotkeys.iter().zip(["toggles", "switches profile"]);
        hints.filter_map(|(h, what)| Some(format!("{} {what}", keys(Some(h.as_ref()?))))).collect::<Vec<_>>().join(", ")
    };
    let state = if s.visible { "On screen" } else { "Hidden" };
    row()
        .key("header")
        .w_full()
        .center_y()
        .gap(12.0)
        .child(text("Crosshair").font(TITLE).color(Color::srgb(INK)))
        .child(el().grow(1.0))
        .child(text(hint).font(SMALL).color(Color::srgb(MUTED)))
        .child(
            Switch::new(s.visible)
                .key("visible")
                .label(state)
                .on_toggle(|s: &mut Studio| s.set_visible(!s.visible))
                .build(k),
        )
}

fn landscape(scene: &Scene, w: f32, h: f32) -> Shape {
    let mut shape = Shape::new();
    const BANDS: usize = 48;
    let horizon = h * 0.62;
    for i in 0..BANDS {
        let t = i as f32 / (BANDS - 1) as f32;
        let [top, bottom] = scene.sky.map(Color::srgb);
        let y = horizon * i as f32 / BANDS as f32;
        shape = shape.rect([0.0, y, w, horizon / BANDS as f32 + 1.0], top.mix(bottom, t));
    }
    for (i, color) in scene.hills.into_iter().enumerate() {
        let depth = i as f32;
        let base = h * (0.46 + 0.17 * depth);
        let mut ridge: Vec<[f32; 2]> = (0..=64)
            .map(|n| {
                let x = n as f32 / 64.0;
                let wave = (x * (5.0 + 2.0 * depth) + depth * 2.1).sin() + 0.45 * (x * 13.0 + depth).sin();
                [x * w, base - wave * h * (0.055 - 0.01 * depth)]
            })
            .collect();
        ridge.extend([[w, h], [0.0, h]]);
        shape = shape.fill(ridge, Color::srgb(color));
    }
    shape
}

/// The crosshair at its real size, and enlarged in the lens so single pixels can be judged.
fn stage(s: &Studio, k: &Kit) -> El {
    const LENS: f32 = 168.0;
    let (c, scene) = (*s.crosshair(), &SCENES[s.scene]);
    let opacity = c.opacity as f32 / 100.0;
    let pixels = s.scale(&c);
    let [rx, ry] = reticle::reach(&c, pixels);
    let zoom = (LENS * 0.44 / rx.max(ry) as f32).floor().clamp(1.0, 10.0);
    let names = SCENES.map(|scene| scene.name);
    let lens = el()
        .key("lens")
        .size(LENS, LENS)
        .radius(LENS / 2.0)
        .clip_rounded(LENS / 2.0)
        .fill(Color::srgb(scene.hills[0]))
        .border(2.0, Color::srgb(INK))
        .child(
            canvas_with(move |[w, h], _| reticle::draw(Shape::new(), &c, pixels, [w / 2.0, h / 2.0], zoom))
                .size(LENS, LENS)
                .opacity(opacity),
        );
    el().key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .child(canvas_with(move |[w, h], _| landscape(scene, w, h)).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
        .child(
            canvas_with(move |[w, h], scale| {
                let snap = |v: f32| (v / 2.0 * scale).round() / scale;
                reticle::draw(Shape::new(), &c, pixels, [snap(w), snap(h)], 1.0 / scale)
            })
            .label("Crosshair at its real size")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .opacity(opacity),
        )
        .child(lens.pin(None, Some(16.0), Some(16.0), None))
        .child(
            el().pin(Some(16.0), None, None, Some(16.0)).radius(8.0).fill(Color::srgb(BACKGROUND)).child(
                SegmentedControl::new(&names, Some(s.scene))
                    .key("scene")
                    .label("Backdrop")
                    .fit()
                    .on_pick(|s: &mut Studio, i, _: &mut Tx| s.scene = i)
                    .build(k),
            ),
        )
}

fn profiles(s: &Studio, k: &Kit) -> El {
    let tiles = s.profiles.iter().enumerate().map(|(i, p)| {
        let (c, on) = (p.crosshair, i == s.selected);
        let pixels = s.scale(&c);
        let [rx, ry] = reticle::reach(&c, pixels);
        let zoom = (24.0 / rx.max(ry) as f32).min(2.0);
        col()
            .key(format!("profile-{i}"))
            .role("radio")
            .label(p.name.clone())
            .checked(on)
            .focusable(true)
            .w(92.0)
            .center_y()
            .gap(4.0)
            .py(8.0)
            .px(6.0)
            .radius(10.0)
            .fill(Color::srgb(PANEL))
            .hover(Color::srgb(INK).alpha(0.05))
            .border(if on { 2.0 } else { 1.0 }, if on { Color::srgb(INK) } else { Color::srgb(EDGE) })
            .on_press(move |s: &mut Studio| s.select(i))
            .child(
                canvas_with(move |[w, h], _| reticle::draw(Shape::new(), &c, pixels, [w / 2.0, h / 2.0], zoom))
                    .size(52.0, 52.0),
            )
            .child(
                text(p.name.clone())
                    .font(SMALL)
                    .color(if on { Color::srgb(INK) } else { Color::srgb(MUTED) })
                    .max_w(80.0)
                    .truncate(),
            )
    });
    let action = |label: &str| Button::new(label).variant(ButtonVariant::Neutral);
    col()
        .key("profiles")
        .w_full()
        .gap(12.0)
        .child(
            row().key("tiles").w_full().flex_wrap().gap(8.0).max_h(212.0).scroll(ScrollSpec::default()).children(tiles),
        )
        .child(
            row()
                .key("actions")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(action("Duplicate").on_press(|s: &mut Studio| s.duplicate()).build(k))
                .child(action("Delete").disabled(s.profiles.len() < 2).on_press(|s: &mut Studio| s.delete()).build(k))
                .child(
                    action("Copy code")
                        .on_press(|s: &mut Studio, tx: &mut Tx| {
                            tx.copy(s.crosshair().code());
                            s.notice = Some("Code copied.");
                        })
                        .build(k),
                )
                .child(
                    action("Paste code")
                        .on_press(|_: &mut Studio, tx: &mut Tx| {
                            tx.read_clipboard(|s: &mut Studio, content, _| {
                                s.import(content.text());
                            });
                        })
                        .build(k),
                )
                .child(text(s.notice.unwrap_or_default()).role("status").font(SMALL).color(Color::srgb(MUTED))),
        )
}

/// A labelled slider over whole numbers.
fn slider(
    k: &Kit,
    key: &'static str,
    label: &'static str,
    value: i32,
    range: RangeInclusive<i32>,
    unit: &str,
    set: fn(&mut Crosshair, i32),
) -> El {
    let shown = format!("{value}{unit}");
    row()
        .key(format!("{key}-row"))
        .w_full()
        .center_y()
        .gap(10.0)
        .child(text(label).font(BODY).color(Color::srgb(INK)).w(76.0))
        .child(
            el().grow(1.0).min_w(0.0).child(
                Slider::new(key, value as f32)
                    .range(*range.start() as f32..=*range.end() as f32)
                    .step(1.0)
                    .label(label)
                    .hide_label()
                    .value_text(shown.clone())
                    .fill()
                    .on_change(move |s: &mut Studio, v, done| s.edit(done, |c| set(c, v.round() as i32)))
                    .build(k),
            ),
        )
        .child(row().w(48.0).justify_end().child(text(shown).font(BODY).color(Color::srgb(MUTED))))
}

/// A label with its switch at the far end.
fn toggle_row(label: &'static str, switch: Switch, k: &Kit) -> El {
    row()
        .key(label)
        .w_full()
        .center_y()
        .child(text(label).font(BODY).color(Color::srgb(INK)))
        .child(el().grow(1.0))
        .child(switch.label(label).hide_label().build(k))
}

fn switch(k: &Kit, key: &'static str, label: &'static str, on: bool, flip: fn(&mut Crosshair)) -> El {
    toggle_row(label, Switch::new(on).key(key).on_toggle(move |s: &mut Studio| s.edit(true, flip)), k)
}

fn section(title: &'static str, rows: impl IntoIterator<Item = El>) -> El {
    col().key(title).w_full().gap(10.0).child(text(title).font(HEADING).color(Color::srgb(INK))).children(rows)
}

/// Lets a crosshair look the way it does in a game that runs at a lower resolution.
fn resolution(c: &Crosshair, k: &Kit) -> El {
    let picked = match c.resolution {
        None => Some(0),
        Some(r) if (r.width, r.height) == (FULL_HD.width, FULL_HD.height) => Some(1),
        Some(r) if (r.width, r.height) == (STRETCHED.width, STRETCHED.height) => Some(2),
        Some(_) => None,
    };
    let pick = SegmentedControl::new(&["Native", "1920×1080", "1280×960"], picked)
        .key("resolution")
        .label("Game resolution")
        .fit()
        .on_pick(|s: &mut Studio, i, _: &mut Tx| {
            // Another size keeps the chosen scaling.
            s.edit(true, |c| {
                let size = [None, Some(FULL_HD), Some(STRETCHED)][i];
                c.resolution =
                    size.map(|r| Resolution { width: r.width, height: r.height, ..c.resolution.unwrap_or(r) });
            });
        })
        .build(k);
    // Only 4:3 has a shape to stretch on the displays people play on.
    let stretch = c.resolution.filter(|r| r.width * 9 != r.height * 16).map(|r| {
        switch(k, "stretch", "Stretched to fill the screen", r.stretch, |c| {
            if let Some(r) = &mut c.resolution {
                r.stretch = !r.stretch;
            }
        })
    });
    let filter = c.resolution.map(|r| {
        SegmentedControl::new(&["Sharp", "Pixelated", "Soft"], Filter::ALL.iter().position(|f| *f == r.filter))
            .key("filter")
            .label("Scaling")
            .fit()
            .on_pick(|s: &mut Studio, i, _: &mut Tx| {
                s.edit(true, |c| {
                    if let Some(r) = &mut c.resolution {
                        r.filter = Filter::ALL[i];
                    }
                });
            })
            .build(k)
    });
    section("Sized as in", [Some(pick), filter, stretch].into_iter().flatten())
}
fn updates(s: &Studio, k: &Kit) -> El {
    let status = match &s.updates {
        Updates::Unsupported => "Built from source, so it doesn't update itself.".into(),
        Updates::Idle => String::new(),
        Updates::Checking => "Checking for updates…".into(),
        Updates::Failed => "The update didn't work. Try again later.".into(),
        Updates::Found(Outcome::Current) => "Up to date.".into(),
        Updates::Found(Outcome::Installed(v)) => format!("Version {v} is ready and starts next time."),
        Updates::Found(Outcome::Available(v)) => format!("Version {v} is out."),
    };
    let button = |label: &str| Button::new(label).variant(ButtonVariant::Neutral);
    let action = match &s.updates {
        Updates::Unsupported => None,
        Updates::Found(Outcome::Installed(_)) => {
            Some(button("Restart now").on_press(|s: &mut Studio| s.restart(false)).build(k))
        }
        Updates::Found(Outcome::Available(_)) => Some(
            button("Open download page")
                .on_press(|s: &mut Studio, tx: &mut Tx| {
                    if tx.open_url(DOWNLOAD_PAGE).is_err() {
                        s.notice = Some("Couldn't open the download page.");
                    }
                })
                .build(k),
        ),
        state => Some(
            button("Check now")
                .disabled(*state == Updates::Checking)
                .on_press(|s: &mut Studio| s.check_for_updates())
                .build(k),
        ),
    };
    let auto = s.auto_update();
    let toggle = (s.updates != Updates::Unsupported).then(|| {
        toggle_row(
            "Update automatically",
            Switch::new(auto).key("auto-update").on_toggle(move |s: &mut Studio| s.set_auto_update(!auto)),
            k,
        )
    });
    let status =
        (!status.is_empty()).then(|| text(status).role("status").font(SMALL).color(Color::srgb(MUTED)).w_full());
    let version = text(format!("Version {VERSION}")).font(BODY).color(Color::srgb(INK));
    section("Updates", [Some(version), status, toggle, action].into_iter().flatten())
}
fn swatches(c: &Crosshair) -> El {
    row().key("swatches").w_full().gap(8.0).children(SWATCHES.map(|(value, name)| {
        let on = c.color == value;
        el().key(name)
            .role("radio")
            .label(name)
            .checked(on)
            .focusable(true)
            .size(28.0, 28.0)
            .radius(14.0)
            .fill(Color::srgb(value))
            .border(if on { 3.0 } else { 1.0 }, if on { Color::srgb(INK) } else { Color::srgb(EDGE) })
            .focus_ring(2.0, 2.0, Color::srgb(INK))
            .on_press(move |s: &mut Studio| s.edit(true, |c| c.color = value))
    }))
}

/// Settings of the selected profile.
fn crosshair_settings(s: &Studio, k: &Kit) -> Vec<El> {
    let c = s.crosshair();
    let channel = |shift: u32| ((c.color >> shift) & 0xFF) as i32;
    vec![
        section(
            "Name",
            [el()
                .key("name-field")
                .w_full()
                .h(34.0)
                .px(10.0)
                .center_y()
                .radius(8.0)
                .fill(Color::srgb(BACKGROUND))
                .border(1.0, Color::srgb(EDGE))
                .focus_within_ring(2.0, 0.0, Color::srgb(MUTED))
                .child(
                    text_input(&s.name, BODY)
                        .key("name")
                        .label("Profile name")
                        .color(Color::srgb(INK))
                        .on_edit(|s: &mut Studio| &mut s.name),
                )],
        ),
        resolution(c, k),
        section(
            "Colour",
            [
                swatches(c),
                slider(k, "red", "Red", channel(16), 0..=255, "", |c, v| {
                    c.color = c.color & 0x00_FFFF | (v as u32) << 16
                }),
                slider(k, "green", "Green", channel(8), 0..=255, "", |c, v| {
                    c.color = c.color & 0xFF_00FF | (v as u32) << 8
                }),
                slider(k, "blue", "Blue", channel(0), 0..=255, "", |c, v| c.color = c.color & 0xFF_FF00 | v as u32),
                slider(k, "opacity", "Opacity", c.opacity, model::OPACITY, "%", |c, v| c.opacity = v),
                slider(k, "outline", "Outline", c.outline, model::OUTLINE, " px", |c, v| c.outline = v),
            ],
        ),
        section(
            "Lines",
            [
                slider(k, "length", "Length", c.length, model::LENGTH, " px", |c, v| c.length = v),
                slider(k, "gap", "Gap", c.gap, model::GAP, " px", |c, v| c.gap = v),
                slider(k, "thickness", "Thickness", c.thickness, model::THICKNESS, " px", |c, v| c.thickness = v),
            ],
        ),
        section(
            "Dot",
            [
                slider(k, "dot", "Size", c.dot, model::DOT, " px", |c, v| c.dot = v),
                switch(k, "round-dot", "Round", c.round_dot, |c| c.round_dot = !c.round_dot),
            ],
        ),
        section(
            "Position",
            [
                slider(k, "dx", "Right", c.dx, model::OFFSET, " px", |c, v| c.dx = v),
                slider(k, "dy", "Down", c.dy, model::OFFSET, " px", |c, v| c.dy = v),
            ],
        ),
    ]
}

/// Small text that may take several lines.
fn note(shown: impl Into<String>, color: u32) -> El {
    text(shown.into()).font(SMALL).color(Color::srgb(color)).w_full().wrap_anywhere()
}

fn hotkeys(s: &Studio, k: &Kit) -> El {
    if s.hotkeys_refused {
        let help = "Your desktop doesn't let apps set hotkeys. Bind these commands to keys in its settings: \
                    crosshair toggle, crosshair next";
        return section("Hotkeys", [note(help, MUTED)]);
    }
    let rows = HOTKEYS.iter().enumerate().map(|(i, hotkey)| {
        let recorder = ShortcutRecorder::new(hotkey.about, &s.recorders[i], move |s: &mut Studio| &mut s.recorders[i])
            .label(hotkey.about)
            .width(292.0)
            .on_change(move |s: &mut Studio, keys, _| s.set_hotkey(i, keys))
            .build(k);
        let error = s.hotkey_errors[i].as_ref().map(|error| note(error.as_str(), INK).role("alert"));
        let label = text(hotkey.about).font(BODY).color(Color::srgb(INK));
        col().key(format!("hotkey-{i}")).w_full().gap(6.0).child(label).child(recorder).children(error)
    });
    let wait = s.hotkeys_wait.then(|| note("The new hotkeys work from the next start on.", MUTED).role("status"));
    section("Hotkeys", rows.chain(wait))
}

fn startup(s: &Studio, k: &Kit) -> El {
    let on = s.autostart;
    let switch = Switch::new(on).key("autostart").on_toggle(move |s: &mut Studio| s.set_autostart(!on));
    let error = s.autostart_error.as_ref().map(|error| note(error.as_str(), INK).role("alert"));
    section("Startup", [toggle_row("Start when I log in", switch, k)].into_iter().chain(error))
}

fn whats_new() -> El {
    let lines = CHANGELOG.lines().filter(|line| !line.is_empty()).map(|line| match line.strip_prefix("### ") {
        Some(title) => text(title).font(BODY).color(Color::srgb(INK)),
        None => note(line.replacen("- ", "• ", 1).replace('`', ""), MUTED),
    });
    section("What's new", lines)
}

/// Where the settings are, and what is wrong with them.
fn config_file(s: &Studio) -> Option<El> {
    let path = note(s.config_path()?.display().to_string(), MUTED);
    let error = s.config_error.as_ref().map(|error| note(format!("Mistake in the file, {error}"), INK).role("alert"));
    Some(section("Config file", [Some(path), error].into_iter().flatten()))
}

/// Settings that apply whichever profile is selected.
fn app_settings(s: &Studio, k: &Kit) -> Vec<El> {
    let mut sections = Vec::new();
    if s.displays.len() > 1 {
        let names: Vec<String> = s.displays.iter().map(|d| d.name.clone().unwrap_or_default()).collect();
        let current = s.displays.iter().position(|d| match &s.display {
            Some(name) => d.name.as_ref() == Some(name),
            None => d.primary,
        });
        let pick = SegmentedControl::new(&names, current)
            .key("display")
            .label("Display")
            .fit()
            .on_pick(|s: &mut Studio, i, _: &mut Tx| s.set_display(s.displays[i].name.clone()))
            .build(k);
        sections.push(section("Display", [pick]));
    }
    sections.push(hotkeys(s, k));
    sections.push(startup(s, k));
    sections.push(updates(s, k));
    sections.extend(config_file(s));
    sections.push(whats_new());
    sections
}

fn panel(s: &Studio, k: &Kit) -> El {
    let tabs = SegmentedControl::new(&["Crosshair", "App"], Some(s.panel as usize))
        .key("panel")
        .label("Settings")
        .fit()
        .on_pick(|s: &mut Studio, i, _: &mut Tx| s.panel = [Panel::Crosshair, Panel::App][i])
        .build(k);
    let sections = match s.panel {
        Panel::Crosshair => crosshair_settings(s, k),
        Panel::App => app_settings(s, k),
    };
    col()
        .key("controls")
        .w(332.0)
        .h_full()
        .fill(Color::srgb(PANEL))
        .padding(20.0)
        .gap(24.0)
        .scroll(ScrollSpec::default())
        .child(tabs)
        .children(sections)
}
