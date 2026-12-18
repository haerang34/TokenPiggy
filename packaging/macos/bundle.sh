#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

universal=false
dmg=false
for option in "$@"; do
    case "$option" in
        --universal) universal=true ;;
        --dmg) dmg=true ;;
        *) echo "Usage: $0 [--universal] [--dmg]" >&2; exit 2 ;;
    esac
done

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-12.0}"
export CARGO_TARGET_DIR="$root/target"

mkdir -p target
stage="$(mktemp -d target/.bundle.XXXXXX)"
trap 'rm -rf "$stage"' EXIT

app="$stage/TokenPig.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
binary="$app/Contents/MacOS/tokenpig"

if "$universal"; then
    for target in aarch64-apple-darwin x86_64-apple-darwin; do
        cargo build --locked --release -p tokenpig-app --target "$target"
    done
    lipo -create target/aarch64-apple-darwin/release/tokenpig \
        target/x86_64-apple-darwin/release/tokenpig -output "$binary"
else
    cargo build --locked --release -p tokenpig-app
    install -m 755 target/release/tokenpig "$binary"
fi

install -m 644 packaging/macos/Info.plist "$app/Contents/Info.plist"
install -m 644 crates/tokenpig-app/assets/TokenPig.icns "$app/Contents/Resources/TokenPig.icns"
plutil -lint "$app/Contents/Info.plist"

if [[ -n "${TOKENPIG_CODESIGN_IDENTITY:-}" ]]; then
    codesign --force --options runtime --sign "$TOKENPIG_CODESIGN_IDENTITY" "$app"
    codesign --verify --strict "$app"
fi

if "$dmg"; then
    hdiutil create -volname TokenPig -srcfolder "$app" -format UDZO -ov target/TokenPig.dmg
fi

if [[ -e target/TokenPig.app || -L target/TokenPig.app ]]; then
    mv target/TokenPig.app "$stage/previous.app"
fi
if ! mv "$app" target/TokenPig.app; then
    if [[ -e "$stage/previous.app" || -L "$stage/previous.app" ]]; then
        mv "$stage/previous.app" target/TokenPig.app
    fi
    exit 1
fi
echo "Built target/TokenPig.app"
