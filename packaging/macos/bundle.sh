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

app="$stage/TokenPiggy.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
binary="$app/Contents/MacOS/tokenpiggy"

if "$universal"; then
    for target in aarch64-apple-darwin x86_64-apple-darwin; do
        cargo build --locked --release -p tokenpiggy-app --target "$target"
    done
    lipo -create target/aarch64-apple-darwin/release/tokenpiggy \
        target/x86_64-apple-darwin/release/tokenpiggy -output "$binary"
else
    cargo build --locked --release -p tokenpiggy-app
    install -m 755 target/release/tokenpiggy "$binary"
fi

install -m 644 packaging/macos/Info.plist "$app/Contents/Info.plist"
install -m 644 crates/tokenpiggy-app/assets/TokenPiggy.icns "$app/Contents/Resources/TokenPiggy.icns"
plutil -lint "$app/Contents/Info.plist"

if [[ -n "${TOKENPIGGY_CODESIGN_IDENTITY:-}" ]]; then
    codesign --force --options runtime --timestamp --sign "$TOKENPIGGY_CODESIGN_IDENTITY" "$app"
else
    # Without a Developer ID, seal the bundle with an ad-hoc signature. Adding
    # Info.plist and the icon after linking otherwise leaves a broken signature,
    # which Gatekeeper reports as a damaged app instead of an unidentified one.
    codesign --force --sign - "$app"
fi
codesign --verify --strict --verbose=2 "$app"

notary=()
if [[ -n "${TOKENPIGGY_NOTARY_PROFILE:-}" ]]; then
    notary=(--keychain-profile "$TOKENPIGGY_NOTARY_PROFILE")
elif [[ -n "${TOKENPIGGY_NOTARY_APPLE_ID:-}" ]]; then
    notary=(--apple-id "$TOKENPIGGY_NOTARY_APPLE_ID"
        --team-id "${TOKENPIGGY_NOTARY_TEAM_ID:?TOKENPIGGY_NOTARY_TEAM_ID is required}"
        --password "${TOKENPIGGY_NOTARY_PASSWORD:?TOKENPIGGY_NOTARY_PASSWORD is required}")
fi
if ((${#notary[@]})); then
    if [[ -z "${TOKENPIGGY_CODESIGN_IDENTITY:-}" ]]; then
        echo "Notarization requires TOKENPIGGY_CODESIGN_IDENTITY" >&2
        exit 2
    fi
    ditto -c -k --keepParent "$app" "$stage/notarize.zip"
    xcrun notarytool submit "$stage/notarize.zip" "${notary[@]}" --wait
    xcrun stapler staple "$app"
fi

if "$dmg"; then
    # The Applications link lets people install by dragging the app across.
    dmg_root="$stage/dmg"
    mkdir -p "$dmg_root"
    ditto "$app" "$dmg_root/TokenPiggy.app"
    ln -s /Applications "$dmg_root/Applications"
    hdiutil create -volname TokenPiggy -srcfolder "$dmg_root" -format UDZO -ov target/TokenPiggy.dmg
    if [[ -n "${TOKENPIGGY_CODESIGN_IDENTITY:-}" ]]; then
        codesign --force --timestamp --sign "$TOKENPIGGY_CODESIGN_IDENTITY" target/TokenPiggy.dmg
    fi
    echo "Built target/TokenPiggy.dmg"
fi

if [[ -e target/TokenPiggy.app || -L target/TokenPiggy.app ]]; then
    mv target/TokenPiggy.app "$stage/previous.app"
fi
if ! mv "$app" target/TokenPiggy.app; then
    if [[ -e "$stage/previous.app" || -L "$stage/previous.app" ]]; then
        mv "$stage/previous.app" target/TokenPiggy.app
    fi
    exit 1
fi
echo "Built target/TokenPiggy.app"
