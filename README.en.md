# TokenPiggy

[한국어](README.md) | **English**

TokenPiggy shows Claude, Codex, and Gemini usage as piggy banks in the macOS menu bar or Windows system tray. The coins run down as you use up your subscription limits or daily token budget.

By default, TokenPiggy cycles through the services you use and shows the percentage left in each five-hour window. Click a bank to check its five-hour and weekly limits. TokenPiggy reads Codex limits from local session logs. To see Claude limits, turn on **Providers → Claude Plan (experimental)**.

## Install

macOS 12 or later

```sh
curl -fsSL https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.sh | bash
```

Windows 10/11 x64 (PowerShell)

```powershell
irm https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.ps1 | iex
```

Both scripts download the latest [release](https://github.com/haerang34/TokenPiggy/releases/latest), install it for your user account, and start the app. Run the same command again to update.

If Windows SmartScreen blocks the unsigned installer, choose **More info → Run anyway**. If macOS blocks the downloaded app, see [Opening an unnotarized build on macOS](#opening-an-unnotarized-build-on-macos).

### Opening an unnotarized build on macOS

Move `TokenPiggy.app` to Applications and try opening it once. If macOS blocks it, go to **System Settings → Privacy & Security**, choose **Open Anyway** next to the TokenPiggy message, and confirm. You can also remove the download quarantine in a terminal before opening the app.

```sh
xattr -dr com.apple.quarantine /Applications/TokenPiggy.app
```

## Settings and data

TokenPiggy creates `config.toml` the first time it runs. Use **Number** and **Piggy Banks** to change what the number shows and how many banks appear. If you edit the file directly, choose **Reload Config** to apply your changes.

**Coin Basis → Automatic** bases the coin level on whichever is closer to running out: an active subscription limit or the daily budget of 2 million tokens. **Subscription Limits** falls back to the budget when no limits are available, and **Daily Budget** always uses the budget. Change the budget with `daily_budget_tokens` in `config.toml`, or set it to `0` to disable the budget.

| Platform | Config | Cache |
| --- | --- | --- |
| macOS | `~/Library/Application Support/tokenpiggy/config.toml` | `~/Library/Caches/tokenpiggy/state.json` |
| Windows | `%APPDATA%\tokenpiggy\config.toml` | `%LOCALAPPDATA%\tokenpiggy\state.json` |

### Data sources and privacy

Claude Code, Codex CLI, and Gemini CLI are enabled by default. Gemini CLI support covers legacy `session-*.json` chat files. JSONL sessions are still unsupported. TokenPiggy extracts only usage metadata from local logs and collects no telemetry.

`claude_plan` uses your existing Claude Code OAuth session. To use an organization API, set an admin key in a terminal and enable the API under **Providers** or in the config file. Use these commands to set or clear keys.

```text
tokenpiggy auth set anthropic
tokenpiggy auth set openai
tokenpiggy auth clear anthropic
tokenpiggy auth clear openai
```

Keys are hidden as you type and stored in the OS credential store. The environment variables `TOKENPIGGY_ANTHROPIC_ADMIN_KEY` and `TOKENPIGGY_OPENAI_ADMIN_KEY` take precedence when set. Using local logs and organization APIs together may count the same usage twice.

`tokenpiggy dump` prints a local usage snapshot as JSON without opening the app or updating the cache.

## Build from source

Use stable Rust. On Windows, also install the MSVC C++ build tools and Windows SDK.

```sh
cargo build --release -p tokenpiggy-app
```

- To build the macOS app bundle, run `packaging/macos/bundle.sh`. It creates `target/TokenPiggy.app`.
- To build the Windows installer, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`) and run `packaging/windows/installer.ps1` in PowerShell. It creates `target/TokenPiggy-Windows-x64-Setup.exe`.
