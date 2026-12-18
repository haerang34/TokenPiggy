# TokenPig

TokenPig is a Rust menu bar app for macOS 12+ and a system tray app for Windows 10/11 x64. The piggy bank runs at a speed based on token usage over the last five minutes. It gets thinner as you use up your subscription limits or daily token budget. Click it for usage by vendor, model, time period, and available subscription limits. The interface follows the system language for English and Korean.

## Build and run

Use stable Rust and the native tools for your platform. On Windows, install the MSVC C++ build tools and Windows SDK.

The release profile preserves symbols in build dependencies to avoid a loader issue with stripped procedural macros on macOS 27 and older Rust toolchains. [Rust issue #157750](https://github.com/rust-lang/rust/issues/157750)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p tokenpig-app
```

For macOS, run `packaging/macos/bundle.sh` to build `target/TokenPig.app`. Add `--universal` for Apple Silicon and Intel together after installing both Rust targets. Add `--dmg` for a disk image. Set `TOKENPIG_CODESIGN_IDENTITY` to sign the bundle using an installed identity. Open the app to start the tray. On Windows, run `packaging/windows/zip.ps1` with PowerShell for a ZIP containing the x64 executable.

To cross-check Windows from a Mac, install the `x86_64-pc-windows-msvc` Rust target and point `TOKENPIG_LLVM_ROOT` at an extracted LLVM-MinGW macOS toolchain. This supplies the C compiler and resource tools for the type check. The Windows release workflow uses the native MSVC toolchain to link and package the executable. [LLVM-MinGW releases](https://github.com/mstorsjo/llvm-mingw/releases)

```sh
PATH="$TOKENPIG_LLVM_ROOT/bin:$PATH" \
  CC_x86_64_pc_windows_msvc="$TOKENPIG_LLVM_ROOT/bin/x86_64-w64-mingw32-clang" \
  AR_x86_64_pc_windows_msvc="$TOKENPIG_LLVM_ROOT/bin/llvm-lib" \
  cargo check -p tokenpig-app --target x86_64-pc-windows-msvc
```

`cargo run -p icongen` regenerates the tray PNGs, the 1024 px app icon, and the multi-resolution ICO and ICNS. The generator produces five body sizes, four running frames per size, idle and error variants, and an exhausted pose. It writes ICNS directly so generation is reproducible across platforms. macOS `iconutil -c iconset` can inspect the result.

## Configuration and data

TokenPig creates `config.toml` on first tray launch. The menu opens the file, reloads it, and can change the display mode, fullness source, provider toggles, and launch at login. Choose Remaining to show the percentage left.

By default, fullness uses whichever is more depleted between the active subscription limits and a daily budget of 2 million tokens. Choose Subscription Limits to prioritize active limits with the budget as a fallback, or Daily Budget to use the budget alone. Set `daily_budget_tokens` in `config.toml` to change the budget, or use `0` to disable it.

| Platform | Config | Cache |
| --- | --- | --- |
| macOS | `~/Library/Application Support/tokenpig/config.toml` | `~/Library/Caches/tokenpig/state.json` |
| Windows | `%APPDATA%\tokenpig\config.toml` | `%LOCALAPPDATA%\tokenpig\state.json` |

Claude Code, Codex CLI, and Gemini CLI are enabled by default. TokenPig reads the configured Claude and Codex session directories and Gemini's legacy `session-*.json` chat files. Gemini CLI versions that use JSONL sessions need a future parser. The application polls local files every five seconds and uses the local calendar for daily and monthly totals. Last seven days includes today and the previous six local calendar days. Totals are limited by the configured lookback. The cache stores local daily aggregates in the time zone used when they were collected. After changing time zones, removing the cache while the app is closed rebuilds the daily totals in the new zone.

The organization APIs are opt-in. Set a key from a terminal and enable the corresponding provider in the menu or config.

```text
tokenpig auth set anthropic
tokenpig auth set openai
tokenpig auth clear anthropic
tokenpig auth clear openai
```

The key is read without echo and saved in the OS credential store. The environment variables `TOKENPIG_ANTHROPIC_ADMIN_KEY` and `TOKENPIG_OPENAI_ADMIN_KEY` take precedence when present. `claude_plan` is an experimental opt-in and uses the existing Claude Code OAuth session. It can become unavailable if Anthropic changes the endpoint or the session expires.

Organization API buckets can lag and be revised. They contribute to usage totals, while the five-minute animation rate uses timestamped local events. API buckets are attributed to the local date containing their start, so UTC daily cost buckets can straddle local midnight. Reported API costs replace estimates for the covered buckets. Local and uncovered API costs use standard model rates with a short-context assumption, and models without a matching price still contribute tokens. Pricing overrides in `config.toml` take precedence over bundled prices. Enabling local and organization sources together adds both, so the totals can include overlapping activity.

`tokenpig dump` is a diagnostic command that writes a fresh local-only snapshot as JSON without opening the tray or updating the cache. The snapshot includes fullness (depletion ratio, stage, and driver) and reports cache reads and reasoning output separately. The displayed token total includes cache reads only when enabled, and reasoning output is already included in output tokens. TokenPig extracts usage metadata from logs and does not collect telemetry.

Set `TOKENPIG_STATE_DIR` to an absolute directory when testing with a separate config, cache, logs, and instance lock. The local provider log paths still follow their usual rules.
