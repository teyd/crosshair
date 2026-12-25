//! Turns a [`Crosshair`] into shapes. Everything here is pure, so the overlay, the preview and
//! the tests all see the same pixels.

use rune::{Color, Path, Shape};

use crate::model::{Crosshair, Filter};

/// One part of a crosshair, in physical pixels relative to the centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// `[x, y, width, height]`
    Rect([f32; 4]),
    Ellipse {
        center: [f32; 2],
        radius: [f32; 2],
    },
}

/// `value` scaled to whole pixels. What is there at all stays at least one pixel wide.
fn pixels(value: i32, scale: f32) -> i32 {
    if value == 0 { 0 } else { ((value as f32 * scale).round() as i32).max(1) }
}

/// The parts of `c` at `scale` (see [`Crosshair::scale`]), each grown by `edge` on every side.
///
/// Lengths are rounded after scaling, so edges stay sharp. That is [`Filter::Sharp`]; the other
/// filters enlarge the marks at scale 1 instead.
///
/// The centre of an even-sized display lies between two pixels. Even widths straddle it exactly.
/// Odd widths can't, so they all take the pixel right of and below it, and stay sharp.
pub fn marks(c: &Crosshair, scale: [f32; 2], edge: i32) -> Vec<Mark> {
    let mut out = Vec::new();
    let size = |value: i32| scale.map(|s| pixels(value, s));
    let [ex, ey] = size(edge);
    let rect = |x: i32, y: i32, w: i32, h: i32| Mark::Rect([x - ex, y - ey, w + 2 * ex, h + 2 * ey].map(|v| v as f32));
    if c.length > 0 {
        let ([tx, ty], [lx, ly], [gx, gy]) = (size(c.thickness), size(c.length), size(c.gap));
        out.push(rect(gx + tx % 2, -(ty / 2), lx, ty));
        out.push(rect(-(gx + lx), -(ty / 2), lx, ty));
        out.push(rect(-(tx / 2), gy + ty % 2, tx, ly));
        out.push(rect(-(tx / 2), -(gy + ly), tx, ly));
    }
    if c.dot > 0 {
        let [w, h] = size(c.dot);
        out.push(if c.round_dot {
            Mark::Ellipse {
                center: [w, h].map(|v| (v % 2) as f32 / 2.0),
                radius: [w as f32 / 2.0 + ex as f32, h as f32 / 2.0 + ey as f32],
            }
        } else {
            rect(-(w / 2), -(h / 2), w, h)
        });
    }
    out
}

impl Mark {
    fn draw(self, shape: Shape, origin: [f32; 2], zoom: f32, color: Color) -> Shape {
        let at = |[x, y]: [f32; 2]| [origin[0] + x * zoom, origin[1] + y * zoom];
        match self {
            Self::Rect([x, y, w, h]) => {
                let [x, y] = at([x, y]);
                shape.rect([x, y, w * zoom, h * zoom], color)
            }
            Self::Ellipse { center, radius } => shape.fill_path(&ellipse(at(center), radius.map(|r| r * zoom)), color),
        }
    }

    fn contains(self, [px, py]: [f32; 2]) -> bool {
        match self {
            Self::Rect([x, y, w, h]) => (x..x + w).contains(&px) && (y..y + h).contains(&py),
            Self::Ellipse { center, radius } => {
                ((px - center[0]) / radius[0]).powi(2) + ((py - center[1]) / radius[1]).powi(2) <= 1.0
            }
        }
    }
    /// The farthest this part gets from the centre along x and y.
    fn extent(self) -> [f32; 2] {
        match self {
            Self::Rect([x, y, w, h]) => [x.abs().max((x + w).abs()), y.abs().max((y + h).abs())],
            Self::Ellipse { center, radius } => [center[0] + radius[0], center[1] + radius[1]],
        }
    }
}

/// An ellipse as four cubic curves.
fn ellipse([x, y]: [f32; 2], [rx, ry]: [f32; 2]) -> Path {
    let (kx, ky) = (rx * 0.552_284_8, ry * 0.552_284_8);
    Path::new()
        .move_to([x + rx, y])
        .cubic_to([x + rx, y + ky], [x + kx, y + ry], [x, y + ry])
        .cubic_to([x - kx, y + ry], [x - rx, y + ky], [x - rx, y])
        .cubic_to([x - rx, y - ky], [x - kx, y - ry], [x, y - ry])
        .cubic_to([x + kx, y - ry], [x + rx, y - ky], [x + rx, y])
        .close()
}

/// A crosshair drawn at the game's own resolution.
struct Raster {
    /// Cells from the centre to each side.
    reach: [i32; 2],
    /// Premultiplied sRGB with alpha, 0 to 1, row by row.
    cells: Vec<[f32; 4]>,
}

impl Raster {
    fn new(c: &Crosshair) -> Self {
        let reach = reach_of(&marks(c, [1.0, 1.0], c.outline));
        let (outline, fill) = (marks(c, [1.0, 1.0], c.outline), marks(c, [1.0, 1.0], 0));
        let [_, r, g, b] = c.color.to_be_bytes().map(|v| f32::from(v) / 255.0);
        let cell = |x: i32, y: i32| {
            let covers = |marks: &[Mark]| marks.iter().any(|m| m.contains([x as f32 + 0.5, y as f32 + 0.5]));
            if covers(&fill) {
                [r, g, b, 1.0]
            } else if c.outline > 0 && covers(&outline) {
                [0.0, 0.0, 0.0, 1.0]
            } else {
                [0.0; 4]
            }
        };
        let cells = (-reach[1]..reach[1]).flat_map(|y| (-reach[0]..reach[0]).map(move |x| cell(x, y))).collect();
        Self { reach, cells }
    }

    fn cell(&self, x: i32, y: i32) -> [f32; 4] {
        let [rx, ry] = self.reach;
        if x < -rx || x >= rx || y < -ry || y >= ry {
            return [0.0; 4];
        }
        self.cells[((y + ry) * 2 * rx + x + rx) as usize]
    }

    /// The colour at a point given in cells from the centre.
    fn sample(&self, [x, y]: [f32; 2], filter: Filter) -> [f32; 4] {
        if filter != Filter::Soft {
            return self.cell(x.floor() as i32, y.floor() as i32);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (tx, ty) = (x - left, y - top);
        let at = |dx: i32, dy: i32| self.cell(left as i32 + dx, top as i32 + dy);
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        [0, 1, 2, 3].map(|i| {
            let (upper, lower) = (a[i] + (b[i] - a[i]) * tx, c[i] + (d[i] - c[i]) * tx);
            upper + (lower - upper) * ty
        })
    }

    /// Runs of equal physical pixels as `[x, y, width]` with their straight-alpha colour.
    fn runs(&self, scale: [f32; 2], filter: Filter) -> Vec<([i32; 3], [u8; 4])> {
        let mut out: Vec<([i32; 3], [u8; 4])> = Vec::new();
        let [rx, ry] = enlarged(self.reach, scale);
        for y in -ry..ry {
            for x in -rx..rx {
                let point = [(x as f32 + 0.5) / scale[0], (y as f32 + 0.5) / scale[1]];
                let [r, g, b, alpha] = self.sample(point, filter);
                let byte = |v: f32| (v * 255.0).round() as u8;
                if byte(alpha) == 0 {
                    continue;
                }
                let color = [byte(r / alpha), byte(g / alpha), byte(b / alpha), byte(alpha)];
                match out.last_mut() {
                    Some(([sx, sy, w], last)) if *sy == y && *sx + *w == x && *last == color => *w += 1,
                    _ => out.push(([x, y, 1], color)),
                }
            }
        }
        out
    }
}

fn enlarged(reach: [i32; 2], scale: [f32; 2]) -> [i32; 2] {
    [0, 1].map(|i| (reach[i] as f32 * scale[i]).ceil() as i32)
}

/// How `c` is enlarged. At the display's own resolution there is nothing to enlarge.
fn filter(c: &Crosshair) -> Filter {
    c.resolution.map_or(Filter::Sharp, |r| r.filter)
}

fn reach_of(marks: &[Mark]) -> [i32; 2] {
    let extents = marks.iter().map(|m| m.extent());
    extents.fold([0.0, 0.0], |a: [f32; 2], b| [a[0].max(b[0]), a[1].max(b[1])]).map(|v| v.ceil() as i32 + 2)
}

/// Pixels from the centre to the outermost edge along x and y, with a little room for smoothing.
pub fn reach(c: &Crosshair, scale: [f32; 2]) -> [i32; 2] {
    match filter(c) {
        Filter::Sharp => reach_of(&marks(c, scale, c.outline)),
        _ => enlarged(reach_of(&marks(c, [1.0, 1.0], c.outline)), scale),
    }
}

/// Draws `c` around `origin` with `zoom` points per physical pixel.
pub fn draw(mut shape: Shape, c: &Crosshair, scale: [f32; 2], origin: [f32; 2], zoom: f32) -> Shape {
    if filter(c) != Filter::Sharp {
        return Raster::new(c).runs(scale, filter(c)).into_iter().fold(shape, |shape, ([x, y, w], [r, g, b, a])| {
            let [x, y, w] = [x, y, w].map(|v| v as f32 * zoom);
            shape.rect([origin[0] + x, origin[1] + y, w, zoom], Color::srgba_u8(r, g, b, a))
        });
    }
    if c.outline > 0 {
        for mark in marks(c, scale, c.outline) {
            shape = mark.draw(shape, origin, zoom, Color::BLACK);
        }
    }
    marks(c, scale, 0).into_iter().fold(shape, |shape, mark| mark.draw(shape, origin, zoom, Color::srgb(c.color)))
}

/// `c` on grey with `zoom` image pixels per physical pixel, as RGBA with its width and height.
pub fn image(c: &Crosshair, scale: [f32; 2], zoom: i32) -> ([u32; 2], Vec<u8>) {
    const GREY: f32 = 128.0;
    let [rx, ry] = reach(c, scale);
    let [width, height] = [2 * rx, 2 * ry].map(|v| v as usize);
    let mut pixels = vec![[GREY; 3]; width * height];
    let mut blend = |x: i32, y: i32, color: [u8; 3], alpha: f32| {
        let alpha = alpha * c.opacity as f32 / 100.0;
        let pixel = &mut pixels[(y + ry) as usize * width + (x + rx) as usize];
        *pixel = [0, 1, 2].map(|i| pixel[i] + (f32::from(color[i]) - pixel[i]) * alpha);
    };
    if filter(c) == Filter::Sharp {
        let [_, r, g, b] = c.color.to_be_bytes();
        let outline = if c.outline > 0 { marks(c, scale, c.outline) } else { Vec::new() };
        for (marks, color) in [(outline, [0; 3]), (marks(c, scale, 0), [r, g, b])] {
            for (x, y) in (-ry..ry).flat_map(|y| (-rx..rx).map(move |x| (x, y))) {
                // Round dots have smooth edges, so count how much of the pixel is covered.
                let points =
                    (0..16).map(|i| [x as f32 + (i % 4) as f32 / 4.0 + 0.125, y as f32 + (i / 4) as f32 / 4.0 + 0.125]);
                let covered = points.filter(|p| marks.iter().any(|m| m.contains(*p))).count();
                blend(x, y, color, covered as f32 / 16.0);
            }
        }
    } else {
        for ([x, y, w], [r, g, b, a]) in Raster::new(c).runs(scale, filter(c)) {
            (x..x + w).for_each(|x| blend(x, y, [r, g, b], f32::from(a) / 255.0));
        }
    }
    let zoom = zoom as usize;
    let at = |x: usize, y: usize| pixels[y / zoom * width + x / zoom].map(|v| v.round() as u8);
    let size = [width * zoom, height * zoom];
    let mut out = Vec::with_capacity(size[0] * size[1] * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let [r, g, b] = at(x, y);
            out.extend([r, g, b, 255]);
        }
    }
    (size.map(|v| v as u32), out)
}

/// Where the overlay window goes on a display of `display` pixels with `density` pixels per
/// point, as `[x, y, width, height]` in points.
///
/// The window only just fits the crosshair: a full-screen one would make the compositor blend
/// every pixel of the game.
pub fn window_rect(c: &Crosshair, display: (u32, u32), density: f64) -> [f32; 4] {
    let [rx, ry] = reach(c, c.scale(display));
    let points = |pixels: i32| (pixels as f64 / density) as f32;
    let (x, y) = ((display.0 / 2) as i32 + c.dx, (display.1 / 2) as i32 + c.dy);
    [points(x - rx), points(y - ry), points(2 * rx), points(2 * ry)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Resolution;

    const NATIVE: [f32; 2] = [1.0, 1.0];

    fn arms(c: &Crosshair, scale: [f32; 2]) -> Vec<[f32; 4]> {
        let rect = |m: Mark| if let Mark::Rect(r) = m { Some(r) } else { None };
        marks(c, scale, 0).into_iter().filter_map(rect).collect()
    }

    #[test]
    fn arms_mirror_around_the_centre_at_every_width_and_scale() {
        for thickness in 1..=6 {
            for scale in [NATIVE, [2.0, 1.5], [1.333_333_4; 2], [0.5, 0.75]] {
                let c = Crosshair { thickness, ..Crosshair::default() };
                let [right, left, down, up] = arms(&c, scale)[..] else { panic!("four arms") };
                let (cx, cy) = (up[2] % 2.0, right[3] % 2.0);
                assert_eq!(right[0] - cx, -(left[0] + left[2]), "gap x, {thickness} at {scale:?}");
                assert_eq!(right[0] + right[2] - cx, -left[0], "tips x, {thickness} at {scale:?}");
                assert_eq!(down[1] - cy, -(up[1] + up[3]), "gap y, {thickness} at {scale:?}");
                assert_eq!(down[1] + down[3] - cy, -up[1], "tips y, {thickness} at {scale:?}");
                assert!(right.iter().chain(&up).all(|v| v.fract() == 0.0), "whole pixels");
            }
        }
    }

    #[test]
    fn a_stretched_4_3_crosshair_is_wider_than_tall() {
        let c = Crosshair {
            length: 6,
            gap: 4,
            thickness: 2,
            resolution: Some(Resolution { width: 1280, height: 960, stretch: true, filter: Filter::Sharp }),
            ..Crosshair::default()
        };
        let [right, _, down, _] = arms(&c, c.scale((2560, 1440)))[..] else { panic!("four arms") };
        assert_eq!((right[2], right[3]), (12.0, 3.0));
        assert_eq!((down[2], down[3]), (4.0, 9.0));
    }

    /// Every physical pixel of `c` and how opaque it is.
    fn pixels_of(c: &Crosshair, scale: [f32; 2], filter: Filter) -> Vec<([i32; 2], u8)> {
        let runs = Raster::new(c).runs(scale, filter);
        runs.into_iter().flat_map(|([x, y, w], color)| (x..x + w).map(move |x| ([x, y], color[3]))).collect()
    }

    #[test]
    fn whole_scales_look_the_same_sharp_and_pixelated() {
        let c = Crosshair { length: 3, gap: 1, thickness: 1, dot: 1, ..Crosshair::default() };
        let count = pixels_of(&c, NATIVE, Filter::Pixelated).len();
        assert_eq!(count, 4 * 3 + 1);
        assert_eq!(pixels_of(&c, [2.0, 2.0], Filter::Pixelated).len(), count * 4);
        assert_eq!(pixels_of(&c, NATIVE, Filter::Soft), pixels_of(&c, NATIVE, Filter::Pixelated));
    }

    #[test]
    fn soft_fades_at_the_edges_and_pixelated_never_does() {
        let c = Crosshair::default();
        let scale = [2.0, 1.5];
        assert!(pixels_of(&c, scale, Filter::Pixelated).iter().all(|(_, alpha)| *alpha == 255));
        let soft = pixels_of(&c, scale, Filter::Soft);
        assert!(soft.iter().any(|(_, alpha)| *alpha < 255) && soft.iter().any(|(_, alpha)| *alpha == 255));
        let [rx, ry] = enlarged(Raster::new(&c).reach, scale);
        assert!(soft.iter().all(|([x, y], _)| (-rx + 1..rx - 1).contains(x) && (-ry + 1..ry - 1).contains(y)));
    }
    #[test]
    fn the_window_is_centred_and_follows_the_offset() {
        let c = Crosshair::default();
        let [x, y, w, h] = window_rect(&c, (2560, 1440), 1.0);
        assert_eq!((x + w / 2.0, y + h / 2.0), (1280.0, 720.0));
        let [x, y, w, h] = window_rect(&Crosshair { dx: 10, dy: -20, ..c }, (3840, 2160), 2.0);
        assert_eq!((x + w / 2.0, y + h / 2.0), (965.0, 530.0));
    }
}
