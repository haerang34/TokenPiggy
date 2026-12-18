use anyhow::{bail, Context, Result};
use std::{
    env,
    ffi::OsString,
    io::{self, IsTerminal},
    path::PathBuf,
};
use tokenpiggy_core::{config::Config, model::ProviderId, runtime, secrets};

pub fn run(args: &[OsString]) -> Result<()> {
    match args {
        [command] if command == "dump" => dump(),
        [command] if command == "--version" || command == "-V" => {
            println!("TokenPiggy {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [command] if command == "--help" || command == "-h" => {
            print_help();
            Ok(())
        }
        [command, action, provider] if command == "auth" => {
            let provider = match provider.to_str() {
                Some("anthropic") => ProviderId::AnthropicApi,
                Some("openai") => ProviderId::OpenAiApi,
                _ => bail!("choose anthropic or openai"),
            };
            match action.to_str() {
                Some("set") => {
                    let stdin = io::stdin();
                    let key = if stdin.is_terminal() {
                        rpassword::prompt_password("Admin API key: ")
                    } else {
                        rpassword::read_password_with_config(
                            rpassword::ConfigBuilder::new().input_reader(stdin).build(),
                        )
                    }
                    .context("could not read the key from the terminal")?;
                    secrets::set(provider, key.trim())?;
                    println!("Credential saved.");
                }
                Some("clear") => {
                    secrets::clear(provider)?;
                    println!("Credential cleared.");
                }
                _ => bail!("usage: tokenpiggy auth <set|clear> <anthropic|openai>"),
            }
            Ok(())
        }
        _ => bail!("run tokenpiggy --help for usage"),
    }
}

pub fn state_override() -> Option<PathBuf> {
    env::var_os("TOKENPIGGY_STATE_DIR")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

fn dump() -> Result<()> {
    let path = match state_override() {
        Some(root) => root.join("config.toml"),
        None => Config::path()?,
    };
    let mut config = Config::load_read_only(&path)?;
    for id in ProviderId::ALL.into_iter().filter(|id| !id.is_local()) {
        config.set_enabled(id, false);
    }
    let home = dirs::home_dir().context("home directory unavailable")?;
    let snapshot = tokio::runtime::Runtime::new()?.block_on(runtime::dump(&config, &home));
    let stdout = io::stdout();
    let mut output = stdout.lock();
    serde_json::to_writer_pretty(&mut output, &snapshot)?;
    use io::Write;
    writeln!(output)?;
    Ok(())
}

fn print_help() {
    println!(
        "TokenPiggy {}\n\n  tokenpiggy\n  tokenpiggy auth set <anthropic|openai>\n  tokenpiggy auth clear <anthropic|openai>",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(windows)]
pub fn attach_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    // The GUI subsystem does not inherit an interactive console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[cfg(not(windows))]
pub fn attach_console() {}
