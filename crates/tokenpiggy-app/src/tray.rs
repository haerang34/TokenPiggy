use crate::{
    format,
    i18n::Strings,
    icons::{self, Frame, Icons},
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::time::{Duration, Instant};
use tokenpiggy_core::{
    config::{Config, DisplayMode, FullnessSource, PigLayout},
    fullness,
    model::{ProviderId, ProviderStatus, ProviderSummary, Snapshot, Vendor, VendorSummary},
};
use tray_icon::{
    menu::{AboutMetadata, CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu},
    TrayIcon, TrayIconBuilder,
};
#[cfg(target_os = "macos")]
use {
    anyhow::Context,
    objc2::{rc::Retained, MainThreadMarker},
    objc2_app_kit::{NSCellImagePosition, NSStatusBarButton},
    objc2_foundation::NSString,
};

const MODES: [DisplayMode; 6] = [
    DisplayMode::FiveHour,
    DisplayMode::Weekly,
    DisplayMode::Rate,
    DisplayMode::TodayTokens,
    DisplayMode::TodayCost,
    DisplayMode::None,
];

const LAYOUTS: [PigLayout; 3] = [PigLayout::One, PigLayout::Rotate, PigLayout::All];

const FULLNESS_SOURCES: [FullnessSource; 3] = [
    FullnessSource::Auto,
    FullnessSource::Limits,
    FullnessSource::Budget,
];

/// Providers that report subscription windows, in menu order.
const LIMIT_PROVIDERS: [ProviderId; 2] = [ProviderId::ClaudePlan, ProviderId::Codex];

/// The subscription windows shown in the menu: five hours and one week.
const WINDOWS: [u32; 2] = [300, 10_080];

#[derive(Clone, Copy)]
pub enum Action {
    Display(DisplayMode),
    Layout(PigLayout),
    FullnessSource(FullnessSource),
    ToggleProvider(ProviderId),
    ToggleLaunch,
    Refresh,
    OpenConfig,
    OpenLogs,
    Reload,
    Quit,
}

struct Row {
    item: MenuItem,
    text: Option<String>,
}

impl Row {
    fn new() -> Self {
        Self {
            item: MenuItem::new("", false, None),
            text: None,
        }
    }

    fn update(&mut self, menu: &Menu, position: &mut usize, text: Option<String>) -> Result<()> {
        if self.text != text {
            match &text {
                Some(text) => {
                    self.item.set_text(text);
                    if self.text.is_none() {
                        menu.insert(&self.item, *position)?;
                    }
                }
                None => menu.remove(&self.item)?,
            }
            self.text = text;
        }
        *position += usize::from(self.text.is_some());
        Ok(())
    }
}

/// A provider name followed by its five-hour and weekly remaining rows.
struct LimitRows {
    id: ProviderId,
    header: Row,
    windows: [Row; WINDOWS.len()],
}

impl LimitRows {
    fn new(id: ProviderId) -> Self {
        Self {
            id,
            header: Row::new(),
            windows: std::array::from_fn(|_| Row::new()),
        }
    }

    /// Updates the rows and returns whether anything is shown.
    fn update(
        &mut self,
        menu: &Menu,
        position: &mut usize,
        text: &Strings,
        config: &Config,
        snapshot: Option<&Snapshot>,
    ) -> Result<bool> {
        let summary = snapshot.and_then(|snapshot| provider(snapshot, self.id));
        let name = text.vendor(self.id.vendor());
        let enabled = config.enabled(self.id);
        let (header, windows) = match summary.map(|summary| &summary.status) {
            Some(ProviderStatus::Error(reason)) if enabled => (
                Some(format!(
                    "{name} — {}",
                    if self.id == ProviderId::ClaudePlan {
                        text.plan_status(reason)
                    } else {
                        text.status(reason)
                    }
                )),
                [None, None],
            ),
            _ => {
                let rows = WINDOWS.map(|minutes| {
                    let limit = summary?
                        .limits
                        .iter()
                        .find(|limit| limit.window_minutes == minutes)?;
                    Some(format::window_remaining(limit, snapshot?.updated_at, text))
                });
                let header = rows.iter().any(Option::is_some).then(|| name.to_owned());
                (header, rows)
            }
        };
        let shown = header.is_some();
        self.header.update(menu, position, header)?;
        for (row, content) in self.windows.iter_mut().zip(windows) {
            row.update(menu, position, content)?;
        }
        Ok(shown)
    }
}

fn provider(snapshot: &Snapshot, id: ProviderId) -> Option<&ProviderSummary> {
    snapshot
        .by_vendor
        .iter()
        .flat_map(|vendor| &vendor.providers)
        .find(|provider| provider.id == id)
}

/// What one vendor's piggy bank shows.
#[derive(Debug, Clone, PartialEq)]
struct View {
    vendor: Vendor,
    ratio: f64,
    stage: u8,
    error: bool,
    title: Option<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    tooltip: String,
}

impl View {
    fn placeholder(vendor: Vendor) -> Self {
        Self {
            vendor,
            ratio: 0.0,
            stage: 0,
            error: false,
            title: None,
            tooltip: "TokenPiggy".to_owned(),
        }
    }
}

/// The share left of each window across a vendor's enabled providers.
fn windows_left(config: &Config, summary: &VendorSummary, now: DateTime<Utc>) -> [Option<f64>; 2] {
    WINDOWS.map(|minutes| {
        summary
            .providers
            .iter()
            .filter(|provider| config.enabled(provider.id))
            .flat_map(|provider| &provider.limits)
            .filter(|limit| limit.window_minutes == minutes)
            .map(|limit| format::left_percent(limit, now))
            .min_by(f64::total_cmp)
    })
}

fn is_active(config: &Config, summary: &VendorSummary) -> bool {
    summary
        .providers
        .iter()
        .any(|provider| config.enabled(provider.id) && provider.status == ProviderStatus::Ok)
}

/// Which views get a piggy bank, as indexes into `views`.
fn choose(layout: PigLayout, views: &[View], rotation: usize) -> Vec<usize> {
    if views.is_empty() {
        return Vec::new();
    }
    match layout {
        PigLayout::One => {
            // The vendor closest to its limit; the earlier vendor wins ties.
            let mut best = 0;
            for (index, view) in views.iter().enumerate().skip(1) {
                if view.ratio > views[best].ratio {
                    best = index;
                }
            }
            vec![best]
        }
        PigLayout::Rotate => vec![rotation % views.len()],
        PigLayout::All => (0..views.len().min(Vendor::ALL.len())).collect(),
    }
}

struct Pig {
    icon: TrayIcon,
    #[cfg(target_os = "macos")]
    button: Retained<NSStatusBarButton>,
    vendor: Vendor,
    frame: Frame,
    shown: Option<(usize, Vendor, Frame)>,
}

pub struct Tray {
    #[cfg(target_os = "macos")]
    mtm: MainThreadMarker,
    icons: Icons,
    icon_style: usize,
    pigs: Vec<Pig>,
    views: Vec<View>,
    /// The previous coin stage per vendor, so stages do not flicker at a boundary.
    stages: [Option<u8>; 3],
    layout: PigLayout,
    rotate_every: Duration,
    rotation: usize,
    next_rotation: Option<Instant>,
    menu: Menu,
    limits: [LimitRows; LIMIT_PROVIDERS.len()],
    /// Shown when no provider has a window to report.
    empty: Row,
    /// Explains how to see Claude's windows while that provider is off.
    claude_hint: Row,
    display: [(DisplayMode, CheckMenuItem); MODES.len()],
    layouts: [(PigLayout, CheckMenuItem); LAYOUTS.len()],
    rotate_label: u64,
    fullness: [(FullnessSource, MenuItem); FULLNESS_SOURCES.len()],
    selected_source: FullnessSource,
    providers: [(ProviderId, CheckMenuItem); 6],
    launch: CheckMenuItem,
    actions: [(Action, MenuItem); 5],
    text: &'static Strings,
}

impl Tray {
    pub fn new(config: &Config, text: &'static Strings) -> Result<Self> {
        #[cfg(target_os = "macos")]
        let mtm = MainThreadMarker::new().context("Tray must be created on the main thread")?;

        let icons = Icons::load()?;
        let menu = Menu::new();
        // Limit rows are inserted above this separator.
        menu.append(&PredefinedMenuItem::separator())?;

        let display_menu = Submenu::new(text.display, true);
        let display = MODES.map(|mode| {
            (
                mode,
                CheckMenuItem::new(text.mode(mode), true, config.display == mode, None),
            )
        });
        for (_, item) in &display {
            display_menu.append(item)?;
        }
        menu.append(&display_menu)?;

        let layout_menu = Submenu::new(text.pigs, true);
        let layouts = LAYOUTS.map(|layout| {
            (
                layout,
                CheckMenuItem::new(
                    text.layout(layout, config.rotate_seconds),
                    true,
                    config.pigs == layout,
                    None,
                ),
            )
        });
        for (_, item) in &layouts {
            layout_menu.append(item)?;
        }
        menu.append(&layout_menu)?;

        let fullness_menu = Submenu::new(text.fullness_source, true);
        let fullness = FULLNESS_SOURCES.map(|source| {
            (
                source,
                MenuItem::new(
                    text.fullness_option(source, config.fullness_source),
                    true,
                    None,
                ),
            )
        });
        for (_, item) in &fullness {
            fullness_menu.append(item)?;
        }
        menu.append(&fullness_menu)?;

        let providers_menu = Submenu::new(text.providers, true);
        let providers = ProviderId::ALL.map(|id| {
            (
                id,
                CheckMenuItem::new(text.provider(id), true, config.enabled(id), None),
            )
        });
        for (_, item) in &providers {
            providers_menu.append(item)?;
        }
        menu.append(&providers_menu)?;
        let launch = CheckMenuItem::new(text.launch, true, config.launch_at_login, None);
        menu.append(&launch)?;

        let actions = [
            (Action::Refresh, text.refresh),
            (Action::OpenConfig, text.open_config),
            (Action::OpenLogs, text.open_logs),
            (Action::Reload, text.reload),
            (Action::Quit, text.quit),
        ]
        .map(|(action, label)| (action, MenuItem::new(label, true, None)));
        // Opening the config file and the logs folder stay out of the menu.
        for (action, item) in &actions[..4] {
            if !matches!(action, Action::OpenConfig | Action::OpenLogs) {
                menu.append(item)?;
            }
        }
        menu.append(&PredefinedMenuItem::separator())?;
        let version = env!("CARGO_PKG_VERSION");
        let about_label = format!("{} ({version})", text.about);
        menu.append(&PredefinedMenuItem::about(
            Some(&about_label),
            Some(AboutMetadata {
                name: Some("TokenPiggy".into()),
                version: Some(version.into()),
                ..AboutMetadata::default()
            }),
        ))?;
        menu.append(&actions[4].1)?;

        let mut tray = Self {
            #[cfg(target_os = "macos")]
            mtm,
            icons,
            icon_style: icons::style(),
            pigs: Vec::new(),
            views: Vec::new(),
            stages: [None; 3],
            layout: config.pigs,
            rotate_every: Duration::from_secs(config.rotate_seconds),
            rotation: 0,
            next_rotation: None,
            menu,
            limits: LIMIT_PROVIDERS.map(LimitRows::new),
            empty: Row::new(),
            claude_hint: Row::new(),
            display,
            layouts,
            rotate_label: config.rotate_seconds,
            fullness,
            selected_source: config.fullness_source,
            providers,
            launch,
            actions,
            text,
        };
        tray.update(config, None)?;
        Ok(tray)
    }

    pub fn action(&self, id: &MenuId) -> Option<Action> {
        if id == self.launch.id() {
            return Some(Action::ToggleLaunch);
        }
        self.display
            .iter()
            .find(|(_, item)| item.id() == id)
            .map(|(mode, _)| Action::Display(*mode))
            .or_else(|| {
                self.layouts
                    .iter()
                    .find(|(_, item)| item.id() == id)
                    .map(|(layout, _)| Action::Layout(*layout))
            })
            .or_else(|| {
                self.fullness
                    .iter()
                    .find(|(_, item)| item.id() == id)
                    .map(|(source, _)| Action::FullnessSource(*source))
            })
            .or_else(|| {
                self.providers
                    .iter()
                    .find(|(_, item)| item.id() == id)
                    .map(|(id, _)| Action::ToggleProvider(*id))
            })
            .or_else(|| {
                self.actions
                    .iter()
                    .find(|(_, item)| item.id() == id)
                    .map(|(action, _)| *action)
            })
    }

    pub fn update(&mut self, config: &Config, snapshot: Option<&Snapshot>) -> Result<()> {
        self.update_menu(config, snapshot)?;

        self.views = self.views(config, snapshot);
        self.layout = config.pigs;
        self.rotate_every = Duration::from_secs(config.rotate_seconds);
        let now = Instant::now();
        if self.layout == PigLayout::Rotate && self.views.len() > 1 {
            self.next_rotation.get_or_insert(now + self.rotate_every);
        } else {
            self.next_rotation = None;
        }
        self.render()
    }

    fn update_menu(&mut self, config: &Config, snapshot: Option<&Snapshot>) -> Result<()> {
        let mut position = 0;
        let mut any = false;
        for rows in &mut self.limits {
            any |= rows.update(&self.menu, &mut position, self.text, config, snapshot)?;
        }
        let empty = (!any).then(|| match snapshot {
            None => self.text.loading.to_owned(),
            Some(_) => self.text.no_limits.to_owned(),
        });
        self.empty.update(&self.menu, &mut position, empty)?;
        let hint =
            (!config.enabled(ProviderId::ClaudePlan)).then(|| self.text.claude_hint.to_owned());
        self.claude_hint.update(&self.menu, &mut position, hint)?;

        for (mode, item) in &self.display {
            item.set_checked(*mode == config.display);
        }
        for (layout, item) in &self.layouts {
            item.set_checked(*layout == config.pigs);
            if self.rotate_label != config.rotate_seconds {
                item.set_text(self.text.layout(*layout, config.rotate_seconds));
            }
        }
        self.rotate_label = config.rotate_seconds;
        if self.selected_source != config.fullness_source {
            for (source, item) in &self.fullness {
                item.set_text(self.text.fullness_option(*source, config.fullness_source));
            }
            self.selected_source = config.fullness_source;
        }
        for (id, item) in &self.providers {
            item.set_checked(config.enabled(*id));
        }
        self.launch.set_checked(config.launch_at_login);
        Ok(())
    }

    /// One view per vendor in use, in vendor order.
    fn views(&mut self, config: &Config, snapshot: Option<&Snapshot>) -> Vec<View> {
        let Some(snapshot) = snapshot else {
            return Vec::new();
        };
        let mut views = Vec::new();
        for summary in &snapshot.by_vendor {
            if !is_active(config, summary) {
                continue;
            }
            let slot = &mut self.stages[icons::vendor_index(summary.vendor)];
            let fullness = fullness::calculate(
                config,
                summary.today.tokens,
                &summary.providers,
                snapshot.updated_at,
                *slot,
            );
            *slot = Some(fullness.stage);
            let left = windows_left(config, summary, snapshot.updated_at);
            let rate = summary.rate_tokens_per_min;
            let title = match config.display {
                DisplayMode::FiveHour => left[0].map(|left| format!("{left:.0}%")),
                DisplayMode::Weekly => left[1].map(|left| format!("{left:.0}%")),
                DisplayMode::Rate => {
                    Some(format!("{}{}", format::compact(rate), self.text.rate_short))
                }
                DisplayMode::TodayTokens => Some(format::compact(summary.today.tokens as f64)),
                DisplayMode::TodayCost => format::cost(&summary.today),
                DisplayMode::None => None,
            };
            let name = self.text.vendor(summary.vendor);
            let detail = format::windows_summary(left, self.text).or_else(|| title.clone());
            let tooltip = match detail {
                Some(detail) => format!("TokenPiggy · {name}\n{detail}"),
                None => format!("TokenPiggy · {name}"),
            };
            let error = summary.providers.iter().any(|provider| {
                config.enabled(provider.id) && matches!(provider.status, ProviderStatus::Error(_))
            });
            views.push(View {
                vendor: summary.vendor,
                ratio: fullness.ratio,
                stage: fullness.stage,
                error,
                title,
                tooltip,
            });
        }
        views
    }

    /// Shows the chosen views, adding or removing menu bar icons as needed.
    fn render(&mut self) -> Result<()> {
        let views = if self.views.is_empty() {
            vec![View::placeholder(Vendor::Anthropic)]
        } else {
            self.views.clone()
        };
        let picks = choose(self.layout, &views, self.rotation);
        self.pigs.truncate(picks.len());
        while self.pigs.len() < picks.len() {
            let vendor = views[picks[self.pigs.len()]].vendor;
            let pig = self.create_pig(self.pigs.len(), vendor)?;
            self.pigs.push(pig);
        }
        for (pig, &index) in self.pigs.iter_mut().zip(&picks) {
            let view = &views[index];
            pig.vendor = view.vendor;
            pig.frame = Frame::new(view.stage, view.error);
            #[cfg(target_os = "macos")]
            pig.icon
                .set_title(Some(view.title.as_deref().unwrap_or_default()));
            #[cfg(windows)]
            pig.icon.set_tooltip(Some(&view.tooltip))?;
        }
        self.sync_frames()
    }

    fn create_pig(
        &self,
        #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] slot: usize,
        vendor: Vendor,
    ) -> Result<Pig> {
        let frame = Frame::Idle(0);
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(self.menu.clone()))
            .with_menu_on_left_click(true);
        #[cfg(windows)]
        let builder = builder
            .with_icon(self.icons.frame(self.icon_style, vendor, frame).clone())
            .with_tooltip("TokenPiggy");
        let icon = builder.build()?;

        #[cfg(target_os = "macos")]
        let button = {
            let item = icon
                .ns_status_item()
                .context("Could not access tray status item")?;
            // A fixed name per slot lets macOS and menu bar managers such as
            // Hidden Bar remember where each bank sits and whether it shows.
            item.setAutosaveName(Some(&NSString::from_str(&format!("TokenPiggy-{slot}"))));
            let button = item
                .button(self.mtm)
                .context("Could not access tray status button")?;
            button.setImagePosition(NSCellImagePosition::ImageLeft);
            button.setImage(Some(self.icons.frame(self.icon_style, vendor, frame)));
            button
        };
        Ok(Pig {
            icon,
            #[cfg(target_os = "macos")]
            button,
            vendor,
            frame,
            shown: Some((self.icon_style, vendor, frame)),
        })
    }

    /// Re-reads the taskbar DPI after Windows display changes.
    #[cfg(windows)]
    pub fn refresh_style(&mut self) -> Result<()> {
        self.icon_style = icons::style();
        self.sync_frames()
    }

    pub fn tick(&mut self, now: Instant) -> Result<()> {
        if self.next_rotation.is_some_and(|next| now >= next) {
            self.rotation = self.rotation.wrapping_add(1);
            self.next_rotation = Some(now + self.rotate_every);
            self.render()?;
        }
        Ok(())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.next_rotation
    }

    fn sync_frames(&mut self) -> Result<()> {
        for pig in &mut self.pigs {
            let selected = (self.icon_style, pig.vendor, pig.frame);
            if pig.shown != Some(selected) {
                let frame = self.icons.frame(selected.0, selected.1, selected.2);
                #[cfg(target_os = "macos")]
                pig.button.setImage(Some(frame));
                #[cfg(windows)]
                pig.icon.set_icon(Some(frame.clone()))?;
                pig.shown = Some(selected);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(vendor: Vendor, ratio: f64) -> View {
        View {
            ratio,
            ..View::placeholder(vendor)
        }
    }

    #[test]
    fn one_bank_follows_the_vendor_closest_to_its_limit() {
        let views = [
            view(Vendor::Anthropic, 0.3),
            view(Vendor::OpenAI, 0.82),
            view(Vendor::Google, 0.1),
        ];
        assert_eq!(choose(PigLayout::One, &views, 0), [1]);
        let tied = [view(Vendor::Anthropic, 0.5), view(Vendor::OpenAI, 0.5)];
        assert_eq!(choose(PigLayout::One, &tied, 0), [0]);
    }

    #[test]
    fn rotation_cycles_and_all_shows_every_vendor() {
        let views = [view(Vendor::Anthropic, 0.0), view(Vendor::OpenAI, 0.0)];
        assert_eq!(choose(PigLayout::Rotate, &views, 0), [0]);
        assert_eq!(choose(PigLayout::Rotate, &views, 1), [1]);
        assert_eq!(choose(PigLayout::Rotate, &views, 2), [0]);
        assert_eq!(choose(PigLayout::All, &views, 5), [0, 1]);
        assert!(choose(PigLayout::All, &[], 0).is_empty());
    }
}
