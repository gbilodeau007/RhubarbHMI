#!/bin/sh
# Builds the installers into target/installer/, on a Linux PC:
#
#   pi        rhubarbhmi-<version>-raspberry-pi.run   the runtime and the kiosk, for 64-bit and
#             32-bit Raspberry Pi OS and Debian PCs; the .deb packages in it lie beside it, and
#             rhubarbhmi-runtime-<version>-….bin for "Update runtime" in Studio
#   linux     rhubarbhmi-studio-<version>-linux-x86_64.run and rhubarbhmi-studio_<version>_amd64.deb
#   windows   rhubarbhmi-studio-<version>-windows-x86_64-setup.exe and .zip
#
# Usage: packaging/build-installers.sh [--no-build] [pi] [linux] [windows]    (none: all)
# Needs: rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf \
#            x86_64-unknown-linux-musl x86_64-pc-windows-gnu
#        apt install mingw-w64 nsis   (for Windows)
set -eu
umask 022

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PKG="$ROOT/packaging"
OUT="$ROOT/target/installer"
APP=rhubarbhmi-studio
MAINTAINER="gbilodeau007 <4765325+gbilodeau007@users.noreply.github.com>"
HOMEPAGE=https://github.com/gbilodeau007/RhubarbHMI

build=1
parts=""
for a in "$@"; do
    case "$a" in
        --no-build) build=0 ;;
        pi|linux|windows) parts="$parts $a" ;;
        *) sed -n '2,13s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
    esac
done
[ -n "$parts" ] || parts="pi linux windows"

cd "$ROOT"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
[ -n "$version" ] || { echo "Could not read the version from Cargo.toml" >&2; exit 1; }
mkdir -p "$OUT"
work=$(mktemp -d "$OUT/work.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

need() { [ -f "$1" ] || { echo "$1 is missing: build it first" >&2; exit 1; }; }

# deb FOLDER: packs it, with its size and owned by root
deb() {
    echo "Installed-Size: $(du -sk --exclude=DEBIAN "$1" | cut -f1)" >> "$1/DEBIAN/control"
    f="$OUT/$(sed -n 's/^Package: //p' "$1/DEBIAN/control")_${version}_$(sed -n 's/^Architecture: //p' "$1/DEBIAN/control").deb"
    # xz: also read by the dpkg of older systems
    dpkg-deb -Zxz --root-owner-group --build "$1" "$f" >/dev/null
    echo "$f"
}

# run FILE FOLDER TITLE: one file that unpacks FOLDER and starts its install.sh. The lines
# of help are those at the top of install.sh.
run() {
    cat > "$1" <<X
#!/bin/sh
# $3 $version installer. Options: --help; --extract DIR only unpacks it.
set -eu
umask 022
skip=\$(awk '/^__PAYLOAD_BELOW__\$/ { print NR + 1; exit }' "\$0")
if [ "\${1:-}" = --extract ]; then
    dest=\${2:?--extract needs a folder}
    mkdir -p "\$dest"
    tail -n +"\$skip" "\$0" | tar -xzf - -C "\$dest"
    echo "Unpacked into \$dest/$(basename "$2")"
    exit 0
fi
tmp=\$(mktemp -d "\${TMPDIR:-/tmp}/rhubarbhmi.XXXXXX")
trap 'rm -rf "\$tmp"' EXIT INT TERM
tail -n +"\$skip" "\$0" | tar -xzf - -C "\$tmp"
sh "\$tmp/$(basename "$2")/install.sh" "\$@"
exit \$?
__PAYLOAD_BELOW__
X
    tar -C "$(dirname "$2")" -czf - --owner=0 --group=0 "$(basename "$2")" >> "$1"
    chmod 755 "$1"
    echo "$1"
}

# ---- Raspberry Pi: runtime and kiosk ---------------------------------------
pi() {
    all="$work/rhubarbhmi-$version"
    mkdir -p "$all"
    for t in arm64=aarch64-unknown-linux-musl armhf=armv7-unknown-linux-musleabihf amd64=x86_64-unknown-linux-musl; do
        arch=${t%%=*}
        target=${t#*=}
        [ "$build" = 0 ] || cargo build --release --locked -p hmi-runtime --target "$target"
        bin="$ROOT/target/$target/release/rhubarbhmi-runtime"
        need "$bin"
        d="$work/runtime-$arch"
        install -D -m 755 "$bin" "$d/usr/bin/rhubarbhmi-runtime"
        case "$arch" in arm64) for=pi-64bit ;; armhf) for=pi-32bit ;; *) for=pc ;; esac
        install -m 644 "$bin" "$OUT/rhubarbhmi-runtime-$version-$for.bin"
        echo "$OUT/rhubarbhmi-runtime-$version-$for.bin"
        install -m 755 "$PKG/pi/runtime/rhubarbhmi" "$d/usr/bin/rhubarbhmi"
        install -D -m 644 "$PKG/pi/runtime/rhubarbhmi.service" "$d/usr/lib/systemd/system/rhubarbhmi.service"
        install -D -m 644 "$PKG/pi/runtime/sysusers.conf" "$d/usr/lib/sysusers.d/rhubarbhmi.conf"
        install -D -m 644 "$PKG/pi/runtime/rhubarbhmi.conf" "$d/etc/rhubarbhmi.conf"
        install -D -m 644 README.md "$d/usr/share/doc/rhubarbhmi-runtime/README.md"
        install -m 644 LICENSE "$d/usr/share/doc/rhubarbhmi-runtime/copyright"
        mkdir -p "$d/DEBIAN"
        for s in preinst postinst prerm postrm; do install -m 755 "$PKG/pi/runtime/$s" "$d/DEBIAN/$s"; done
        echo /etc/rhubarbhmi.conf > "$d/DEBIAN/conffiles"
        cat > "$d/DEBIAN/control" <<X
Package: rhubarbhmi-runtime
Version: $version
Architecture: $arch
Maintainer: $MAINTAINER
Depends: systemd
Recommends: python3
Suggests: rhubarbhmi-kiosk
Section: electronics
Priority: optional
Homepage: $HOMEPAGE
Description: HMI screens as web pages, with OPC UA to the PLC
 The RhubarbHMI runtime shows the screens made with RhubarbHMI Studio in web
 browsers and exchanges their tags with PLCs over OPC UA. It runs as a service.
X
        cp "$(deb "$d")" "$all/"
    done

    d="$work/kiosk"
    for s in start session switch panel; do install -D -m 755 "$PKG/pi/kiosk/$s" "$d/usr/lib/rhubarbhmi-kiosk/$s"; done
    for u in rhubarbhmi-kiosk.service rhubarbhmi-screen.path rhubarbhmi-screen.service; do
        install -D -m 644 "$PKG/pi/kiosk/$u" "$d/usr/lib/systemd/system/$u"
    done
    # In the desktop's menu, and open when the desktop starts
    for f in usr/share/applications etc/xdg/autostart; do
        install -D -m 644 "$PKG/pi/kiosk/rhubarbhmi-panel.desktop" "$d/$f/rhubarbhmi-panel.desktop"
    done
    for size in 48 128; do
        install -D -m 644 "$PKG/linux/icons/$size.png" "$d/usr/share/icons/hicolor/${size}x$size/apps/rhubarbhmi-panel.png"
    done
    install -D -m 644 "$PKG/pi/kiosk/sysusers.conf" "$d/usr/lib/sysusers.d/rhubarbhmi-kiosk.conf"
    install -D -m 644 "$PKG/pi/kiosk/rhubarbhmi-kiosk.conf" "$d/etc/rhubarbhmi-kiosk.conf"
    install -D -m 644 LICENSE "$d/usr/share/doc/rhubarbhmi-kiosk/copyright"
    mkdir -p "$d/DEBIAN"
    for s in postinst prerm postrm; do install -m 755 "$PKG/pi/kiosk/$s" "$d/DEBIAN/$s"; done
    printf '%s\n' /etc/rhubarbhmi-kiosk.conf /etc/xdg/autostart/rhubarbhmi-panel.desktop > "$d/DEBIAN/conffiles"
    cat > "$d/DEBIAN/control" <<X
Package: rhubarbhmi-kiosk
Version: $version
Architecture: all
Maintainer: $MAINTAINER
Depends: rhubarbhmi-runtime (>= $version), chromium | chromium-browser, labwc, wlr-randr, curl, kbd, libpam-systemd, fonts-liberation
Section: electronics
Priority: optional
Homepage: $HOMEPAGE
Description: RhubarbHMI on this computer's own screen, from power-on
 Shows the screens of the RhubarbHMI runtime in a full-screen browser instead of
 a desktop. "sudo rhubarbhmi kiosk on" turns it on. On the desktop, a window
 shows the state of the runtime and starts the HMI.
X
    cp "$(deb "$d")" "$all/"
    install -m 755 "$PKG/pi/install.sh" "$all/install.sh"
    run "$OUT/rhubarbhmi-$version-raspberry-pi.run" "$all" "RhubarbHMI for Raspberry Pi"
}

# ---- Studio for Linux ------------------------------------------------------
linux() {
    [ "$build" = 0 ] || cargo build --release --locked -p hmi-ide
    bin="$ROOT/target/release/$APP"
    need "$bin"
    L="$PKG/linux"
    all="$work/$APP-$version"
    mkdir -p "$all/icons" "$all/examples"
    install -m 755 "$bin" "$L/install.sh" "$L/uninstall.sh" "$all/"
    install -m 644 "$L/$APP.desktop" "$L/$APP.xml" README.md LICENSE "$all/"
    install -m 644 "$L"/icons/*.png "$all/icons/"
    install -m 644 examples/*.hmiproj "$all/examples/"
    run "$OUT/$APP-$version-linux-x86_64.run" "$all" "RhubarbHMI Studio"

    d="$work/studio"
    install -D -m 755 "$bin" "$d/usr/bin/$APP"
    install -D -m 644 "$L/$APP.desktop" "$d/usr/share/applications/$APP.desktop"
    install -D -m 644 "$L/$APP.xml" "$d/usr/share/mime/packages/$APP.xml"
    for png in "$L"/icons/*.png; do
        size=$(basename "$png" .png)
        install -D -m 644 "$png" "$d/usr/share/icons/hicolor/${size}x${size}/apps/$APP.png"
    done
    install -D -m 644 README.md "$d/usr/share/doc/$APP/README.md"
    install -m 644 LICENSE "$d/usr/share/doc/$APP/copyright"
    mkdir -p "$d/usr/share/$APP/examples" "$d/DEBIAN"
    install -m 644 examples/*.hmiproj "$d/usr/share/$APP/examples/"
    cat > "$d/DEBIAN/control" <<X
Package: $APP
Version: $version
Architecture: amd64
Maintainer: $MAINTAINER
Depends: libc6 (>= 2.39), libgcc-s1
Recommends: python3, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, xdg-desktop-portal
Section: devel
Priority: optional
Homepage: $HOMEPAGE
Description: Editor for RhubarbHMI touch panel screens
 RhubarbHMI Studio draws the screens of a touch panel, imports tags from an
 OPC UA server, tries the project out and downloads it to a Raspberry Pi.
X
    deb "$d"
}

# ---- Studio for Windows ----------------------------------------------------
windows() {
    target=x86_64-pc-windows-gnu
    for tool in x86_64-w64-mingw32-gcc makensis; do
        command -v "$tool" >/dev/null || { echo "$tool is missing: sudo apt install mingw-w64 nsis" >&2; exit 1; }
    done
    [ "$build" = 0 ] || cargo build --release --locked -p hmi-ide --target "$target"
    exe="$ROOT/target/$target/release/$APP.exe"
    need "$exe"
    all="$work/$APP-$version-windows"
    mkdir -p "$all/examples"
    cp "$exe" "$all/"
    # Windows line endings, for Notepad
    sed 's/$/\r/' README.md > "$all/README.md"
    sed 's/$/\r/' LICENSE > "$all/LICENSE"
    cp examples/*.hmiproj "$all/examples/"
    setup="$OUT/$APP-$version-windows-x86_64-setup.exe"
    (cd "$PKG/windows" && makensis -V2 -DVERSION="$version" -DSTAGE="$all" -DOUTFILE="$setup" installer.nsi)
    echo "$setup"
    zip="$OUT/$APP-$version-windows-x86_64.zip"
    rm -f "$zip"
    (cd "$work" && python3 -I -m zipfile -c "$zip" "$(basename "$all")")
    echo "$zip"
}

for p in $parts; do "$p"; done
cd "$OUT"
sha256sum -- *.deb *.run *.bin *.exe *.zip 2>/dev/null > SHA256SUMS || true
