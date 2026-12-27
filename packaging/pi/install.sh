#!/bin/sh
# Installs RhubarbHMI on a Raspberry Pi (or a Debian PC) and shows it on the screen.
#
#   sudo sh FILE               install or update; asks for a PIN the first time
#   sudo sh FILE --no-kiosk    only the runtime, for a computer without a panel
#   sudo sh FILE --uninstall   remove it; the project and the PIN stay
#   sudo sh FILE --purge       remove it with the project, the PIN and the certificates
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
usage() { sed -n '2,7s/^# \{0,1\}//p' "$0"; }

kiosk=1
remove=""
for a in "$@"; do
    case "$a" in
        --no-kiosk) kiosk=0 ;;
        --uninstall) remove=remove ;;
        --purge) remove=purge ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $a" >&2; usage >&2; exit 2 ;;
    esac
done
[ "$(id -u)" = 0 ] || { echo "This needs root: run it with sudo." >&2; exit 1; }

export DEBIAN_FRONTEND=noninteractive
if [ -n "$remove" ]; then
    apt-get "$remove" -y rhubarbhmi-kiosk rhubarbhmi-runtime
    echo "RhubarbHMI is removed."
    exit 0
fi

arch=$(dpkg --print-architecture)
set -- "$HERE"/rhubarbhmi-runtime_*_"$arch".deb
[ -f "$1" ] || { echo "RhubarbHMI is not built for this system ($arch)." >&2; exit 1; }
[ "$kiosk" = 0 ] || set -- "$@" "$HERE"/rhubarbhmi-kiosk_*_all.deb

# apt, reading as its own user, must reach the files
chmod 755 "$HERE" "$(dirname "$HERE")"
# After an installation that was interrupted
dpkg --configure -a
apt-get update || echo "The package lists could not be updated; trying with the ones here." >&2
# Without the packages others recommend, which bring a printer setup and more. Python is for
# the project's scripts.
apt-get install -y --no-install-recommends --reinstall --allow-downgrades "$@" python3

if ! grep -qs '^pin' /var/lib/rhubarbhmi/secrets.toml; then
    if [ -t 0 ]; then
        echo
        echo "Set a PIN: Studio and other computers need it to download a project and to operate."
        until rhubarbhmi pin; do :; done
    else
        echo "No PIN is set yet: sudo rhubarbhmi pin"
    fi
fi
# A kiosk that somebody switched off stays off at an update
if [ "$kiosk" = 1 ] && [ ! -e /var/lib/rhubarbhmi-kiosk/off ]; then
    rhubarbhmi kiosk on
fi
echo
rhubarbhmi status
echo
echo "In RhubarbHMI Studio, download a project to one of these addresses."
