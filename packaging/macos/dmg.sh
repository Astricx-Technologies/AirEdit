#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
output="$1"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT HUP INT TERM
ditto dist/AirEdit.app "$stage/AirEdit.app"
ln -s /Applications "$stage/Applications"
hdiutil create -volname AirEdit -srcfolder "$stage" -format UDZO -ov "$output"
