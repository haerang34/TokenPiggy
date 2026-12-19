use anyhow::Result;
use image::{Rgba, RgbaImage};
use std::{fs, path::Path};

use super::{Color, Point};

const BLACK: Color = Rgba([0, 0, 0, 255]);
const CLEAR: Color = Rgba([0, 0, 0, 0]);

// Share of the coin stack left at each stage before the bank is empty.
const COIN_LEVELS: [f32; 5] = [1.0, 0.8, 0.6, 0.4, 0.2];
// The bank's bounds, from the tail tip to the snout and the ear tip to the
// belly. Frames crop to them so the bank fills as much of the icon as it can.
const LEFT: f32 = 3.25;
const RIGHT: f32 = 35.0;
const TOP: f32 = 4.5;
const BOTTOM: f32 = 31.0;

#[derive(Clone, Copy)]
enum Shape {
    Oval(Point, Point),
    Rect(Point, Point),
    Triangle([Point; 3]),
}

impl Shape {
    fn covers(self, (x, y): Point) -> bool {
        match self {
            Self::Oval((left, top), (right, bottom)) => {
                ((2.0 * x - left - right) / (right - left)).powi(2)
                    + ((2.0 * y - top - bottom) / (bottom - top)).powi(2)
                    <= 1.0
            }
            Self::Rect((left, top), (right, bottom)) => {
                x >= left && x < right && y >= top && y < bottom
            }
            Self::Triangle(points) => {
                let crosses =
                    |[(ax, ay), (bx, by)]: [Point; 2]| (bx - ax) * (y - ay) - (by - ay) * (x - ax);
                let [a, b, c] = points;
                let signs = [crosses([a, b]), crosses([b, c]), crosses([c, a])];
                signs.iter().all(|&v| v >= 0.0) || signs.iter().all(|&v| v <= 0.0)
            }
        }
    }
}

struct Grid {
    width: u32,
    height: u32,
    /// The frame's larger side, which picks line widths and details.
    out: u32,
    step: f32,
    origin: Point,
}

impl Grid {
    /// A frame `height` pixels tall that is exactly as wide as the bank.
    fn fitted(height: u32) -> Self {
        let step = (BOTTOM - TOP) / height as f32;
        let width = ((RIGHT - LEFT) / step).ceil() as u32;
        let width = width + width % 2;
        let left = LEFT - (width as f32 * step - (RIGHT - LEFT)) / 2.0;
        Self {
            width,
            height,
            out: width.max(height),
            step,
            origin: (left, TOP),
        }
    }

    /// A square frame with the bank centered across its full width.
    fn square(side: u32) -> Self {
        let step = (RIGHT - LEFT) / side as f32;
        let top = TOP - (side as f32 * step - (BOTTOM - TOP)) / 2.0;
        Self {
            width: side,
            height: side,
            out: side,
            step,
            origin: (LEFT, top),
        }
    }

    fn x(&self, value: f32) -> u32 {
        ((value - self.origin.0) / self.step).max(0.0) as u32
    }

    fn y(&self, value: f32) -> u32 {
        ((value - self.origin.1) / self.step).max(0.0) as u32
    }

    fn canvas(&self) -> RgbaImage {
        RgbaImage::new(self.width, self.height)
    }

    fn paint(&self, image: &mut RgbaImage, shapes: &[Shape]) {
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            let samples = (0..16)
                .filter(|i| {
                    let sx = self.origin.0 + (x as f32 + (i % 4) as f32 * 0.25 + 0.125) * self.step;
                    let sy = self.origin.1 + (y as f32 + (i / 4) as f32 * 0.25 + 0.125) * self.step;
                    shapes.iter().any(|shape| shape.covers((sx, sy)))
                })
                .count();
            if samples >= 8 {
                *pixel = BLACK;
            }
        }
    }

    fn rect(&self, image: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, color: Color) {
        for py in y..(y + h).min(self.height) {
            for px in x..(x + w).min(self.width) {
                image.put_pixel(px, py, color);
            }
        }
    }
}

// Remove isolated pixels and fill one-pixel seams between overlapping shapes.
fn clean(image: &mut RgbaImage) {
    let source = image.clone();
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let adjacent = [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ];
        let filled = adjacent
            .iter()
            .filter(|&&(nx, ny)| source.get_pixel_checked(nx, ny) == Some(&BLACK))
            .count();
        match filled {
            0 => *pixel = CLEAR,
            4 => *pixel = BLACK,
            _ => {}
        }
    }
}

/// The part of the bank that holds coins: a round body, a head that rises
/// toward the front, and a pointed ear.
fn shell() -> [Shape; 3] {
    [
        Shape::Oval((6.5, 10.0), (31.5, 28.0)),
        Shape::Oval((18.5, 9.0), (33.0, 25.0)),
        Shape::Triangle([(23.0, 10.5), (28.5, 4.5), (30.0, 11.5)]),
    ]
}

/// Outlined parts that hold no coins: a flat snout and two stubby legs.
fn parts() -> [Shape; 3] {
    [
        Shape::Rect((30.5, 14.0), (35.0, 21.5)),
        Shape::Rect((10.0, 24.0), (15.0, 31.0)),
        Shape::Rect((23.5, 24.0), (28.5, 31.0)),
    ]
}

fn toggle(image: &mut RgbaImage, x: u32, y: u32) {
    if let Some(pixel) = image.get_pixel_mut_checked(x, y) {
        *pixel = if *pixel == BLACK { CLEAR } else { BLACK };
    }
}

fn face(grid: &Grid, image: &mut RgbaImage, asleep: bool) {
    let eye = (grid.x(27.5), grid.y(14.5));
    let size = if grid.out >= 32 && !asleep { 2 } else { 1 };
    let drawn: Vec<(u32, u32)> = if asleep && grid.out >= 24 {
        [(0, 0), (2, 0), (1, 1), (0, 2), (2, 2)]
            .into_iter()
            .map(|(dx, dy)| (eye.0 + dx - 1, eye.1 + dy - 1))
            .collect()
    } else {
        (0..size * size)
            .map(|i| (eye.0 + i % size, eye.1 + i / size))
            .collect()
    };
    // On a solid area, punch the eye out. Elsewhere, draw a solid eye with a
    // clear ring so the hollow head or the coins behind it never hide it.
    let solid = drawn.iter().all(|&(x, y)| {
        (x.saturating_sub(1)..=x + 1).all(|nx| {
            (y.saturating_sub(1)..=y + 1).all(|ny| image.get_pixel_checked(nx, ny) == Some(&BLACK))
        })
    });
    if !solid && grid.out >= 24 {
        for &(x, y) in &drawn {
            for ny in y.saturating_sub(1)..=y + 1 {
                for nx in x.saturating_sub(1)..=x + 1 {
                    if image.get_pixel_checked(nx, ny).is_some() {
                        image.put_pixel(nx, ny, CLEAR);
                    }
                }
            }
        }
        for &(x, y) in &drawn {
            image.put_pixel(x, y, BLACK);
        }
    } else {
        for &(x, y) in &drawn {
            toggle(image, x, y);
        }
    }
}

fn tail(grid: &Grid, image: &mut RgbaImage) {
    let x = grid.x(4.75).max(1);
    let y = grid.y(12.0).max(1);
    // Snap the curl and its opening so they survive at 16px.
    grid.rect(image, x - 1, y - 1, 3, 3, BLACK);
    let join = grid.y(14.0).max(y + 1);
    let root = grid.x(9.0);
    grid.rect(image, x + 1, y + 1, 1, join - y, BLACK);
    grid.rect(image, x + 1, join, root - x, 1, BLACK);
    image.put_pixel(x, y, CLEAR);
}

/// Pixels inside the bank's outline: cleared, or filled where a coin sits.
type Inside = Vec<(u32, u32, bool)>;

fn outline_width(grid: &Grid) -> u32 {
    if grid.out >= 32 {
        2
    } else {
        1
    }
}

/// Whether every pixel within `radius` of (x, y) is filled.
fn solid_around(image: &RgbaImage, x: u32, y: u32, radius: u32) -> bool {
    let radius = radius as i64;
    (-radius..=radius).all(|dy| {
        (-radius..=radius).all(|dx| {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            nx >= 0 && ny >= 0 && image.get_pixel_checked(nx as u32, ny as u32) == Some(&BLACK)
        })
    })
}

/// Hollows the bank and fills `level` of its height with coins from the
/// bottom up. Larger icons stack one-pixel coins with gaps between them.
fn hollow(grid: &Grid, image: &RgbaImage, level: f32) -> Inside {
    let wall = outline_width(grid);
    let mut inside = Vec::new();
    let mut rows = Vec::new();
    for (x, y, _) in image.enumerate_pixels() {
        if !solid_around(image, x, y, wall) {
            continue;
        }
        // Keep a one-pixel gap between the coins and the wall.
        let room = solid_around(image, x, y, wall + 1);
        if room {
            rows.push(y);
        }
        inside.push((x, y, room));
    }
    // Drop interior spurs, such as the oval's bottom tip, that would notch the
    // outline.
    let cells: std::collections::HashSet<(u32, u32)> =
        inside.iter().map(|&(x, y, _)| (x, y)).collect();
    inside.retain(|&(x, y, _)| {
        [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ]
        .iter()
        .filter(|cell| cells.contains(cell))
        .count()
            >= 2
    });
    let (Some(&top), Some(&bottom)) = (rows.iter().min(), rows.iter().max()) else {
        return inside;
    };
    // Count whole coins so every stage shows a different stack.
    let pitch = if grid.out >= 24 { 2 } else { 1 };
    let capacity = (bottom - top) / pitch + 1;
    let coins = if level <= 0.0 {
        0
    } else {
        ((capacity as f32 * level).round() as u32).clamp(1, capacity)
    };
    for (_, y, coin) in &mut inside {
        let from_bottom = bottom.saturating_sub(*y);
        *coin &= *y <= bottom && from_bottom % pitch == 0 && from_bottom / pitch < coins;
    }
    inside
}

fn apply(image: &mut RgbaImage, inside: &Inside) {
    for &(x, y, coin) in inside {
        if let Some(pixel) = image.get_pixel_mut_checked(x, y) {
            *pixel = if coin { BLACK } else { CLEAR };
        }
    }
}

/// The bank holding `level` of its coins. An empty bank sleeps.
fn bank(grid: &Grid, level: f32) -> RgbaImage {
    let mut body = grid.canvas();
    grid.paint(&mut body, &shell());
    clean(&mut body);
    let mut image = body.clone();
    grid.paint(&mut image, &parts());
    clean(&mut image);
    // Hollow the snout and legs. The body's own outline stays between them
    // and the body, so coins stay in the body.
    let wall = outline_width(grid);
    let outline = image.clone();
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        if body.get_pixel(x, y)[3] == 0 && solid_around(&outline, x, y, wall) {
            *pixel = CLEAR;
        }
    }
    let inside = hollow(grid, &body, level);
    apply(&mut image, &inside);
    tail(grid, &mut image);
    face(grid, &mut image, level <= 0.0);
    image
}

fn frames(grid: &Grid) -> Vec<(String, RgbaImage)> {
    let mut frames = Vec::new();
    for (stage, level) in COIN_LEVELS.into_iter().enumerate() {
        let idle = bank(grid, level);
        let mut error = idle.clone();
        let width = if grid.out >= 28 { 2 } else { 1 };
        let height = if grid.out >= 28 { 4 } else { 2 };
        let x = grid.width - width - 1;
        for (top, tall) in [(1, height), (height + 2, width)] {
            for py in top..top + tall {
                for px in x..x + width {
                    error.put_pixel(px, py, BLACK);
                }
            }
        }
        frames.push((format!("pig_s{stage}_idle"), idle));
        frames.push((format!("pig_s{stage}_error"), error));
    }
    frames.push(("pig_exhausted".into(), bank(grid, 0.0)));
    frames
}

pub(super) fn save(assets: &Path) -> Result<()> {
    // Frames are black masks. The app tints them in each vendor's color.
    let mac = assets.join("tray/mac");
    let win = assets.join("tray/win");
    for folder in [&mac, &win] {
        if folder.exists() {
            fs::remove_dir_all(folder)?;
        }
        fs::create_dir_all(folder)?;
    }
    // 44 px is the full 22 point menu bar height on Retina screens. The
    // frame is as wide as the bank, so it is wider than it is tall.
    for (name, frame) in frames(&Grid::fitted(44)) {
        frame.save(mac.join(format!("{name}@2x.png")))?;
    }
    for side in [16, 20, 24, 32] {
        for (name, frame) in frames(&Grid::square(side)) {
            frame.save(win.join(format!("{name}_{side}.png")))?;
        }
    }
    Ok(())
}
