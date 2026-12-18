use anyhow::Result;
use image::{imageops, Rgba, RgbaImage};
use std::{fs, path::Path};

use super::{Color, Point};

const GRID: f32 = 36.0;
// Frames show this square of the grid, cropping the empty margins so the
// pig fills more of the icon.
const VIEW: f32 = 32.0;
const VIEW_LEFT: f32 = 3.0;
const VIEW_TOP: f32 = 3.0;
const BACK: f32 = 9.0;
const FLOOR: f32 = 30.5;
const BLACK: Color = Rgba([0, 0, 0, 255]);
const CLEAR: Color = Rgba([0, 0, 0, 0]);

// Left flank and belly of the piggy bank. The body keeps its size at every
// stage; the coin stack inside it drains instead.
const BODY: (f32, f32) = (7.0, 26.75);
// Share of the coin stack left at each stage before the bank is empty.
const COIN_LEVELS: [f32; 5] = [1.0, 0.8, 0.6, 0.4, 0.2];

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
    /// The drawing canvas, larger than the frame by the cropped margins.
    side: u32,
    /// The frame size, which picks line widths and details.
    out: u32,
    step: f32,
    ground: u32,
}

impl Grid {
    fn new(out: u32) -> Self {
        let side = (out as f32 * GRID / VIEW).ceil() as u32;
        let step = GRID / side as f32;
        Self {
            side,
            out,
            step,
            ground: (FLOOR / step) as u32,
        }
    }

    fn pixel(&self, value: f32) -> u32 {
        (value / self.step) as u32
    }

    fn paint(&self, image: &mut RgbaImage, shapes: &[Shape], offset: f32) {
        for (x, y, pixel) in image
            .enumerate_pixels_mut()
            .take(((self.ground + 1) * self.side) as usize)
        {
            let samples = (0..16)
                .filter(|i| {
                    let sx = (x as f32 + (i % 4) as f32 * 0.25 + 0.125) * self.step;
                    let sy = (y as f32 + (i / 4) as f32 * 0.25 + 0.125) * self.step - offset;
                    shapes.iter().any(|shape| shape.covers((sx, sy)))
                })
                .count();
            if samples >= 8 {
                *pixel = BLACK;
            }
        }
    }

    fn rect(&self, image: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, color: Color) {
        for py in y..(y + h).min(self.ground + 1) {
            for px in x..(x + w).min(self.side) {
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

#[derive(Clone, Copy)]
struct Pose {
    raised: bool,
    tail: f32,
    // Rear outside/inside, then front outside/inside: swing and lift.
    feet: [(f32, u32); 4],
}

const IDLE: Pose = Pose {
    raised: false,
    tail: 0.0,
    feet: [(0.0, 0), (0.0, 1), (0.0, 0), (0.0, 1)],
};
fn head() -> [Shape; 3] {
    [
        Shape::Oval((18.0, BACK), (32.0, 22.5)),
        Shape::Triangle([(18.5, 11.5), (27.6, 5.5), (25.7, 12.0)]),
        Shape::Rect((28.0, 16.0), (34.75, 21.5)),
    ]
}

fn toggle(image: &mut RgbaImage, x: u32, y: u32) {
    if let Some(pixel) = image.get_pixel_mut_checked(x, y) {
        *pixel = if *pixel == BLACK { CLEAR } else { BLACK };
    }
}

fn face(grid: &Grid, image: &mut RgbaImage, dy: i32, asleep: bool) {
    let eye = (grid.pixel(26.5), grid.pixel(13.0).saturating_add_signed(dy));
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
    let nose = grid.pixel(32.0).min(grid.side - 2);
    let y = grid.pixel(18.5).saturating_add_signed(dy);
    if grid.out <= 20 {
        grid.rect(image, nose - 1, y - 1, 3, 3, BLACK);
    }
    toggle(image, nose, y);
}

fn tail(grid: &Grid, image: &mut RgbaImage, shift: f32, wag: f32) {
    let x = grid.pixel(4.75);
    let y = grid.pixel(12.0 + shift + wag);
    // Snap the curl and its opening so they survive at 16px.
    grid.rect(image, x - 1, y - 1, 3, 3, BLACK);
    let join = grid.pixel(14.0 + shift).max(y + 1);
    let root = grid.pixel(10.5);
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

fn apply(image: &mut RgbaImage, inside: &Inside, dy: i32) {
    for &(x, y, coin) in inside {
        let Some(y) = y.checked_add_signed(dy) else {
            continue;
        };
        if let Some(pixel) = image.get_pixel_mut_checked(x, y) {
            *pixel = if coin { BLACK } else { CLEAR };
        }
    }
}

fn torso(grid: &Grid, stage: usize) -> (RgbaImage, Inside) {
    let (left, belly) = BODY;
    let [head, ear, snout] = head();
    let mut image = RgbaImage::new(grid.side, grid.side);
    grid.paint(
        &mut image,
        &[head, ear, snout, Shape::Oval((left, BACK), (30.0, belly))],
        0.0,
    );
    clean(&mut image);
    let inside = hollow(grid, &image, COIN_LEVELS[stage]);
    (image, inside)
}

fn standing(grid: &Grid, (torso, inside): &(RgbaImage, Inside), pose: Pose) -> RgbaImage {
    let (_, belly) = BODY;
    let bob = i32::from(pose.raised);
    let shift = -grid.step * bob as f32;
    let mut image = RgbaImage::new(grid.side, grid.side);

    for (index, (swing, lift)) in pose.feet.into_iter().enumerate() {
        let hip = [11.5, 16.25, 23.5, 28.0][index];
        let root = BACK + (belly - BACK) * 0.65 + shift;
        let foot = grid.ground - (lift as f32 / grid.step).round() as u32;
        let width = match grid.out {
            16 | 20 => 1,
            24 => 2,
            _ if index % 2 == 0 => 3,
            _ => 2,
        };
        let y = grid.pixel(root);
        let mut previous_x = grid.pixel(hip).saturating_sub(width / 2);
        for row in y..=foot {
            let swing_fraction = (row - y) as f32 / (foot - y).max(1) as f32;
            let x = grid
                .pixel(hip + swing * swing_fraction)
                .saturating_sub(width / 2);
            // Keep single-pixel legs joined at the bend.
            let bridge = x.abs_diff(previous_x).saturating_sub(width - 1);
            grid.rect(
                &mut image,
                x.min(previous_x + width - 1),
                row,
                width + bridge,
                1,
                BLACK,
            );
            previous_x = x;
        }
    }
    imageops::overlay(&mut image, torso, 0, -i64::from(bob));
    // Legs start inside the body; keep the hollow and its coins on top.
    apply(&mut image, inside, -bob);
    tail(grid, &mut image, shift, pose.tail);
    face(grid, &mut image, -bob, false);
    image
}

fn exhausted(grid: &Grid) -> RgbaImage {
    let mut image = RgbaImage::new(grid.side, grid.side);
    let shift = (9.0 / grid.step).round() as i32;
    let offset = shift as f32 * grid.step;
    let [head, ear, snout] = head();
    let belly = Shape::Oval((7.5, BACK + 1.0), (29.0, FLOOR + 2.0 - offset));
    grid.paint(&mut image, &[head, ear, snout, belly], offset);
    let hoof = if grid.out >= 24 { 2 } else { 1 };
    let rear = grid.pixel(5.5);
    let front = grid.pixel(25.0);
    grid.rect(
        &mut image,
        rear,
        grid.ground + 1 - hoof,
        grid.pixel(16.0) - rear,
        hoof,
        BLACK,
    );
    grid.rect(
        &mut image,
        front,
        grid.ground - hoof,
        grid.side - 1 - front,
        hoof,
        BLACK,
    );
    clean(&mut image);
    // An exhausted bank is empty.
    let inside = hollow(grid, &image, 0.0);
    apply(&mut image, &inside, 0);
    tail(grid, &mut image, offset, 0.0);
    face(grid, &mut image, shift, true);
    image
}

fn crop(grid: &Grid, image: &RgbaImage) -> RgbaImage {
    let left = (VIEW_LEFT / grid.step).floor() as u32;
    let top = (VIEW_TOP / grid.step).floor() as u32;
    imageops::crop_imm(image, left, top, grid.out, grid.out).to_image()
}

fn frames(side: u32) -> Vec<(String, RgbaImage)> {
    let grid = Grid::new(side);
    let mut frames = Vec::new();
    for stage in 0..COIN_LEVELS.len() {
        let torso = torso(&grid, stage);
        let idle = crop(&grid, &standing(&grid, &torso, IDLE));
        let mut error = idle.clone();
        let width = if side >= 28 { 2 } else { 1 };
        let height = if side >= 28 { 4 } else { 2 };
        let x = side - width - 1;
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
    frames.push(("pig_exhausted".into(), crop(&grid, &exhausted(&grid))));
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
    // 44 px covers 22 points on Retina menu bars.
    for (name, frame) in frames(44) {
        frame.save(mac.join(format!("{name}@2x.png")))?;
    }
    for side in [16, 20, 24, 32] {
        for (name, frame) in frames(side) {
            frame.save(win.join(format!("{name}_{side}.png")))?;
        }
    }
    Ok(())
}
