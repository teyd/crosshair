//! The settings window: a stage that shows the crosshair in a landscape, and its controls.

use std::ops::RangeInclusive;

use rune::{
    Color, Cx, El, ScrollSpec, Shape, SurfaceFit, TextEdit, TextStyle, Tx, canvas_with, col, el, row, text, text_input,
};
use rune_kit::{Button, ButtonVariant, Kit, PaletteSeed, SegmentedControl, ShortcutRecorder, Slider, Switch};

use crate::app::{HOTKEYS, HotkeysFrom, Panel, Studio, Updates, hotkeys_from};
use crate::apps::{Aiming, Pick};
use crate::config::keys;
use crate::desktop::{Button as MouseButton, Program};
use crate::model::{self, Crosshair, FULL_HD, Filter, Resolution, STRETCHED};
use crate::reticle;
use crate::update::{CHANGELOG, DOWNLOAD_PAGE, Outcome, VERSION};

const TITLE: TextStyle = TextStyle::new(17.0, 650.0);
const HEADING: TextStyle = TextStyle::new(13.0, 650.0);
const BODY: TextStyle = TextStyle::new(13.0, 450.0);
const SMALL: TextStyle = TextStyle::new(12.0, 450.0);

/// Size of a program's icon.
pub const ICON: f32 = 28.0;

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
    let state = match (s.visible, s.only_in_apps) {
        (false, _) => "Hidden",
        (true, true) => "On in your apps",
        (true, false) => "On screen",
    };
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

/// A small drawing of a crosshair, or an empty space.
fn preview(s: &Studio, crosshair: Option<Crosshair>, size: f32) -> El {
    let Some(c) = crosshair else { return el().size(size, size) };
    let pixels = s.scale(&c);
    let [rx, ry] = reticle::reach(&c, pixels);
    let zoom = (size * 0.46 / rx.max(ry) as f32).min(2.0);
    canvas_with(move |[w, h], _| reticle::draw(Shape::new(), &c, pixels, [w / 2.0, h / 2.0], zoom)).size(size, size)
}

/// One crosshair to choose among others.
fn tile(s: &Studio, key: String, name: &str, crosshair: Option<Crosshair>, on: bool, width: f32) -> El {
    col()
        .key(key)
        .role("radio")
        .label(name)
        .checked(on)
        .focusable(true)
        .w(width)
        .center_y()
        .gap(4.0)
        .py(8.0)
        .px(4.0)
        .radius(10.0)
        .fill(Color::srgb(PANEL))
        .hover(Color::srgb(INK).alpha(0.05))
        .border(if on { 2.0 } else { 1.0 }, if on { Color::srgb(INK) } else { Color::srgb(EDGE) })
        .child(preview(s, crosshair, width - 40.0 + 12.0 * f32::from(u8::from(width < 80.0))))
        .child(
            text(name.to_owned())
                .font(SMALL)
                .color(if on { Color::srgb(INK) } else { Color::srgb(MUTED) })
                .max_w(width - 8.0)
                .truncate(),
        )
}

fn profiles(s: &Studio, k: &Kit) -> El {
    let tiles = s.profiles.iter().enumerate().map(|(i, p)| {
        tile(s, format!("profile-{i}"), &p.name, Some(p.crosshair), i == s.selected, 92.0)
            .on_press(move |s: &mut Studio| s.select(i))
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
                            s.notice = Some("Code copied.".into());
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
                .child({
                    let notice = s.notice.clone().unwrap_or_default();
                    text(notice).role("status").font(SMALL).color(Color::srgb(MUTED)).min_w(0.0).truncate()
                })
                .children(s.can_undo().then(|| action("Undo").on_press(|s: &mut Studio| s.undo()).build(k))),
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
                        s.notice = Some("Couldn't open the download page.".into());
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
    let action = action.map(|action| row().key("update-action").child(action));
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

/// A text field without its frame.
fn input(edit: &TextEdit, label: &'static str, field: fn(&mut Studio) -> &mut TextEdit) -> El {
    text_input(edit, BODY).key(label).label(label).color(Color::srgb(INK)).w_full().single_line().on_edit(field)
}

fn framed(input: El) -> El {
    el().w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .fill(Color::srgb(BACKGROUND))
        .border(1.0, Color::srgb(EDGE))
        .focus_within_ring(2.0, 0.0, Color::srgb(MUTED))
        .child(input)
}

/// Settings of the selected profile.
fn crosshair_settings(s: &Studio, k: &Kit) -> Vec<El> {
    let c = s.crosshair();
    let channel = |shift: u32| ((c.color >> shift) & 0xFF) as i32;
    vec![
        section("Name", [framed(input(&s.name, "Profile name", |s: &mut Studio| &mut s.name))]),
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
            .width(312.0)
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
        None => note(line.replacen("- ", "• ", 1).replace(['`', '*'], ""), MUTED),
    });
    section("What's new", lines)
}

/// Where the settings are, what is wrong with them, and a way to take them elsewhere.
fn config_file(s: &Studio, k: &Kit) -> El {
    let path = s.config_path().map(|path| note(path.display().to_string(), MUTED));
    let error = s.config_error.as_ref().map(|error| note(format!("Mistake in the file, {error}"), INK).role("alert"));
    let button = |label: &str| Button::new(label).variant(ButtonVariant::Neutral);
    let actions = row()
        .key("config-actions")
        .gap(8.0)
        .child(
            button("Copy config")
                .on_press(|s: &mut Studio, tx: &mut Tx| {
                    tx.copy(s.config_text());
                    s.notice = Some("Config copied.".into());
                })
                .build(k),
        )
        .child(
            button("Paste config")
                .on_press(|_: &mut Studio, tx: &mut Tx| {
                    tx.read_clipboard(|s: &mut Studio, content, _| s.paste_config(content.text()));
                })
                .build(k),
        );
    let help = "Pasting takes a whole config or a part of one, and keeps everything it doesn't mention.";
    let help = note(s.notice.as_deref().unwrap_or(help), MUTED);
    section("Config file", [path, error, Some(actions), Some(help)].into_iter().flatten())
}

/// A row of choices with a small heading.
fn choice(
    k: &Kit,
    label: &'static str,
    names: &[&str],
    picked: usize,
    pick: impl Fn(&mut Studio, usize) + Clone + 'static,
) -> El {
    let control = SegmentedControl::new(names, Some(picked))
        .key(label)
        .label(label)
        .fit()
        .on_pick(move |s: &mut Studio, i, _: &mut Tx| pick(s, i))
        .build(k);
    labelled(label, control)
}

fn labelled(label: &'static str, control: El) -> El {
    col()
        .key(format!("{label}-row"))
        .w_full()
        .gap(6.0)
        .child(text(label).font(SMALL).color(Color::srgb(MUTED)))
        .child(control)
}

/// The settings of the program at `index`.
fn app_details(s: &Studio, k: &Kit, index: usize) -> Vec<El> {
    let rule = &s.apps[index];
    let small = |key: String, name: &str, crosshair: Option<Crosshair>, pick: Pick| {
        let on = rule.crosshair == pick;
        tile(s, key, name, crosshair, on, 62.0)
            .on_press(move |s: &mut Studio| s.edit_app(index, |rule| rule.crosshair = pick.clone()))
    };
    let tiles = [
        small("pick-current".into(), "As usual", Some(*s.crosshair()), Pick::Current),
        small("pick-none".into(), "None", None, Pick::None),
    ];
    let profiles = s
        .profiles
        .iter()
        .map(|p| small(format!("pick-profile-{}", p.id), &p.name, Some(p.crosshair), Pick::Profile(p.id.clone())));
    let picker = row().key("crosshair-picker").w_full().flex_wrap().gap(6.0).children(tiles).children(profiles);
    let mut rows = vec![
        labelled("Crosshair", picker),
        choice(k, "While aiming", &["No change", "Hide", "Only then"], rule.aiming as usize, move |s, i| {
            s.edit_app(index, |rule| rule.aiming = Aiming::ALL[i]);
        }),
    ];
    if rule.aiming != Aiming::Nothing {
        rows.push(choice(k, "Aim with", &["Right", "Middle", "M4", "M5"], rule.button as usize, move |s, i| {
            s.edit_app(index, |rule| rule.button = MouseButton::ALL[i]);
        }));
        rows.push(choice(k, "Aiming lasts", &["While held", "Until next press"], rule.toggle.into(), move |s, i| {
            s.edit_app(index, |rule| rule.toggle = i == 1);
        }));
    }
    if s.hotkeys_refused || hotkeys_from() == HotkeysFrom::Desktop {
        rows.push(note("Your desktop assigns hotkeys itself, so they are the same in every program.", MUTED));
    } else {
        let own = rule.hotkeys.iter().any(Option::is_some);
        let switch =
            Switch::new(own).key("own-hotkeys").on_toggle(move |s: &mut Studio| s.set_own_hotkeys(index, !own));
        rows.push(toggle_row("Own hotkeys", switch, k));
        rows.extend(HOTKEYS.iter().enumerate().filter(|_| own).map(|(i, hotkey)| {
            let recorder =
                ShortcutRecorder::new(format!("app-{}", hotkey.about), &s.app_recorders[i], move |s: &mut Studio| {
                    &mut s.app_recorders[i]
                })
                .label(hotkey.about)
                .width(288.0)
                .on_change(move |s: &mut Studio, keys, _| s.set_app_hotkey(index, i, keys))
                .build(k);
            labelled(hotkey.about, recorder)
        }));
    }
    let remove = Button::new("Remove").variant(ButtonVariant::Neutral);
    rows.push(row().key("remove").child(remove.on_press(move |s: &mut Studio| s.remove_app(index)).build(k)));
    rows
}

/// The icon of a program, or the first letter of its name.
fn icon(s: &Studio, program: &str, name: &str) -> El {
    let tile = el().key("icon").size(ICON, ICON).radius(6.0);
    match s.icons.get(program).filter(|image| image.error().is_none()) {
        Some(image) => tile.pixels_fit(image.pixels(), SurfaceFit::Fit),
        None => {
            let letter = name.chars().next().unwrap_or('?').to_uppercase().to_string();
            tile.center().fill(Color::srgb(EDGE)).child(text(letter).font(HEADING).color(Color::srgb(MUTED)))
        }
    }
}

/// One program in the list, which unfolds into its settings.
fn app_card(s: &Studio, k: &Kit, index: usize) -> El {
    let rule = &s.apps[index];
    let open = s.open_app == Some(index);
    let crosshair = match &rule.crosshair {
        Pick::Current => Some(*s.crosshair()),
        Pick::None => None,
        Pick::Profile(id) => s.profiles.iter().find(|p| p.id == *id).map(|p| p.crosshair),
    };
    let head = row()
        .key("head")
        .role("button")
        .label(rule.name.clone())
        .expanded(open)
        .focusable(true)
        .focus_ring(2.0, 2.0, Color::srgb(INK))
        .w_full()
        .center_y()
        .gap(10.0)
        .on_press(move |s: &mut Studio| s.unfold_app((!open).then_some(index)))
        .child(icon(s, &rule.program, &rule.name))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(rule.name.clone()).font(BODY).color(Color::srgb(INK)).truncate())
                .children(
                    (rule.program != rule.name)
                        .then(|| text(rule.program.clone()).font(SMALL).color(Color::srgb(MUTED)).truncate()),
                ),
        )
        .child(preview(s, crosshair, 32.0))
        .child(text(if open { "Close" } else { "Edit" }).font(SMALL).color(Color::srgb(MUTED)));
    col()
        .key(format!("app-{}", rule.id))
        .w_full()
        .padding(12.0)
        .gap(14.0)
        .radius(10.0)
        .fill(Color::srgb(BACKGROUND))
        .border(1.0, Color::srgb(EDGE))
        .child(head)
        .children(if open { app_details(s, k, index) } else { Vec::new() })
}

/// The open programs to pick from, and a field for one that isn't open.
fn add_app(s: &Studio, k: &Kit, programs: &[Program]) -> El {
    let rows = programs.iter().map(|p| {
        let name = p.name.clone();
        let title = if p.title.is_empty() { p.name.clone() } else { p.title.clone() };
        let icon = icon(s, &p.name, &title);
        row()
            .key(format!("open-{}", p.name))
            .role("button")
            .label(format!("Add {}", p.name))
            .focusable(true)
            .focus_ring(2.0, -2.0, Color::srgb(INK))
            .w_full()
            .px(10.0)
            .py(6.0)
            .radius(8.0)
            .hover(Color::srgb(INK).alpha(0.06))
            .on_press(move |s: &mut Studio| s.add_app(&name))
            .center_y()
            .gap(10.0)
            .child(icon)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(text(title).font(BODY).color(Color::srgb(INK)).truncate())
                    .child(text(p.name.clone()).font(SMALL).color(Color::srgb(MUTED)).truncate()),
            )
    });
    let list = col()
        .key("open-programs")
        .w_full()
        .max_h(260.0)
        .scroll(ScrollSpec::default())
        .radius(10.0)
        .fill(Color::srgb(BACKGROUND))
        .border(1.0, Color::srgb(EDGE))
        .padding(4.0)
        .children(rows);
    let field = input(&s.program, "Program", |s: &mut Studio| &mut s.program)
        .placeholder("Or type it, such as game.exe", Color::srgb(MUTED))
        .on_submit(|s: &mut Studio, _: &mut Tx| {
            let name = s.program.text.to_string();
            s.add_app(&name);
        });
    let button = |label: &str| Button::new(label).variant(ButtonVariant::Neutral);
    let actions = row()
        .key("add-actions")
        .gap(8.0)
        .child(
            button("Add")
                .on_press(|s: &mut Studio| {
                    let name = s.program.text.to_string();
                    s.add_app(&name);
                })
                .build(k),
        )
        .child(button("Look again").on_press(|s: &mut Studio| s.find_programs()).build(k))
        .child(button("Cancel").on_press(|s: &mut Studio| s.programs = None).build(k));
    let list = if programs.is_empty() { note("No other open programs found.", MUTED) } else { list };
    section("Pick an open program", [list, framed(field), actions])
}

/// What the crosshair does in certain programs.
fn apps(s: &Studio, k: &Kit) -> Vec<El> {
    let only = s.only_in_apps;
    let mut list = Vec::new();
    if s.apps.is_empty() && s.programs.is_none() {
        list.push(note("Give a game its own crosshair and hotkeys, or hide the crosshair there while you aim.", MUTED));
    }
    list.extend((0..s.apps.len()).map(|i| app_card(s, k, i)));
    if s.programs.is_none() {
        let add = Button::new("Add a program").variant(ButtonVariant::Neutral);
        list.push(row().key("add").child(add.on_press(|s: &mut Studio| s.find_programs()).build(k)));
    }
    let mut sections = Vec::new();
    if !list.is_empty() {
        sections.push(section("Apps", list));
    }
    sections.extend(s.programs.as_ref().map(|programs| add_app(s, k, programs)));
    if !s.apps.is_empty() || only {
        let switch = Switch::new(only).key("only-in-apps").on_toggle(move |s: &mut Studio| s.set_only_in_apps(!only));
        sections.push(section("Everywhere else", [toggle_row("Show the crosshair only in these apps", switch, k)]));
    }
    sections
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
    sections.push(config_file(s, k));
    sections.push(whats_new());
    sections
}

fn panel(s: &Studio, k: &Kit) -> El {
    let tabs = SegmentedControl::new(&["Crosshair", "Apps", "Settings"], Some(s.panel as usize))
        .key("panel")
        .label("Page")
        .fit()
        .on_pick(|s: &mut Studio, i, _: &mut Tx| s.show_panel(Panel::ALL[i]))
        .build(k);
    let sections = match s.panel {
        Panel::Crosshair => crosshair_settings(s, k),
        Panel::Apps => apps(s, k),
        Panel::Settings => app_settings(s, k),
    };
    col()
        .key("controls")
        .w(352.0)
        .h_full()
        .fill(Color::srgb(PANEL))
        .padding(20.0)
        .gap(24.0)
        .scroll(ScrollSpec::default())
        .child(tabs)
        .children(sections)
}
