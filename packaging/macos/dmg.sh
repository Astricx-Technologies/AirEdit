#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
output="$1"
tmp=$(mktemp -d)
mount="$tmp/volume"
stage="$tmp/files"
attached=false
cleanup() {
    if [ "$attached" = true ]; then
        hdiutil detach "$mount" || return 1
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

python3 -c 'import ds_store, mac_alias'
mkdir "$stage" "$mount"
ditto dist/AirEdit.app "$stage/AirEdit.app"
ln -s /Applications "$stage/Applications"
cp packaging/guides/AirEdit-macOS-Guide.pdf "$stage/First Open.pdf"
cp packaging/macos/privacy.inetloc "$stage/Privacy & Security.inetloc"
tiffutil -cathidpicheck packaging/macos/install.png packaging/macos/install@2x.png \
    -out "$stage/.background.tiff"
hdiutil create -volname AirEdit -srcfolder "$stage" -fs HFS+ -format UDRW "$tmp/writable.dmg"
hdiutil attach -nobrowse -noautoopen -mountpoint "$mount" "$tmp/writable.dmg"
attached=true
python3 packaging/macos/layout.py "$mount"
hdiutil detach "$mount"
attached=false
hdiutil convert "$tmp/writable.dmg" -format UDZO -o "$output" -ov

# Validate the read-only, compressed artifact that users will open.
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$output"
attached=true
python3 packaging/macos/layout.py --verify "$mount"
cmp "$stage/.background.tiff" "$mount/.background.tiff"
