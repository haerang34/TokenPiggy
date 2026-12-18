use anyhow::Result;
use image::{imageops, Rgba, RgbaImage};
use std::{fs, path::Path};

use super::{Color, Point};

const GRID: f32 = 36.0;
const BACK: f32 = 9.0;
const FLOOR: f32 = 30.5;
const BLACK: Color = Rgba([0, 0, 0, 255]);
const WHITE: Color = Rgba([255, 255, 255, 255]);
const CLEAR: Color = Rgba([0, 0, 0, 0]);

// Left flank and belly. The back and face are shared by every stage.
const BUILDS: [(f32, f32); 5] = [
    (6.5, 29.0),
    (7.0, 26.75),
    (7.5, 24.5),
    (8.0, 22.25),
    (8.5, 20.0),
];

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
    side: u32,
    step: f32,
    ground: u32,
}

impl Grid {
    fn new(side: u32) -> Self {
        let step = GRID / side as f32;
        Self {
            side,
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
const RUN: [Pose; 4] = [
    Pose {
        raised: false,
        tail: 0.0,
        feet: [(-1.5, 0), (1.2, 2), (1.5, 2), (-1.2, 0)],
    },
    Pose {
        raised: true,
        tail: -0.6,
        feet: [(-0.7, 0), (0.7, 4), (0.7, 0), (-0.7, 4)],
    },
    Pose {
        raised: false,
        tail: 0.0,
        feet: [(1.5, 2), (-1.2, 0), (-1.5, 0), (1.2, 2)],
    },
    Pose {
        raised: true,
        tail: 0.6,
        feet: [(0.7, 4), (-0.7, 0), (-0.7, 4), (0.7, 0)],
    },
];

fn head() -> [Shape; 3] {
    [
        Shape::Oval((18.0, BACK), (32.0, 22.5)),
        Shape::Triangle([(18.5, 11.5), (27.6, 5.5), (25.7, 12.0)]),
        Shape::Rect((28.0, 16.0), (34.75, 21.5)),
    ]
}

fn face(grid: &Grid, image: &mut RgbaImage, dy: i32, asleep: bool) {
    let eye = (grid.pixel(26.5), grid.pixel(13.0).saturating_add_signed(dy));
    if asleep && grid.side >= 24 {
        for (dx, dy) in [(0, 0), (2, 0), (1, 1), (0, 2), (2, 2)] {
            image.put_pixel(eye.0 + dx - 1, eye.1 + dy - 1, CLEAR);
        }
    } else {
        let size = if grid.side >= 32 && !asleep { 2 } else { 1 };
        grid.rect(image, eye.0, eye.1, size, size, CLEAR);
    }
    let nose = grid.pixel(32.0).min(grid.side - 2);
    let y = grid.pixel(18.5).saturating_add_signed(dy);
    if grid.side <= 20 {
        grid.rect(image, nose - 1, y - 1, 3, 3, BLACK);
    }
    grid.rect(image, nose, y, 1, 1, CLEAR);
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

fn torso(grid: &Grid, stage: usize) -> RgbaImage {
    let (left, belly) = BUILDS[stage];
    let [head, ear, snout] = head();
    let mut image = RgbaImage::new(grid.side, grid.side);
    grid.paint(
        &mut image,
        &[head, ear, snout, Shape::Oval((left, BACK), (30.0, belly))],
        0.0,
    );
    clean(&mut image);
    image
}

fn standing(grid: &Grid, torso: &RgbaImage, stage: usize, pose: Pose) -> RgbaImage {
    let (_, belly) = BUILDS[stage];
    let bob = i32::from(pose.raised);
    let shift = -grid.step * bob as f32;
    let mut image = RgbaImage::new(grid.side, grid.side);

    for (index, (swing, lift)) in pose.feet.into_iter().enumerate() {
        let hip = [11.5, 16.25, 23.5, 28.0][index];
        let root = BACK + (belly - BACK) * 0.65 + shift;
        let foot = grid.ground - (lift as f32 / grid.step).round() as u32;
        let width = match grid.side {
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
    clean(&mut image);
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
    let hoof = if grid.side >= 24 { 2 } else { 1 };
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
    tail(grid, &mut image, offset, 0.0);
    face(grid, &mut image, shift, true);
    image
}

fn frames(side: u32) -> Vec<(String, RgbaImage)> {
    let grid = Grid::new(side);
    let mut frames = Vec::new();
    for stage in 0..BUILDS.len() {
        let torso = torso(&grid, stage);
        for (index, pose) in RUN.into_iter().enumerate() {
            frames.push((
                format!("pig_s{stage}_run_{index}"),
                standing(&grid, &torso, stage, pose),
            ));
        }
        let idle = standing(&grid, &torso, stage, IDLE);
        let mut error = idle.clone();
        let width = if side >= 28 { 2 } else { 1 };
        let height = if side >= 28 { 4 } else { 2 };
        let x = side - width - 1;
        grid.rect(&mut error, x, 1, width, height, BLACK);
        grid.rect(&mut error, x, height + 2, width, width, BLACK);
        frames.push((format!("pig_s{stage}_idle"), idle));
        frames.push((format!("pig_s{stage}_error"), error));
    }
    frames.push(("pig_exhausted".into(), exhausted(&grid)));
    frames
}

pub(super) fn save(assets: &Path) -> Result<()> {
    let mac = assets.join("tray/mac");
    let light = assets.join("tray/win/light");
    let dark = assets.join("tray/win/dark");
    for folder in [&mac, &light, &dark] {
        fs::create_dir_all(folder)?;
    }
    for (name, frame) in frames(36) {
        frame.save(mac.join(format!("{name}@2x.png")))?;
    }
    for side in [16, 20, 24, 32] {
        for (name, mut frame) in frames(side) {
            let file = format!("{name}_{side}.png");
            frame.save(light.join(&file))?;
            for pixel in frame.pixels_mut().filter(|pixel| **pixel == BLACK) {
                *pixel = WHITE;
            }
            frame.save(dark.join(file))?;
        }
    }
    Ok(())
}
