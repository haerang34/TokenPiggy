use crate::{
    cli,
    i18n::Strings,
    tray::{Action, Tray},
};
use anyhow::{anyhow, Context, Result};
use auto_launch::AutoLaunch;
use fs4::fs_std::FileExt;
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
};
use tokenpiggy_core::{config::Config, model::Snapshot, runtime::Worker, store::Store};
use tracing_appender::{non_blocking::WorkerGuard, rolling::Rotation};
use tray_icon::menu::{MenuEvent, MenuId};

enum UserEvent {
    Snapshot(Arc<Snapshot>),
    Menu(MenuId),
    #[cfg(windows)]
    TrayAppearance,
}

struct Paths {
    config: PathBuf,
    cache: PathBuf,
    logs: PathBuf,
    lock: PathBuf,
    isolated: bool,
}

impl Paths {
    fn discover() -> Result<Self> {
        if let Some(root) = cli::state_override() {
            return Ok(Self {
                config: root.join("config.toml"),
                cache: root.join("state.json"),
                logs: root.join("logs"),
                lock: root.join("instance.lock"),
                isolated: true,
            });
        }
        let config = Config::path()?;
        let lock = config.with_file_name("instance.lock");
        let logs = dirs::data_local_dir()
            .context("data directory unavailable")?
            .join("tokenpiggy/logs");
        Ok(Self {
            config,
            cache: Store::cache_path()?,
            logs,
            lock,
            isolated: false,
        })
    }

    fn lock(&self) -> Result<Option<File>> {
        if let Some(parent) = self.lock.parent() {
            fs::create_dir_all(parent)?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.lock)?;
        Ok(FileExt::try_lock_exclusive(&lock)?.then_some(lock))
    }

    fn logs(&self) -> Result<WorkerGuard> {
        fs::create_dir_all(&self.logs)?;
        let appender = tracing_appender::rolling::Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix("tokenpiggy")
            .filename_suffix("log")
            .max_log_files(7)
            .build(&self.logs)?;
        let (writer, guard) = tracing_appender::non_blocking(appender);
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(writer)
            .try_init()
            .map_err(|_| anyhow!("could not start file logging"))?;
        Ok(guard)
    }
}

struct App {
    paths: Paths,
    config: Config,
    snapshot: Option<Arc<Snapshot>>,
    worker: Worker,
}

impl App {
    fn action(&mut self, action: Action) -> Result<()> {
        let mut updated = self.config.clone();
        match action {
            Action::Display(mode) => updated.display = mode,
            Action::Layout(layout) => updated.pigs = layout,
            Action::FullnessSource(source) => updated.fullness_source = source,
            Action::ToggleProvider(id) => updated.set_enabled(id, !updated.enabled(id)),
            Action::ToggleLaunch => updated.launch_at_login = !updated.launch_at_login,
            Action::Refresh => {
                self.worker.refresh();
                return Ok(());
            }
            Action::OpenConfig => {
                opener::open(&self.paths.config)?;
                return Ok(());
            }
            Action::OpenLogs => {
                opener::open(&self.paths.logs)?;
                return Ok(());
            }
            Action::Reload => {
                updated = Config::load_from(&self.paths.config)?;
                self.update_launch(&updated)?;
                self.apply_config(updated);
                self.worker.refresh();
                return Ok(());
            }
            Action::Quit => return Ok(()),
        }
        self.update_launch(&updated)?;
        if let Err(error) = updated.save_to(&self.paths.config) {
            if updated.launch_at_login != self.config.launch_at_login
                && !self.paths.isolated
                && set_login(self.config.launch_at_login).is_err()
            {
                tracing::warn!("Could not restore login setting");
            }
            return Err(error);
        }
        self.apply_config(updated);
        Ok(())
    }

    fn update_launch(&self, updated: &Config) -> Result<()> {
        if !self.paths.isolated && updated.launch_at_login != self.config.launch_at_login {
            set_login(updated.launch_at_login)?;
        }
        Ok(())
    }

    fn apply_config(&mut self, config: Config) {
        self.worker.configure(config.clone());
        self.config = config;
    }
}

pub fn run() -> Result<()> {
    let paths = Paths::discover()?;
    let Some(_instance) = paths.lock()? else {
        return Ok(());
    };
    let _logs = paths.logs()?;
    let config = Config::load_from(&paths.config)?;
    if !paths.isolated && set_login(config.launch_at_login).is_err() {
        tracing::warn!("Could not apply launch at login setting");
    }
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        event_loop.set_activate_ignoring_other_apps(false);
    }
    let menu_proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = menu_proxy.send_event(UserEvent::Menu(event.id));
    }));
    #[cfg(windows)]
    {
        let tray_proxy = event_loop.create_proxy();
        tray_icon::TrayIconEvent::set_event_handler(Some(
            move |event: tray_icon::TrayIconEvent| {
                if matches!(
                    event,
                    tray_icon::TrayIconEvent::Enter { .. } | tray_icon::TrayIconEvent::Click { .. }
                ) {
                    let _ = tray_proxy.send_event(UserEvent::TrayAppearance);
                }
            },
        ));
    }

    let snapshot_proxy = event_loop.create_proxy();
    let home = dirs::home_dir().context("home directory unavailable")?;
    let worker = Worker::start(config.clone(), home, paths.cache.clone(), move |snapshot| {
        let _ = snapshot_proxy.send_event(UserEvent::Snapshot(snapshot));
    })?;
    let mut app = App {
        config,
        paths,
        snapshot: None,
        worker,
    };
    let mut tray = None;
    let mut startup_error = None;

    event_loop.run_return(|event, _, control| {
        match event {
            Event::NewEvents(StartCause::Init) => match Tray::new(&app.config, Strings::system()) {
                Ok(new_tray) => {
                    tray = Some(new_tray);
                    tracing::info!("Tray started");
                }
                Err(error) => {
                    tracing::error!("Could not create tray");
                    startup_error = Some(error);
                    *control = ControlFlow::Exit;
                    return;
                }
            },
            Event::UserEvent(UserEvent::Snapshot(snapshot)) => {
                app.snapshot = Some(snapshot);
                if let Some(tray) = &mut tray {
                    report(tray.update(&app.config, app.snapshot.as_deref()));
                }
            }
            Event::UserEvent(UserEvent::Menu(id)) => {
                if let Some(tray) = &mut tray {
                    if let Some(action) = tray.action(&id) {
                        if matches!(action, Action::Quit) {
                            *control = ControlFlow::Exit;
                            return;
                        }
                        if app.action(action).is_err() {
                            tracing::warn!("Could not complete menu action");
                        }
                        report(tray.update(&app.config, app.snapshot.as_deref()));
                    }
                }
            }
            #[cfg(windows)]
            Event::UserEvent(UserEvent::TrayAppearance) => {
                if let Some(tray) = &mut tray {
                    report(tray.refresh_style());
                }
            }
            Event::MainEventsCleared => {
                if let Some(tray) = &mut tray {
                    report(tray.tick(Instant::now()));
                }
            }
            _ => {}
        }
        *control = tray
            .as_ref()
            .and_then(Tray::deadline)
            .map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
    });

    drop(tray);
    app.worker.stop();
    startup_error.map_or(Ok(()), Err)
}

fn report(result: Result<()>) {
    if result.is_err() {
        tracing::warn!("Could not update tray");
    }
}

fn set_login(enabled: bool) -> Result<()> {
    let executable = std::env::current_exe()?;
    let launch = login_item(&executable)?;
    if enabled {
        launch.enable()?;
    } else if launch.is_enabled()? {
        match launch.disable() {
            Ok(()) => {}
            Err(auto_launch::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn login_item(executable: &Path) -> Result<AutoLaunch> {
    let bundle = executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"));
    let path = bundle.unwrap_or(executable);
    let path = path
        .to_str()
        .context("startup path is not valid Unicode")?
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let (command, args) = if bundle.is_some() {
        ("/usr/bin/open", vec!["-a", &path])
    } else {
        ("/usr/bin/env", vec![path.as_str()])
    };
    Ok(AutoLaunch::new("dev.tokenpiggy.app", command, true, &args))
}

#[cfg(windows)]
fn login_item(executable: &Path) -> Result<AutoLaunch> {
    let path = executable
        .to_str()
        .context("startup path is not valid Unicode")?;
    Ok(AutoLaunch::new(
        "TokenPiggy",
        &format!("\"{path}\""),
        &[] as &[&str],
    ))
}
