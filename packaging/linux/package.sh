#!/bin/sh
set -eu

binary="$1"
output="$2"
version="$3"
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT HUP INT TERM

mkdir -p "$root/usr/bin" "$root/usr/share/applications" "$root/usr/share/doc/airedit"
install -m 755 "$binary" "$root/usr/bin/airedit"
install -m 644 "$here/airedit.desktop" "$root/usr/share/applications/airedit.desktop"
for size in 48 64 128 256; do
    icons="$root/usr/share/icons/hicolor/${size}x${size}/apps"
    mkdir -p "$icons"
    install -m 644 "$here/../../assets/app-icon/airedit-$size.png" "$icons/airedit.png"
done
cp "$here/../../LICENSE" "$here/../../assets/licenses/"*.txt "$root/usr/share/doc/airedit/"

install -m 644 "$here/../guides/AirEdit-Linux-Guide.pdf" "$root/usr/share/doc/airedit/"
case "$output" in
    *.deb)
        mkdir "$root/DEBIAN"
        cat > "$root/DEBIAN/control" <<CONTROL
Package: airedit
Version: $version
Architecture: amd64
Section: editors
Priority: optional
Maintainer: AirEdit maintainers
Depends: libc6 (>= 2.34), libgcc-s1, libstdc++6, libx11-6, libxext6, libxft2, libxcursor1, libxinerama1, libxfixes3, libxrender1, libxrandr2, libfontconfig1, libpango-1.0-0, libpangoxft-1.0-0, libpangocairo-1.0-0, libcairo2
Description: Lightweight native text and source code editor
 AirEdit provides local editing, syntax highlighting, folder replacement,
 multiple cursors, and paged editing and search in large text files.
 .
 After installation, launch AirEdit from Applications. The illustrated
 installation guide is in /usr/share/doc/airedit/AirEdit-Linux-Guide.pdf.
CONTROL
        dpkg-deb --root-owner-group --build "$root" "$output"
        ;;
    *.AppImage)
        chmod 755 "$root"
        cp "$root/usr/share/applications/airedit.desktop" "$root/airedit.desktop"
        cp "$root/usr/share/icons/hicolor/256x256/apps/airedit.png" "$root/airedit.png"
        ln -s airedit.png "$root/.DirIcon"
        cat > "$root/AppRun" <<'ENTRY'
#!/bin/sh
set -eu
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
exec "$base/usr/bin/airedit" "$@"
ENTRY
        chmod +x "$root/AppRun"
        ARCH=x86_64 "${APPIMAGETOOL:-appimagetool}" --no-appstream "$root" "$output"
        ;;
    *)
        printf '%s\n' 'Specify a .deb or .AppImage output.' >&2
        exit 2
        ;;
esac
