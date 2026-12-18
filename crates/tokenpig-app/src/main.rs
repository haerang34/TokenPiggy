#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(target_os = "macos", windows))]
mod animator;
#[cfg(any(target_os = "macos", windows))]
mod app;
mod cli;
#[cfg(any(target_os = "macos", windows))]
mod format;
#[cfg(any(target_os = "macos", windows))]
mod i18n;
#[cfg(any(target_os = "macos", windows))]
mod icons;
#[cfg(any(target_os = "macos", windows))]
mod tray;

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let result = if args.is_empty() {
        launch()
    } else {
        cli::attach_console();
        cli::run(&args)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("TokenPig: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
fn launch() -> anyhow::Result<()> {
    app::run()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn launch() -> anyhow::Result<()> {
    anyhow::bail!("the tray is available on macOS and Windows")
}
