use anyhow::Result;
use image::{Rgba, RgbaImage};
use tokenpiggy_core::model::Vendor;
#[cfg(windows)]
use tray_icon::Icon;
#[cfg(target_os = "macos")]
use {
    anyhow::{ensure, Context},
    objc2::{rc::Retained, AnyThread},
    objc2_app_kit::{NSBitmapImageRep, NSImage},
    objc2_foundation::{NSData, NSSize},
};

#[cfg(target_os = "macos")]
type Icon = Retained<NSImage>;

/// Coin stages before the bank is empty.
pub const EXHAUSTED_STAGE: u8 = 5;
const STAGES: usize = EXHAUSTED_STAGE as usize;
const STAGE_FRAMES: usize = 2;

/// The pose a piggy bank is drawn in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Frame {
    Idle(u8),
    Error(u8),
    Exhausted,
}

impl Frame {
    pub fn new(stage: u8, error: bool) -> Self {
        match (stage, error) {
            (EXHAUSTED_STAGE.., _) => Self::Exhausted,
            (_, true) => Self::Error(stage),
            _ => Self::Idle(stage),
        }
    }
}

type Sources = ([[&'static [u8]; STAGE_FRAMES]; STAGES], &'static [u8]);

macro_rules! stage_frames {
    ($prefix:expr, $stage:literal, $suffix:expr) => {
        [
            include_bytes!(concat!($prefix, "pig_s", $stage, "_idle", $suffix)),
            include_bytes!(concat!($prefix, "pig_s", $stage, "_error", $suffix)),
        ]
    };
}

macro_rules! tray_frames {
    ($prefix:expr, $suffix:expr) => {
        (
            [
                stage_frames!($prefix, "0", $suffix),
                stage_frames!($prefix, "1", $suffix),
                stage_frames!($prefix, "2", $suffix),
                stage_frames!($prefix, "3", $suffix),
                stage_frames!($prefix, "4", $suffix),
            ],
            include_bytes!(concat!($prefix, "pig_exhausted", $suffix)),
        )
    };
}

#[cfg(target_os = "macos")]
const SOURCES: [Sources; 1] = [tray_frames!("../assets/tray/mac/", "@2x.png")];

#[cfg(windows)]
macro_rules! windows_frames {
    ($size:literal) => {
        tray_frames!("../assets/tray/win/", concat!("_", $size, ".png"))
    };
}

#[cfg(windows)]
const SOURCES: [Sources; 4] = [
    windows_frames!("16"),
    windows_frames!("20"),
    windows_frames!("24"),
    windows_frames!("32"),
];

const CLAUDE_ORANGE: [u8; 3] = [240, 133, 38];
const CODEX_BLUE_VIOLET: [u8; 3] = [112, 96, 255];
const RAINBOW: [[u8; 3]; 6] = [
    [235, 64, 52],
    [245, 146, 35],
    [232, 196, 20],
    [56, 176, 74],
    [44, 128, 240],
    [150, 82, 232],
];

/// Paints every visible pixel of a black frame in the vendor's color. Gemini's
/// bank gets horizontal rainbow bands across the pig's height.
fn tint(image: &mut RgbaImage, vendor: Vendor) {
    let rows: Vec<u32> = image
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel[3] != 0)
        .map(|(_, y, _)| y)
        .collect();
    let top = rows.iter().copied().min().unwrap_or(0) as f32;
    let height = (rows.iter().copied().max().unwrap_or(0) as f32 - top + 1.0).max(1.0);
    for (_, y, pixel) in image.enumerate_pixels_mut() {
        if pixel[3] == 0 {
            continue;
        }
        let [r, g, b] = match vendor {
            Vendor::Anthropic => CLAUDE_ORANGE,
            Vendor::OpenAI => CODEX_BLUE_VIOLET,
            Vendor::Google => {
                let position = (y as f32 - top + 0.5) / height;
                let band = (position * RAINBOW.len() as f32).floor();
                RAINBOW[band.clamp(0.0, (RAINBOW.len() - 1) as f32) as usize]
            }
        };
        *pixel = Rgba([r, g, b, pixel[3]]);
    }
}

pub fn vendor_index(vendor: Vendor) -> usize {
    Vendor::ALL
        .iter()
        .position(|candidate| *candidate == vendor)
        .expect("every vendor is listed")
}

pub struct Icons {
    /// Frames by size, then vendor, then frame index.
    sets: Vec<Vec<Vec<Icon>>>,
}

impl Icons {
    pub fn load() -> Result<Self> {
        let sets = SOURCES
            .iter()
            .map(|(stages, exhausted)| {
                let frames = stages
                    .iter()
                    .flatten()
                    .copied()
                    .chain(std::iter::once(*exhausted))
                    .map(|png| {
                        Ok(
                            image::load_from_memory_with_format(png, image::ImageFormat::Png)?
                                .into_rgba8(),
                        )
                    })
                    .collect::<Result<Vec<_>>>()?;
                Vendor::ALL
                    .iter()
                    .map(|vendor| {
                        frames
                            .iter()
                            .map(|frame| {
                                let mut frame = frame.clone();
                                tint(&mut frame, *vendor);
                                load_frame(frame)
                            })
                            .collect::<Result<Vec<_>>>()
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { sets })
    }

    pub fn frame(&self, style: usize, vendor: Vendor, frame: Frame) -> &Icon {
        let index = match frame {
            Frame::Idle(stage) => usize::from(stage) * STAGE_FRAMES,
            Frame::Error(stage) => usize::from(stage) * STAGE_FRAMES + 1,
            Frame::Exhausted => STAGES * STAGE_FRAMES,
        };
        &self.sets[style][vendor_index(vendor)][index]
    }
}

#[cfg(target_os = "macos")]
fn load_frame(frame: RgbaImage) -> Result<Icon> {
    let mut png = Vec::new();
    frame.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    let data = NSData::with_bytes(&png);
    let rep = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data)
        .context("Could not load tray frame PNG")?;
    // Materialize the pixels now so the first display of a frame needs no PNG decoding.
    ensure!(
        !rep.bitmapData().is_null(),
        "Could not decode tray frame PNG"
    );
    // Frames are drawn at Retina scale: 44 px tall covers the 22 point bar.
    let size = NSSize::new(frame.width() as f64 / 2.0, frame.height() as f64 / 2.0);
    rep.setSize(size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    // Colored banks keep their vendor color in light and dark menu bars.
    image.setTemplate(false);
    Ok(image)
}

#[cfg(windows)]
fn load_frame(frame: RgbaImage) -> Result<Icon> {
    let (width, height) = frame.dimensions();
    // Icon owns a shared HICON. Cloning it for set_icon reuses the handle.
    Ok(Icon::from_rgba(frame.into_raw(), width, height)?)
}

#[cfg(target_os = "macos")]
pub fn style() -> usize {
    0
}

/// Picks the frame size for the taskbar's DPI.
#[cfg(windows)]
pub fn style() -> usize {
    use std::ptr::null;
    use windows_sys::Win32::UI::{
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        WindowsAndMessaging::FindWindowW,
    };

    let class: Vec<_> = "Shell_TrayWnd\0".encode_utf16().collect();
    // DPI comes from the primary notification area's taskbar window.
    let dpi = unsafe {
        let window = FindWindowW(class.as_ptr(), null());
        if window.is_null() {
            GetDpiForSystem()
        } else {
            GetDpiForWindow(window)
        }
    };
    match dpi {
        0..108 => 0,
        108..132 => 1,
        132..168 => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_pose_for_stage_and_errors() {
        assert_eq!(Frame::new(0, false), Frame::Idle(0));
        assert_eq!(Frame::new(3, true), Frame::Error(3));
        assert_eq!(Frame::new(5, true), Frame::Exhausted);
        assert_eq!(Frame::new(7, false), Frame::Exhausted);
    }

    #[test]
    fn tints_visible_pixels_and_keeps_transparency() {
        let mut image = RgbaImage::from_pixel(4, 10, Rgba([0, 0, 0, 255]));
        image.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        let mut claude = image.clone();
        tint(&mut claude, Vendor::Anthropic);
        assert_eq!(claude.get_pixel(0, 0)[3], 0);
        assert_eq!(claude.get_pixel(1, 5).0[..3], CLAUDE_ORANGE);

        let mut gemini = image;
        tint(&mut gemini, Vendor::Google);
        assert_eq!(gemini.get_pixel(1, 1).0[..3], RAINBOW[0]);
        assert_eq!(gemini.get_pixel(1, 9).0[..3], RAINBOW[5]);
        assert_ne!(gemini.get_pixel(1, 4), gemini.get_pixel(1, 6));
    }
}
