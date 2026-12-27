#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
cargo build --release --locked

bundle="dist/AirEdit.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources/Licenses"
cp packaging/macos/Info.plist "$bundle/Contents/Info.plist"
install -m 644 assets/app-icon/AirEdit.icns "$bundle/Contents/Resources/AirEdit.icns"
cp LICENSE assets/licenses/*.txt "$bundle/Contents/Resources/Licenses/"
install -m 755 "${CARGO_TARGET_DIR:-target}/release/airedit" "$bundle/Contents/MacOS/airedit"
codesign --force --sign - "$bundle"
printf '%s\n' "$PWD/$bundle"
