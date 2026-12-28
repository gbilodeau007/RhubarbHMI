#!/bin/bash
# Tries Studio's Linux installers in a clean Linux system: a container of Ubuntu, Debian or
# Fedora, as root (see workflows/linux.yml).
#
#   bash try-linux.sh FOLDER-WITH-INSTALLERS RUNTIME FOLDER-FOR-PICTURES
#
# The screen is a virtual one and the graphics are drawn by the processor, so this shows nothing
# about graphics drivers or the desktops themselves (GNOME, KDE, Cinnamon).
set -eu
run=$(realpath "$1"/*.run) deb=$(realpath "$1"/*.deb) runtime=$(realpath "$2")
mkdir -p "$3"
shots=$(realpath "$3")
here=$(cd "$(dirname "$0")" && pwd)
app=rhubarbhmi-studio

step() { echo; echo "== $*"; }
fail() { echo "::error::$*"; exit 1; }
as_user() { runuser -u tester -- env HOME=/home/tester USER=tester LANG=C.UTF-8 "$@"; }
use() { as_user dbus-run-session bash "$here/use-studio.sh" "$1" "$shots" "$runtime"; }
trap 'chmod -R a+rwX "$shots"' EXIT

. /etc/os-release
echo "$PRETTY_NAME"
export DEBIAN_FRONTEND=noninteractive

if [ "$ID" != fedora ]; then
    step "Install the package, on a system with nothing else"
    apt-get update -q
    apt-get install -y -q "$deb"
    # Studio loads these when it starts, so nothing else says that they are missing. This must
    # come before the tools below, which bring some of them.
    for lib in libEGL.so.1 libX11.so.6 libX11-xcb.so.1 libXcursor.so.1 libXi.so.6 libxkbcommon.so.0 \
        libxkbcommon-x11.so.0 libwayland-client.so.0 libwayland-egl.so.1; do
        ldconfig -p | grep -q "^\s*$lib " || fail "The package does not bring $lib"
    done
    command -v python3 || fail "The package does not bring Python"
fi

step "What a desktop has, and the tools of this test"
if [ "$ID" = fedora ]; then
    dnf install -y -q xorg-x11-server-Xvfb openbox labwc grim wtype gtk3 glib2 xdg-utils shared-mime-info \
        desktop-file-utils dbus-daemon mesa-dri-drivers mesa-libEGL mesa-libGL libglvnd-egl libglvnd-glx \
        libX11-xcb libXcursor libXi libxkbcommon libxkbcommon-x11 libwayland-client libwayland-egl \
        python3 python3-xlib python3-pillow python3-websockets firefox iproute procps-ng util-linux curl which findutils
else
    if [ "$ID" = ubuntu ]; then
        # Ubuntu's own Firefox is a snap, which doesn't run in a container; this is Mozilla's
        apt-get install -y -q curl ca-certificates
        curl -fsSL --retry 3 -o /etc/apt/keyrings/packages.mozilla.org.asc https://packages.mozilla.org/apt/repo-signing-key.gpg
        echo "deb [signed-by=/etc/apt/keyrings/packages.mozilla.org.asc] https://packages.mozilla.org/apt mozilla main" > /etc/apt/sources.list.d/mozilla.list
        printf 'Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n' > /etc/apt/preferences.d/mozilla
        apt-get update -q
        firefox=firefox
    else
        firefox=firefox-esr
    fi
    apt-get install -y -q xvfb openbox labwc grim wtype libgtk-3-bin libglib2.0-bin xdg-utils shared-mime-info \
        desktop-file-utils dbus libgl1-mesa-dri python3-xlib python3-pil python3-websockets $firefox \
        iproute2 procps util-linux curl
fi
# No welcome page of Firefox over the preview
mkdir -p /etc/firefox/policies
echo '{"policies": {"SkipTermsOfUse": true, "OverrideFirstRunPage": "", "OverridePostUpdatePage": "", "DontCheckDefaultBrowser": true, "DisableTelemetry": true}}' > /etc/firefox/policies/policies.json
useradd -m -s /bin/bash tester
chown tester "$shots"

# Whether a double-click on a project opens Studio
opens_projects() { as_user gio mime application/x-rhubarbhmi-project 2>/dev/null | grep -q "$app.desktop"; }
gone() { # FILE-LIST: nothing of it is left
    while IFS= read -r f; do
        [ ! -e "$f" ] || fail "$f is left"
    done < "$1"
    ! opens_projects || fail "The file type is left"
}

if [ "$ID" != fedora ]; then
    step "Use the package's Studio"
    dpkg -s $app | grep -E '^(Version|Status)'
    opens_projects || fail "Projects do not open with it"
    use short
    step "Remove the package"
    dpkg -L $app | while IFS= read -r f; do [ -d "$f" ] || echo "$f"; done > /tmp/files
    apt-get remove -y -q $app
    gone /tmp/files
fi

step "Install for one user, without root"
home=/home/tester/.local
as_user sh "$run"
test -x "$home/bin/$app" || fail "The program is missing"
test -z "$(find $home ! -user tester)" || fail "Files belong to somebody else"
opens_projects || fail "Projects do not open with it"
use all
use wayland

step "Install it again over itself, then remove it"
as_user sh "$run"
cp "$home/share/$app/installed-files" /tmp/files
as_user sh "$run" --uninstall
gone /tmp/files
# Studio's own settings stay
find $home -type f

step "Install for everyone"
if as_user sh "$run" --system; then fail "It installs for everyone without root"; fi
sh "$run" --system
opens_projects || fail "Projects do not open with it"
use short
cp "/usr/local/share/$app/installed-files" /tmp/files
sh "$run" --system --uninstall
gone /tmp/files
echo
echo "Everything passed on $PRETTY_NAME"
