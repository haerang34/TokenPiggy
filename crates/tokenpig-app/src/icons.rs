use crate::animator::{Frame, EXHAUSTED_STAGE, RUN_FRAMES};
use anyhow::Result;
use tokenpig_core::config::Theme;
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

const STAGES: usize = EXHAUSTED_STAGE as usize;
const STAGE_FRAMES: usize = RUN_FRAMES + 2;

type Sources = ([[&'static [u8]; STAGE_FRAMES]; STAGES], &'static [u8]);

macro_rules! stage_frames {
    ($prefix:expr, $stage:literal, $suffix:expr) => {
        [
            include_bytes!(concat!($prefix, "pig_s", $stage, "_run_0", $suffix)),
            include_bytes!(concat!($prefix, "pig_s", $stage, "_run_1", $suffix)),
            include_bytes!(concat!($prefix, "pig_s", $stage, "_run_2", $suffix)),
            include_bytes!(concat!($prefix, "pig_s", $stage, "_run_3", $suffix)),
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
const MAC: Sources = tray_frames!("../assets/tray/mac/", "@2x.png");

#[cfg(windows)]
macro_rules! windows_frames {
    ($theme:literal, $size:literal) => {
        tray_frames!(
            concat!("../assets/tray/win/", $theme, "/"),
            concat!("_", $size, ".png")
        )
    };
}

#[cfg(windows)]
const WINDOWS: [Sources; 8] = [
    windows_frames!("light", "16"),
    windows_frames!("light", "20"),
    windows_frames!("light", "24"),
    windows_frames!("light", "32"),
    windows_frames!("dark", "16"),
    windows_frames!("dark", "20"),
    windows_frames!("dark", "24"),
    windows_frames!("dark", "32"),
];

pub struct Icons {
    sets: Vec<Vec<Icon>>,
}

impl Icons {
    pub fn load() -> Result<Self> {
        #[cfg(target_os = "macos")]
        let sources = [MAC];
        #[cfg(windows)]
        let sources = WINDOWS;

        let sets = sources
            .iter()
            .map(|(stages, exhausted)| {
                stages
                    .iter()
                    .flatten()
                    .copied()
                    .chain(std::iter::once(*exhausted))
                    .map(load_frame)
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { sets })
    }

    pub fn frame(&self, style: usize, frame: Frame) -> &Icon {
        let index = match frame {
            Frame::Run { stage, index } => usize::from(stage) * STAGE_FRAMES + index,
            Frame::Idle(stage) => usize::from(stage) * STAGE_FRAMES + RUN_FRAMES,
            Frame::Error(stage) => usize::from(stage) * STAGE_FRAMES + RUN_FRAMES + 1,
            Frame::Exhausted => STAGES * STAGE_FRAMES,
        };
        &self.sets[style][index]
    }
}

#[cfg(target_os = "macos")]
fn load_frame(png: &[u8]) -> Result<Icon> {
    let data = NSData::with_bytes(png);
    let rep = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data)
        .context("Could not load tray frame PNG")?;
    // Materialize the pixels now so the first display of a frame needs no PNG decoding.
    ensure!(
        !rep.bitmapData().is_null(),
        "Could not decode tray frame PNG"
    );
    // The 36×36 px representation covers 18×18 points at Retina scale.
    let size = NSSize::new(18.0, 18.0);
    rep.setSize(size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    image.setTemplate(true);
    Ok(image)
}

#[cfg(windows)]
fn load_frame(png: &[u8]) -> Result<Icon> {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)?.into_rgba8();
    let (width, height) = image.dimensions();
    // Icon owns a shared HICON. Cloning it for set_icon reuses the handle.
    Ok(Icon::from_rgba(image.into_raw(), width, height)?)
}

#[cfg(target_os = "macos")]
pub fn style(_theme: Theme) -> usize {
    0
}

#[cfg(windows)]
pub fn style(theme: Theme) -> usize {
    use std::ptr::null;
    use windows_sys::Win32::UI::{
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        WindowsAndMessaging::FindWindowW,
    };
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let light = match theme {
        Theme::Light => true,
        Theme::Dark => false,
        Theme::Auto => RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme"))
            .is_ok_and(|value| value != 0),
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
    let size = match dpi {
        0..108 => 0,
        108..132 => 1,
        132..168 => 2,
        _ => 3,
    };
    if light {
        size
    } else {
        size + 4
    }
}
