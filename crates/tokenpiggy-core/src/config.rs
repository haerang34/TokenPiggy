use crate::{model::ProviderId, pricing::Price};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMode {
    /// Share of the five-hour subscription window left.
    #[default]
    #[serde(alias = "remaining")]
    FiveHour,
    /// Share of the weekly subscription window left.
    Weekly,
    Rate,
    TodayTokens,
    TodayCost,
    None,
}

/// How many piggy banks the menu bar shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PigLayout {
    /// One bank for the vendor closest to its limit.
    One,
    /// One bank that cycles through the vendors.
    #[default]
    Rotate,
    /// One bank per vendor, up to three.
    All,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullnessSource {
    #[default]
    Auto,
    Limits,
    Budget,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub display: DisplayMode,
    pub pigs: PigLayout,
    /// Seconds each vendor stays on screen when the banks rotate.
    pub rotate_seconds: u64,
    pub fullness_source: FullnessSource,
    pub daily_budget_tokens: u64,
    pub count_cache_reads: bool,
    pub lookback_days: u32,
    pub launch_at_login: bool,
    pub theme: Theme,
    pub providers: BTreeMap<ProviderId, ProviderConfig>,
    pub pricing_overrides: BTreeMap<String, Price>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            display: DisplayMode::FiveHour,
            pigs: PigLayout::Rotate,
            rotate_seconds: 5,
            fullness_source: FullnessSource::Auto,
            daily_budget_tokens: 2_000_000,
            count_cache_reads: false,
            lookback_days: 30,
            launch_at_login: false,
            theme: Theme::Auto,
            providers: ProviderId::ALL
                .into_iter()
                .map(|id| {
                    (
                        id,
                        ProviderConfig {
                            enabled: id.is_local(),
                        },
                    )
                })
                .collect(),
            pricing_overrides: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("configuration directory unavailable")?
            .join("tokenpiggy/config.toml"))
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&Self::path()?)
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let config = Self::default();
                config.save_to(path)?;
                Ok(config)
            }
            Err(error) => Err(error).context("could not read config.toml"),
        }
    }

    pub fn load_read_only(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).context("could not read config.toml"),
        }
    }

    fn parse(text: &str) -> Result<Self> {
        // TOML diagnostics include their input. Keep the contents out of logs and errors.
        let mut config: Self = toml::from_str(text).map_err(|_| anyhow!("invalid config.toml"))?;
        config.validate()?;
        for (id, provider) in Self::default().providers {
            config.providers.entry(id).or_insert(provider);
        }
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        anyhow::ensure!(self.lookback_days > 0, "lookback_days must be positive");
        anyhow::ensure!(
            (1..=3600).contains(&self.rotate_seconds),
            "rotate_seconds must be between 1 and 3600"
        );
        anyhow::ensure!(
            self.pricing_overrides
                .iter()
                .all(|(prefix, price)| !prefix.is_empty() && price.is_valid()),
            "pricing overrides require a nonempty prefix and finite nonnegative prices"
        );
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path()?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let text = toml::to_string_pretty(self).context("could not encode config.toml")?;
        atomic_write(path, text.as_bytes()).context("could not write config.toml")
    }

    pub fn enabled(&self, id: ProviderId) -> bool {
        self.providers
            .get(&id)
            .map_or(id.is_local(), |provider| provider.enabled)
    }

    pub fn set_enabled(&mut self, id: ProviderId, enabled: bool) {
        self.providers.insert(id, ProviderConfig { enabled });
    }
}

pub(crate) fn atomic_write(path: &Path, contents: &[u8]) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let (temp, mut file) = loop {
        let temp = parent.join(format!(
            ".tokenpiggy-{}-{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        match options.open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let written = file.write_all(contents).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
pub(crate) fn test_dir() -> tempfile::TempDir {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    fs::create_dir_all(&target).unwrap();
    tempfile::tempdir_in(target).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_and_explicit_provider_overrides_round_trip() {
        let dir = test_dir();
        let path = dir.path().join("config.toml");
        assert!(Config::load_read_only(&path)
            .unwrap()
            .enabled(ProviderId::Codex));
        assert!(!path.exists());

        let default = Config::load_from(&path).unwrap();
        assert_eq!(default.lookback_days, 30);
        assert_eq!(default.fullness_source, FullnessSource::Auto);
        assert_eq!(default.daily_budget_tokens, 2_000_000);
        assert!(!default.enabled(ProviderId::OpenAiApi));
        assert!(path.exists());

        fs::write(&path, "[providers.openai_api]\nenabled = true\n").unwrap();
        let mut config = Config::load_from(&path).unwrap();
        assert!(config.enabled(ProviderId::OpenAiApi));
        assert!(config.enabled(ProviderId::ClaudeCode));
        assert_eq!(config.fullness_source, FullnessSource::Auto);
        assert_eq!(config.daily_budget_tokens, 2_000_000);
        config.set_enabled(ProviderId::Codex, false);
        config.save_to(&path).unwrap();
        let config = Config::load_from(&path).unwrap();
        assert!(!config.enabled(ProviderId::Codex));
        assert!(config.enabled(ProviderId::OpenAiApi));
    }

    #[test]
    fn fullness_settings_and_remaining_display_round_trip() {
        let config = Config::parse(
            "display = \"remaining\"\nfullness_source = \"limits\"\ndaily_budget_tokens = 0",
        )
        .unwrap();
        // Configs from before the five-hour and weekly modes keep working.
        assert_eq!(config.display, DisplayMode::FiveHour);
        assert_eq!(config.pigs, PigLayout::Rotate);
        assert_eq!(config.rotate_seconds, 5);
        assert_eq!(config.fullness_source, FullnessSource::Limits);
        assert_eq!(config.daily_budget_tokens, 0);
        let serialized = toml::to_string_pretty(&config).unwrap();
        assert!(serialized.contains("display = \"five_hour\""));
        assert!(serialized.contains("pigs = \"rotate\""));
        assert!(serialized.contains("fullness_source = \"limits\""));
        assert!(serialized.contains("daily_budget_tokens = 0"));
    }

    #[test]
    fn rotation_settings_round_trip_and_reject_zero() {
        let config = Config::parse("pigs = \"one\"\nrotate_seconds = 8").unwrap();
        assert_eq!(config.pigs, PigLayout::One);
        assert_eq!(config.rotate_seconds, 8);
        assert!(Config::parse("rotate_seconds = 0").is_err());
    }

    #[test]
    fn parse_failure_does_not_echo_source() {
        let error = Config::parse("display = \"private-value\"").unwrap_err();
        assert_eq!(error.to_string(), "invalid config.toml");
    }
}
