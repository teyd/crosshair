//! What a crosshair is: its settings, its share code, and the profiles that hold it.
//!
//! Lengths are in physical pixels, or in the pixels of the game resolution a crosshair is made
//! for. The desktop's own display scale never matters.

use std::ops::RangeInclusive;

use crate::config::new_id;

/// Prefix of a share code. Bump it when a field changes meaning.
const VERSION: &str = "x1";

/// How a crosshair made for a lower resolution is enlarged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Redrawn at the display's resolution, with every edge on a whole pixel.
    Sharp,
    /// Every game pixel becomes a hard block, so round shapes get steps.
    Pixelated,
    /// Blends neighbouring pixels, as graphics cards and monitors do.
    Soft,
}

impl Filter {
    /// In the order of their numbers in a share code.
    pub const ALL: [Self; 3] = [Self::Sharp, Self::Pixelated, Self::Soft];
}
/// A game resolution that a crosshair is sized for, whatever the display's own is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub width: i32,
    pub height: i32,
    /// Fill the display, which widens 4:3 on 16:9. Off keeps the shape, as with black bars.
    pub stretch: bool,
    pub filter: Filter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crosshair {
    /// `0xRRGGBB`.
    pub color: u32,
    /// Percent.
    pub opacity: i32,
    /// Length of each arm; 0 draws none.
    pub length: i32,
    /// Distance from the centre to each arm.
    pub gap: i32,
    pub thickness: i32,
    /// Width of the centre dot; 0 draws none.
    pub dot: i32,
    pub round_dot: bool,
    /// Dark edge around every part, for bright backgrounds.
    pub outline: i32,
    /// Offset from the centre of the display, always in physical pixels.
    pub dx: i32,
    pub dy: i32,
    /// `None` is the display's own resolution.
    pub resolution: Option<Resolution>,
}

pub const OPACITY: RangeInclusive<i32> = 10..=100;
pub const LENGTH: RangeInclusive<i32> = 0..=30;
pub const GAP: RangeInclusive<i32> = 0..=20;
pub const THICKNESS: RangeInclusive<i32> = 1..=10;
pub const DOT: RangeInclusive<i32> = 0..=12;
pub const OUTLINE: RangeInclusive<i32> = 0..=3;
pub const OFFSET: RangeInclusive<i32> = -400..=400;
pub const SIDE: RangeInclusive<i32> = 320..=7680;

impl Default for Crosshair {
    fn default() -> Self {
        Self {
            color: 0x00FF00,
            opacity: 100,
            length: 4,
            gap: 2,
            thickness: 2,
            dot: 0,
            round_dot: false,
            outline: 0,
            dx: 0,
            dy: 0,
            resolution: None,
        }
    }
}

fn clamp(value: i32, range: RangeInclusive<i32>) -> i32 {
    value.clamp(*range.start(), *range.end())
}

impl Crosshair {
    /// The settings with every value inside its range, whatever a share code claimed.
    fn sanitized(self) -> Self {
        Self {
            color: self.color & 0xFF_FFFF,
            opacity: clamp(self.opacity, OPACITY),
            length: clamp(self.length, LENGTH),
            gap: clamp(self.gap, GAP),
            thickness: clamp(self.thickness, THICKNESS),
            dot: clamp(self.dot, DOT),
            outline: clamp(self.outline, OUTLINE),
            dx: clamp(self.dx, OFFSET),
            dy: clamp(self.dy, OFFSET),
            resolution: self.resolution.map(|r| Resolution {
                width: clamp(r.width, SIDE),
                height: clamp(r.height, SIDE),
                ..r
            }),
            ..self
        }
    }

    /// Physical pixels per crosshair pixel along x and y, on a display of `display` pixels.
    pub fn scale(&self, display: (u32, u32)) -> [f32; 2] {
        let Some(r) = self.resolution else { return [1.0, 1.0] };
        let (x, y) = (display.0 as f32 / r.width as f32, display.1 as f32 / r.height as f32);
        if r.stretch { [x, y] } else { [x.min(y); 2] }
    }

    /// A one-line text form for sharing.
    pub fn code(&self) -> String {
        let mut code = format!(
            "{VERSION};c={:06X};o={};l={};g={};t={};d={};r={};b={};h={};v={}",
            self.color,
            self.opacity,
            self.length,
            self.gap,
            self.thickness,
            self.dot,
            i32::from(self.round_dot),
            self.outline,
            self.dx,
            self.dy,
        );
        if let Some(r) = self.resolution {
            code += &format!(";rw={};rh={};f={};a={}", r.width, r.height, i32::from(r.stretch), r.filter as i32);
        }
        code
    }

    /// Reads a share code. Missing and unknown fields are fine, so codes survive new versions;
    /// a malformed value is not.
    pub fn parse(code: &str) -> Option<Self> {
        let mut parts = code.trim().split(';');
        if parts.next()? != VERSION {
            return None;
        }
        let mut c = Self::default();
        let mut r = Resolution { width: 0, height: 0, stretch: true, filter: Filter::Pixelated };
        for part in parts.filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once('=')?;
            if key == "c" {
                c.color = u32::from_str_radix(value, 16).ok()?;
                continue;
            }
            let n: i32 = value.parse().ok()?;
            match key {
                "o" => c.opacity = n,
                "l" => c.length = n,
                "g" => c.gap = n,
                "t" => c.thickness = n,
                "d" => c.dot = n,
                "r" => c.round_dot = n != 0,
                "b" => c.outline = n,
                "h" => c.dx = n,
                "v" => c.dy = n,
                "rw" => r.width = n,
                "rh" => r.height = n,
                "f" => r.stretch = n != 0,
                "a" => r.filter = *Filter::ALL.get(usize::try_from(n).ok()?)?,
                _ => {}
            }
        }
        c.resolution = (r.width > 0 && r.height > 0).then_some(r);
        Some(c.sanitized())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// What the config file and the command line call it.
    pub id: String,
    pub name: String,
    pub crosshair: Crosshair,
}

pub const FULL_HD: Resolution = Resolution { width: 1920, height: 1080, stretch: true, filter: Filter::Pixelated };
/// The classic 4:3 look on a wide display.
pub const STRETCHED: Resolution = Resolution { width: 1280, height: 960, stretch: true, filter: Filter::Pixelated };

/// The profiles a fresh install starts with. The first one is selected.
pub fn presets() -> Vec<Profile> {
    let base = Crosshair::default();
    [
        ("No gap", Crosshair { gap: 0, color: 0xFFFFFF, ..base }),
        ("Normal", Crosshair { color: 0x00FFFF, ..base }),
        ("Dot", Crosshair { length: 0, dot: 4, round_dot: true, outline: 1, color: 0x00FFFF, ..base }),
    ]
    .into_iter()
    .fold(Vec::new(), |all, (name, crosshair)| with(all, name, crosshair))
}

fn with(mut profiles: Vec<Profile>, name: &str, crosshair: Crosshair) -> Vec<Profile> {
    profiles.push(Profile { id: new_id(name, &profiles), name: name.into(), crosshair });
    profiles
}

/// Reads the profiles of version 0.2: one per line, as share code, tab, name. Skips lines it can't
/// read. Never empty: falls back to [`presets`].
pub fn load(text: &str) -> Vec<Profile> {
    let lines = text.lines().filter_map(|line| {
        let (code, name) = line.split_once('\t')?;
        Some((name, Crosshair::parse(code)?))
    });
    let profiles = lines.fold(Vec::new(), |all, (name, crosshair)| with(all, name, crosshair));
    if profiles.is_empty() { presets() } else { profiles }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_survives_its_share_code() {
        for p in presets() {
            assert_eq!(Crosshair::parse(&p.crosshair.code()), Some(p.crosshair), "{}", p.name);
        }
    }

    #[test]
    fn the_scale_follows_the_game_resolution() {
        let on = |resolution| Crosshair { resolution, ..Crosshair::default() }.scale((2560, 1440));
        assert_eq!(on(None), [1.0, 1.0]);
        assert_eq!(on(Some(STRETCHED)), [2.0, 1.5]);
        assert_eq!(on(Some(Resolution { stretch: false, ..STRETCHED })), [1.5, 1.5]);
        assert_eq!(on(Some(FULL_HD)), [4.0 / 3.0; 2]);
        let hostile = Crosshair::parse("x1;rw=1;rh=99999").unwrap().resolution.unwrap();
        assert_eq!((hostile.width, hostile.height), (320, 7680));
    }

    #[test]
    fn codes_are_clamped_and_garbage_is_refused() {
        let c = Crosshair::parse("x1;l=99999;t=-4;o=0;future=1").unwrap();
        assert_eq!((c.length, c.thickness, c.opacity), (30, 1, 10));
        for bad in ["", "hello", "x2;l=1", "x1;l", "x1;l=abc", "x1;c=nothex"] {
            assert_eq!(Crosshair::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn profiles_of_version_0_2_are_read_and_never_end_up_empty() {
        let line = |p: &Profile| format!("{}\t{}\n", p.crosshair.code(), p.name);
        let text: String = presets().iter().map(line).collect();
        assert_eq!(load(&format!("{text}broken\n")), presets());
        assert_eq!(load("broken"), presets());
    }
}
