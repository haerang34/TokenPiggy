#!/usr/bin/env bash
# Installs the latest TokenPiggy release into Applications on macOS.
#   curl -fsSL https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.sh | bash
set -euo pipefail

repo="haerang34/TokenPiggy"
url="https://github.com/$repo/releases/latest/download/TokenPiggy-macOS-universal.dmg"

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "TokenPiggy: this installer is for macOS. On Windows, run install.ps1." >&2
    exit 1
fi

# /Applications is writable for administrators; otherwise use ~/Applications.
destination="/Applications"
if [[ ! -w "$destination" ]]; then
    destination="$HOME/Applications"
    mkdir -p "$destination"
fi
app="$destination/TokenPiggy.app"

work="$(mktemp -d)"
mount="$work/mount"
cleanup() {
    if [[ -d "$mount" ]]; then
        hdiutil detach "$mount" -quiet 2>/dev/null || true
    fi
    rm -rf "$work"
}
trap cleanup EXIT

echo "Downloading TokenPiggy…"
curl -fL --progress-bar -o "$work/TokenPiggy.dmg" "$url"

mkdir "$mount"
hdiutil attach "$work/TokenPiggy.dmg" -nobrowse -readonly -mountpoint "$mount" -quiet

# Quit a running copy so its files can be replaced.
if pgrep -xq tokenpiggy; then
    osascript -e 'quit app "TokenPiggy"' 2>/dev/null || true
    for _ in 1 2 3 4 5; do
        pgrep -xq tokenpiggy || break
        sleep 1
    done
    pkill -x tokenpiggy 2>/dev/null || true
fi

rm -rf "$app"
ditto "$mount/TokenPiggy.app" "$app"
# A download made by curl carries no quarantine flag, but clear it in case a
# browser-downloaded copy was installed here before.
xattr -dr com.apple.quarantine "$app" 2>/dev/null || true

echo "Installed $app"
open "$app"
