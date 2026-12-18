use crate::{
    animator::{Animator, Frame},
    format,
    i18n::Strings,
    icons::{self, Icons},
};
use anyhow::Result;
use std::time::Instant;
use tokenpig_core::{
    config::{Config, DisplayMode, FullnessSource},
    model::{ProviderId, ProviderStatus, Snapshot, Vendor, VendorSummary},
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
};

const MODES: [DisplayMode; 5] = [
    DisplayMode::Rate,
    DisplayMode::TodayTokens,
    DisplayMode::TodayCost,
    DisplayMode::Remaining,
    DisplayMode::None,
];

const FULLNESS_SOURCES: [FullnessSource; 3] = [
    FullnessSource::Auto,
    FullnessSource::Limits,
    FullnessSource::Budget,
];

#[derive(Clone, Copy)]
pub enum Action {
    Display(DisplayMode),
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

struct VendorRows {
    header: Row,
    month: Row,
    details: Row,
    models: [Row; 3],
    providers: Vec<(ProviderId, Row)>,
}

impl VendorRows {
    fn new(vendor: Vendor) -> Self {
        Self {
            header: Row::new(),
            month: Row::new(),
            details: Row::new(),
            models: std::array::from_fn(|_| Row::new()),
            providers: ProviderId::ALL
                .into_iter()
                .filter(|id| id.vendor() == vendor)
                .map(|id| (id, Row::new()))
                .collect(),
        }
    }

    fn update(
        &mut self,
        menu: &Menu,
        position: &mut usize,
        text: &Strings,
        vendor: Vendor,
        summary: Option<&VendorSummary>,
        snapshot: Option<&Snapshot>,
    ) -> Result<()> {
        let has_usage = summary.is_some_and(|summary| {
            summary.today.tokens > 0
                || summary.today.cache_read > 0
                || summary.today.cost_usd.is_some()
                || summary.this_month.tokens > 0
                || summary.this_month.cache_read > 0
                || summary.this_month.cost_usd.is_some()
        });
        let today = match summary {
            Some(summary) if has_usage => {
                format!("{} {}", text.today, format::totals(&summary.today))
            }
            _ if snapshot.is_none() => text.loading.to_owned(),
            _ => text.no_data.to_owned(),
        };
        self.header.update(
            menu,
            position,
            Some(format!("{}   {today}", text.vendor(vendor))),
        )?;

        self.month.update(
            menu,
            position,
            summary.filter(|_| has_usage).map(|summary| {
                format!("    {} {}", text.month, format::totals(&summary.this_month))
            }),
        )?;

        let details = summary.and_then(|summary| {
            let totals = &summary.today;
            let counts = [
                (text.cache_read, totals.cache_read),
                (text.cache_write, totals.cache_write),
                (text.reasoning, totals.reasoning_output),
            ];
            let details = counts
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .map(|(label, count)| format!("{label} {}", format::compact(count as f64)))
                .collect::<Vec<_>>();
            (!details.is_empty()).then(|| format!("    {}", details.join(" · ")))
        });
        self.details.update(menu, position, details)?;

        for (index, row) in self.models.iter_mut().enumerate() {
            let model = summary.and_then(|summary| summary.top_models.get(index));
            row.update(
                menu,
                position,
                model.map(|model| {
                    let name: String = model
                        .model
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(40)
                        .collect();
                    let name = name.replace('&', "&&");
                    format!("    {name}   {}", format::compact(model.tokens as f64))
                }),
            )?;
        }

        for (id, row) in &mut self.providers {
            let content = summary.and_then(|summary| {
                let provider = summary
                    .providers
                    .iter()
                    .find(|provider| provider.id == *id)?;
                let name = text.provider(*id);
                if let ProviderStatus::Error(reason) = &provider.status {
                    let reason = if *id == ProviderId::ClaudePlan {
                        text.unavailable
                    } else {
                        text.status(reason)
                    };
                    return Some(format!("    {name} — {reason}"));
                }
                if provider.limits.is_empty() || provider.status == ProviderStatus::Disabled {
                    return None;
                }
                let now = snapshot?.updated_at;
                let limits = provider
                    .limits
                    .iter()
                    .map(|limit| format::limit(limit, now, text))
                    .collect::<Vec<_>>()
                    .join(" · ");
                let plan = provider
                    .plan_type
                    .as_ref()
                    .map_or_else(String::new, |plan| format!(" ({plan})"));
                Some(format!("    {name} {limits}{plan}"))
            });
            row.update(menu, position, content)?;
        }
        Ok(())
    }
}

pub struct Tray {
    icon: TrayIcon,
    #[cfg(target_os = "macos")]
    button: Retained<NSStatusBarButton>,
    icons: Icons,
    animator: Animator,
    shown: (usize, Frame),
    icon_style: usize,
    menu: Menu,
    headline: MenuItem,
    fullness_line: MenuItem,
    vendors: [(Vendor, VendorRows); 3],
    display: [(DisplayMode, CheckMenuItem); MODES.len()],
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
        let icon_style = icons::style(config.theme);
        let shown = (icon_style, Frame::Idle(0));
        let menu = Menu::new();
        let headline = MenuItem::new("TokenPig", false, None);
        let fullness_line = MenuItem::new("", false, None);
        menu.append(&headline)?;
        menu.append(&fullness_line)?;
        menu.append(&PredefinedMenuItem::separator())?;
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
        for (_, item) in &actions[..4] {
            menu.append(item)?;
        }
        menu.append(&PredefinedMenuItem::separator())?;
        let version = env!("CARGO_PKG_VERSION");
        let about_label = format!("{} ({version})", text.about);
        menu.append(&PredefinedMenuItem::about(
            Some(&about_label),
            Some(AboutMetadata {
                name: Some("TokenPig".into()),
                version: Some(version.into()),
                ..AboutMetadata::default()
            }),
        ))?;
        menu.append(&actions[4].1)?;

        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(true);
        #[cfg(windows)]
        let builder = builder
            .with_icon(icons.frame(shown.0, shown.1).clone())
            .with_tooltip("TokenPig");
        let icon = builder.build()?;

        #[cfg(target_os = "macos")]
        let button = {
            let button = icon
                .ns_status_item()
                .and_then(|item| item.button(mtm))
                .context("Could not access tray status button")?;
            button.setImagePosition(NSCellImagePosition::ImageLeft);
            button.setImage(Some(icons.frame(shown.0, shown.1)));
            button
        };

        let mut tray = Self {
            icon,
            #[cfg(target_os = "macos")]
            button,
            icons,
            animator: Animator::new(),
            shown,
            icon_style,
            menu,
            headline,
            fullness_line,
            vendors: Vendor::ALL.map(|vendor| (vendor, VendorRows::new(vendor))),
            display,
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
        let mut position = 3;
        for (vendor, rows) in &mut self.vendors {
            let summary = snapshot.and_then(|snapshot| {
                snapshot
                    .by_vendor
                    .iter()
                    .find(|summary| summary.vendor == *vendor)
            });
            rows.update(
                &self.menu,
                &mut position,
                self.text,
                *vendor,
                summary,
                snapshot,
            )?;
        }
        for (mode, item) in &self.display {
            item.set_checked(*mode == config.display);
        }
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

        let rate = snapshot.map_or(0.0, |snapshot| snapshot.rate_tokens_per_min);
        let stage = snapshot.map_or(0, |snapshot| snapshot.fullness.stage);
        let display_rate = format::compact(rate);
        let headline = format!("TokenPig — {display_rate} {}", self.text.rate_unit);
        self.headline.set_text(&headline);
        self.fullness_line.set_text(snapshot.map_or_else(
            || format!("🐷 {}", self.text.loading),
            |snapshot| format::fullness(snapshot, self.text),
        ));

        #[cfg(target_os = "macos")]
        {
            let display = snapshot.and_then(|snapshot| match config.display {
                DisplayMode::Rate => Some(format!("{display_rate}{}", self.text.rate_short)),
                DisplayMode::TodayTokens => Some(format::compact(snapshot.today.tokens as f64)),
                DisplayMode::TodayCost => format::cost(&snapshot.today),
                DisplayMode::Remaining => Some(format::remaining_percent(snapshot.fullness.ratio)),
                DisplayMode::None => None,
            });
            self.icon
                .set_title(Some(display.as_deref().unwrap_or_default()));
        }
        #[cfg(windows)]
        self.icon.set_tooltip(Some(snapshot.map_or_else(
            || "TokenPig".to_owned(),
            |snapshot| {
                format!(
                    "{headline} · {} {}",
                    self.text.remaining,
                    format::remaining_percent(snapshot.fullness.ratio)
                )
            },
        )))?;

        let error = snapshot.is_some_and(|snapshot| {
            snapshot.by_vendor.iter().any(|vendor| {
                vendor.providers.iter().any(|provider| {
                    config.enabled(provider.id)
                        && matches!(provider.status, ProviderStatus::Error(_))
                })
            })
        });
        self.animator.update(stage, rate, error, Instant::now());
        self.refresh_style(config)?;
        Ok(())
    }

    pub fn refresh_style(&mut self, config: &Config) -> Result<()> {
        self.icon_style = icons::style(config.theme);
        self.sync_frame()
    }

    pub fn tick(&mut self, now: Instant) -> Result<()> {
        self.animator.tick(now);
        self.sync_frame()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.animator.deadline()
    }

    fn sync_frame(&mut self) -> Result<()> {
        let selected = (self.icon_style, self.animator.frame());
        if self.shown != selected {
            let frame = self.icons.frame(selected.0, selected.1);
            #[cfg(target_os = "macos")]
            self.button.setImage(Some(frame));
            #[cfg(windows)]
            self.icon.set_icon(Some(frame.clone()))?;
            self.shown = selected;
        }
        Ok(())
    }
}
