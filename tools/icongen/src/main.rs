use anyhow::Result;
use icns::{IconFamily, IconType, Image as IcnsImage, PixelFormat};
use ico::{IconDir, IconDirEntry, IconImage, ResourceType};
use image::{imageops, Rgba, RgbaImage};
use std::fs::File;
use std::path::Path;

type Point = (f32, f32);
type Color = Rgba<u8>;

mod tray;

struct Canvas {
    image: RgbaImage,
    step: f32,
}

impl Canvas {
    fn new(side: u32, grid: f32) -> Self {
        Self {
            image: RgbaImage::new(side, side),
            step: grid / side as f32,
        }
    }

    fn paint(&mut self, color: Color, mut covers: impl FnMut(Point) -> bool) {
        for (x, y, pixel) in self.image.enumerate_pixels_mut() {
            if covers(((x as f32 + 0.5) * self.step, (y as f32 + 0.5) * self.step)) {
                *pixel = color;
            }
        }
    }

    fn ellipse(&mut self, center: Point, radii: Point, color: Color) {
        self.paint(color, |(x, y)| {
            ((x - center.0) / radii.0).powi(2) + ((y - center.1) / radii.1).powi(2) <= 1.0
        });
    }

    fn polygon(&mut self, points: &[Point], color: Color) {
        self.paint(color, |(x, y)| {
            points
                .iter()
                .zip(points.iter().cycle().skip(1))
                .filter(|&(&(ax, ay), &(bx, by))| {
                    (ay > y) != (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay)
                })
                .count()
                % 2
                != 0
        });
    }

    fn stroke(&mut self, points: &[Point], width: f32, color: Color) {
        let radius_squared = (width / 2.0).powi(2);
        self.paint(color, |(x, y)| {
            points.windows(2).any(|pair| {
                let [(ax, ay), (bx, by)] = [pair[0], pair[1]];
                let (dx, dy) = (bx - ax, by - ay);
                let distance = ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy);
                let t = distance.clamp(0.0, 1.0);
                (x - ax - t * dx).powi(2) + (y - ay - t * dy).powi(2) <= radius_squared
            })
        });
    }
}

fn app_icon() -> RgbaImage {
    let mut canvas = Canvas::new(512, 64.0);
    let navy = Rgba([42, 37, 60, 255]);
    let twilight = Rgba([55, 46, 75, 255]);
    let outline = Rgba([178, 66, 112, 255]);
    let shade = Rgba([224, 93, 139, 255]);
    let body = Rgba([245, 131, 169, 255]);
    let light = Rgba([255, 162, 191, 255]);
    let gleam = Rgba([255, 194, 213, 255]);
    let facial = Rgba([112, 43, 77, 255]);
    let gold_edge = Rgba([192, 118, 43, 255]);
    let gold = Rgba([248, 184, 65, 255]);
    let gold_light = Rgba([255, 222, 121, 255]);

    // Rounded app tile with a separate backdrop behind the pig.
    canvas.paint(navy, |(x, y)| {
        let dx = (x - 32.0).abs() - 19.0;
        let dy = (y - 32.0).abs() - 19.0;
        dx.max(0.0).powi(2) + dy.max(0.0).powi(2) < 12.0_f32.powi(2)
    });
    canvas.ellipse((31.0, 29.0), (24.0, 23.0), twilight);
    canvas.ellipse((32.0, 52.0), (23.0, 3.0), Rgba([32, 27, 47, 255]));

    canvas.stroke(
        &[
            (14.0, 37.5),
            (9.5, 35.0),
            (7.0, 32.0),
            (7.0, 29.0),
            (9.0, 27.5),
            (11.0, 28.5),
            (11.0, 31.2),
            (9.0, 33.0),
            (5.5, 33.0),
        ],
        2.4,
        shade,
    );
    for x in [18.0, 23.0, 39.0, 44.0] {
        let start_y = if x == 18.0 || x == 44.0 { 44.0 } else { 46.5 };
        canvas.stroke(&[(x, start_y), (x - 1.0, 51.0)], 4.8, outline);
        canvas.stroke(&[(x - 0.15, start_y), (x - 1.1, 50.25)], 3.3, shade);
    }
    canvas.ellipse((29.0, 37.0), (19.5, 14.5), outline);
    canvas.ellipse((29.0, 36.5), (18.7, 13.7), shade);
    canvas.ellipse((28.7, 34.8), (18.0, 11.8), body);
    canvas.ellipse((23.5, 30.9), (9.0, 6.3), light);

    canvas.polygon(
        &[
            (35.5, 29.0),
            (36.0, 19.5),
            (38.0, 19.0),
            (45.0, 25.7),
            (47.8, 20.8),
            (50.7, 21.3),
            (52.6, 30.0),
            (32.5, 36.0),
        ],
        outline,
    );
    canvas.ellipse((44.0, 37.0), (12.5, 11.3), outline);
    canvas.ellipse((44.0, 36.3), (11.9, 10.4), body);
    canvas.polygon(
        &[
            (33.5, 35.0),
            (36.8, 20.4),
            (38.0, 20.2),
            (45.5, 27.8),
            (48.1, 22.3),
            (50.0, 22.5),
            (52.1, 32.8),
        ],
        body,
    );
    canvas.polygon(&[(36.5, 29.8), (37.6, 22.6), (42.0, 27.9)], shade);
    canvas.ellipse((51.8, 38.1), (7.2, 6.1), outline);
    canvas.ellipse((52.1, 37.8), (6.4, 5.2), light);
    canvas.ellipse((50.35, 38.0), (0.85, 1.3), facial);
    canvas.ellipse((54.65, 37.4), (0.85, 1.3), facial);
    canvas.ellipse((42.3, 33.0), (1.4, 1.6), facial);
    canvas.ellipse((42.0, 32.5), (0.4, 0.45), gleam);
    canvas.ellipse((40.5, 38.9), (1.9, 1.1), shade);

    // A gold coin overlaps the dark slot in the piggy bank's back.
    canvas.stroke(&[(20.7, 25.7), (31.0, 25.7)], 2.4, shade);
    canvas.stroke(&[(21.0, 25.05), (30.7, 25.05)], 1.3, facial);
    canvas.paint(gold_edge, |(x, y)| {
        y < 25.2 && ((x - 25.9) / 6.3).powi(2) + ((y - 19.5) / 7.2).powi(2) <= 1.0
    });
    canvas.paint(gold, |(x, y)| {
        y < 25.2 && ((x - 25.3) / 5.3).powi(2) + ((y - 19.2) / 6.3).powi(2) <= 1.0
    });
    canvas.paint(gold_light, |(x, y)| {
        y < 25.2 && ((x - 24.9) / 4.0).powi(2) + ((y - 18.8) / 4.9).powi(2) <= 1.0
    });
    canvas.stroke(&[(25.1, 16.0), (25.1, 21.6)], 1.0, gold_edge);
    canvas.stroke(&[(23.9, 17.3), (25.1, 16.0)], 1.0, gold_edge);
    canvas.ellipse((17.6, 16.5), (0.75, 0.75), gold_light);
    canvas.ellipse((34.1, 12.8), (0.7, 0.7), gold_light);
    canvas.image
}

fn save_app(assets: &Path) -> Result<()> {
    let app = app_icon();
    let sized = |side| imageops::resize(&app, side, side, imageops::FilterType::Lanczos3);
    sized(1024).save(assets.join("TokenPiggy.png"))?;
    let mut ico = IconDir::new(ResourceType::Icon);
    for side in [16, 20, 24, 32, 48, 64, 128, 256] {
        ico.add_entry(IconDirEntry::encode(&IconImage::from_rgba_data(
            side,
            side,
            sized(side).into_raw(),
        ))?);
    }
    ico.write(File::create(assets.join("TokenPiggy.ico"))?)?;
    let mut icns = IconFamily::new();
    for side in [16, 32, 128, 256, 512] {
        for scale in [1, 2] {
            let pixels = side * scale;
            let image =
                IcnsImage::from_data(PixelFormat::RGBA, pixels, pixels, sized(pixels).into_raw())?;
            let format = IconType::from_pixel_size_and_density(pixels, pixels, scale)
                .expect("standard macOS icon size");
            icns.add_icon_with_type(&image, format)?;
        }
    }
    icns.write(File::create(assets.join("TokenPiggy.icns"))?)?;
    Ok(())
}

fn main() -> Result<()> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/tokenpiggy-app/assets");
    let assets = assets.canonicalize()?;
    tray::save(&assets)?;
    save_app(&assets)?;
    Ok(())
}
