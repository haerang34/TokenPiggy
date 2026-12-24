# TokenPiggy

[한국어](README.md) | **English**

TokenPiggy is a Rust menu bar app for macOS 12+ and a system tray app for Windows 10/11 x64. Each vendor has its own piggy bank: orange for Claude, blue-violet for Codex, and rainbow for Gemini. Each bank's coin stack drains as the vendor's subscription limits or the daily token budget are used up, and the bank lies down empty when nothing is left. The number beside a bank is the share of its five-hour window left by default. The menu can switch it to the weekly window, rate, today's tokens or cost, or nothing. By default one bank takes turns between the vendors in use every few seconds (`rotate_seconds`, default 5). The menu can instead show only the vendor closest to its limit, or every vendor in use, up to three. Click a bank to see how much of each five-hour and weekly window is left. Codex reports its windows in its local session logs. Claude's windows need the Claude Plan provider turned on. The interface follows the system language for English and Korean.

## Install

macOS 12 or later:

```sh
curl -fsSL https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.sh | bash
```

Windows 10/11 x64, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.ps1 | iex
```

Both scripts download the latest [release](https://github.com/haerang34/TokenPiggy/releases/latest), install it for the current user, and start the app. Run them again to update. A package downloaded through a browser instead opens with a security prompt the first time, because the builds are not notarized or code signed; see [Opening an unnotarized build on macOS](#opening-an-unnotarized-build-on-macos).

To publish a release, set the version in `Cargo.toml` and `packaging/macos/Info.plist`, then push a matching tag such as `v0.1.2`. The workflow builds both packages and attaches them to the release.

## Build and run

Use stable Rust and the native tools for your platform. On Windows, install the MSVC C++ build tools and Windows SDK.

The release profile preserves symbols in build dependencies to avoid a loader issue with stripped procedural macros on macOS 27 and older Rust toolchains. [Rust issue #157750](https://github.com/rust-lang/rust/issues/157750)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p tokenpiggy-app
```

For macOS, run `packaging/macos/bundle.sh` to build `target/TokenPiggy.app`. Add `--universal` for Apple Silicon and Intel together after installing both Rust targets. Add `--dmg` for `target/TokenPiggy.dmg`, a disk image that installs by dragging TokenPiggy into Applications. Open the app to start the tray.

The bundle is ad-hoc signed by default. Set `TOKENPIGGY_CODESIGN_IDENTITY` to a Developer ID Application identity to sign it for distribution. To notarize as well, set `TOKENPIGGY_NOTARY_PROFILE` to a `notarytool store-credentials` profile, or set `TOKENPIGGY_NOTARY_APPLE_ID`, `TOKENPIGGY_NOTARY_TEAM_ID`, and `TOKENPIGGY_NOTARY_PASSWORD` (an app-specific password). The release workflow does this when the repository secrets `MACOS_CERTIFICATE_P12` (base64), `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_TEAM_ID`, and `APPLE_APP_PASSWORD` are set.

### Opening an unnotarized build on macOS

A downloaded build without a Developer ID and notarization is blocked the first time it opens. Move `TokenPiggy.app` to Applications and open it once. Then open System Settings > Privacy & Security, choose Open Anyway next to the TokenPiggy message, and confirm. Alternatively, remove the download quarantine from a terminal before opening it:

```sh
xattr -dr com.apple.quarantine /Applications/TokenPiggy.app
```

On Windows, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`) and run `packaging/windows/installer.ps1` with PowerShell. It builds `target/TokenPiggy-Windows-x64-Setup.exe`, a per-user installer that needs no administrator rights. It adds a Start menu shortcut and an uninstaller, which also removes the Launch at Login entry. The installer is unsigned, so Windows SmartScreen may ask for confirmation under More info > Run anyway.

To cross-check Windows from a Mac, install the `x86_64-pc-windows-msvc` Rust target and point `TOKENPIGGY_LLVM_ROOT` at an extracted LLVM-MinGW macOS toolchain. This supplies the C compiler and resource tools for the type check. The Windows release workflow uses the native MSVC toolchain to link and package the executable. [LLVM-MinGW releases](https://github.com/mstorsjo/llvm-mingw/releases)

```sh
PATH="$TOKENPIGGY_LLVM_ROOT/bin:$PATH" \
  CC_x86_64_pc_windows_msvc="$TOKENPIGGY_LLVM_ROOT/bin/x86_64-w64-mingw32-clang" \
  AR_x86_64_pc_windows_msvc="$TOKENPIGGY_LLVM_ROOT/bin/llvm-lib" \
  cargo check -p tokenpiggy-app --target x86_64-pc-windows-msvc
```

`cargo run -p icongen` regenerates the tray PNGs, the 1024 px app icon, and the multi-resolution ICO and ICNS. The generator produces a standing pig at five coin levels, error variants, and an empty, exhausted pose, cropped so the pig fills the icon. macOS frames are 22 points. The frames are black masks that the app tints in each vendor's color. It writes ICNS directly so generation is reproducible across platforms. macOS `iconutil -c iconset` can inspect the result.

## Configuration and data

TokenPiggy creates `config.toml` on first tray launch. The menu reloads the file and can change the number beside the bank, how many banks show, the coin basis, provider toggles, and launch at login.

By default, fullness uses whichever is more depleted between the active subscription limits and a daily budget of 2 million tokens. Choose Subscription Limits to prioritize active limits with the budget as a fallback, or Daily Budget to use the budget alone. Set `daily_budget_tokens` in `config.toml` to change the budget, or use `0` to disable it.

| Platform | Config | Cache |
| --- | --- | --- |
| macOS | `~/Library/Application Support/tokenpiggy/config.toml` | `~/Library/Caches/tokenpiggy/state.json` |
| Windows | `%APPDATA%\tokenpiggy\config.toml` | `%LOCALAPPDATA%\tokenpiggy\state.json` |

Claude Code, Codex CLI, and Gemini CLI are enabled by default. TokenPiggy reads the configured Claude and Codex session directories and Gemini's legacy `session-*.json` chat files. Gemini CLI versions that use JSONL sessions need a future parser. The application polls local files every five seconds and uses the local calendar for daily and monthly totals. Last seven days includes today and the previous six local calendar days. Totals are limited by the configured lookback. The cache stores local daily aggregates in the time zone used when they were collected. After changing time zones, removing the cache while the app is closed rebuilds the daily totals in the new zone.

The organization APIs are opt-in. Set a key from a terminal and enable the corresponding provider in the menu or config.

```text
tokenpiggy auth set anthropic
tokenpiggy auth set openai
tokenpiggy auth clear anthropic
tokenpiggy auth clear openai
```

The key is read without echo and saved in the OS credential store. The environment variables `TOKENPIGGY_ANTHROPIC_ADMIN_KEY` and `TOKENPIGGY_OPENAI_ADMIN_KEY` take precedence when present. `claude_plan` is an experimental opt-in and uses the existing Claude Code OAuth session. It can become unavailable if Anthropic changes the endpoint or the session expires.

Organization API buckets can lag and be revised. They contribute to usage totals, while the five-minute rate uses timestamped local events. API buckets are attributed to the local date containing their start, so UTC daily cost buckets can straddle local midnight. Reported API costs replace estimates for the covered buckets. Local and uncovered API costs use standard model rates with a short-context assumption, and models without a matching price still contribute tokens. Pricing overrides in `config.toml` take precedence over bundled prices. Enabling local and organization sources together adds both, so the totals can include overlapping activity.

`tokenpiggy dump` is a diagnostic command that writes a fresh local-only snapshot as JSON without opening the tray or updating the cache. The snapshot includes fullness (depletion ratio, stage, and driver) and reports cache reads and reasoning output separately. The displayed token total includes cache reads only when enabled, and reasoning output is already included in output tokens. TokenPiggy extracts usage metadata from logs and does not collect telemetry.

Set `TOKENPIGGY_STATE_DIR` to an absolute directory when testing with a separate config, cache, logs, and instance lock. The local provider log paths still follow their usual rules.
