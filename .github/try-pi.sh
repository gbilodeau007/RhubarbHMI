#!/bin/bash
# Tries the Raspberry Pi installer in a Raspberry Pi OS image, on an ARM computer with Linux.
#
#   sudo bash try-pi.sh IMAGE INSTALLER.run FOLDER-FOR-PICTURES-AND-LOGS [kiosk]
#
# The system of the image starts in a container: its own systemd, packages and package sources,
# but this computer's kernel. So this shows nothing about the Pi's graphics, screen, touch and
# its start from the SD card; the kiosk's browser gets a virtual screen. If the processor can't
# run 32-bit programs, those are emulated. Then nothing starts by itself and the kiosk's
# browser is only installed.
#
# With "kiosk" (64 bit only): after installing, the image starts from power-on in a whole
# virtual computer, twice, and the kiosk must come up by itself, on an upright screen, and react
# to touch. That computer isn't a Raspberry Pi either: it needs Debian's kernel instead of the Pi's.
set -eu
img=$1 installer=$2 shots=$3 mode=${4:-installer}
here=$(cd "$(dirname "$0")" && pwd)
examples=$here/../examples
root=/mnt/pi
. "$here/pi-computer.sh"
port=8080
mkdir -p "$shots" "$root"

step() { echo; echo "== $*"; }
fail() { echo "::error::$*"; exit 1; }

loop=$(losetup --show -f "$img")
background=""
finish() {
    power_cut
    [ -z "$background" ] || kill $background 2>/dev/null || true
    machinectl terminate pi 2>/dev/null || true
    sleep 2
    umount "$root" 2>/dev/null || true
    losetup -d "$loop" 2>/dev/null || true
}
trap finish EXIT

step "Prepare the system"
losetup -d "$loop"
# As the Pi does at its first start: the system takes the whole card. Chromium needs the room.
truncate -s +4G "$img"
echo ', +' | sfdisk -q -N 2 "$img"
loop=$(losetup --show -P -f "$img")
udevadm settle || true
e2fsck -fp "${loop}p2" || [ $? -le 1 ]
resize2fs "${loop}p2"
mount "${loop}p2" "$root"
sed -n 's/^PRETTY_NAME=//p' "$root/etc/os-release"
# The container has no SD card to mount. The network is this computer's: the system must not
# set it up. It has no keyboard for the questions of the first start either.
: > "$root/etc/fstab"
for unit in NetworkManager NetworkManager-wait-online wpa_supplicant userconfig bluetooth ModemManager \
    cloud-init-local cloud-init-main cloud-init-network cloud-init cloud-config cloud-final; do
    ln -sf /dev/null "$root/etc/systemd/system/$unit.service"
done
cp "$installer" "$root/root/installer.run"
# Chromium's sandbox needs this; Raspberry Pi OS allows it, Ubuntu does not
sysctl -q -w kernel.apparmor_restrict_unprivileged_userns=0 || true

nspawn() { systemd-nspawn -q -D "$root" --resolv-conf=replace-host "$@"; }
boots=1
# An emulator that is already set up must not pass for the processor
[ ! -e /proc/sys/fs/binfmt_misc/qemu-arm ] || echo -1 > /proc/sys/fs/binfmt_misc/qemu-arm
if ! chroot "$root" /bin/true 2>/dev/null; then
    boots=0
    echo "This processor does not run the programs of this system: they are emulated"
    [ -e /proc/sys/fs/binfmt_misc/register ] || mount -t binfmt_misc binfmt_misc /proc/sys/fs/binfmt_misc
    printf '%s' ':try-pi-arm:M::\x7fELF\x01\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\x28\x00:\xff\xff\xff\xff\xff\xff\xff\x00\xff\xff\xff\xff\xff\xff\xff\xff\xfe\xff\xff\xff:/usr/bin/qemu-arm-static:FC' \
        > /proc/sys/fs/binfmt_misc/register
    chroot "$root" /bin/true
fi

# pi COMMAND: runs it in the system, as root
if [ $boots = 1 ]; then
    # systemd must leave the $ in the command to the shell
    pi() { systemd-run -q -M pi --expand-environment=no --wait --pipe sh -c "$1"; }
else
    pi() { nspawn --pipe sh -c "$1"; }
fi
started() {
    for _ in $(seq 60); do
        case "$(systemctl -M pi is-system-running 2>/dev/null)" in running|degraded) return 0 ;; esac
        sleep 2
    done
    systemctl -M pi list-jobs || true
    fail "The system does not start"
}
ip=$(hostname -I | awk '{ print $1 }')
# At the network address the runtime takes this for another computer, as it does Studio's
ask() {
    curl -fsS --retry 20 --retry-delay 1 --retry-all-errors -m 5 "http://$ip:$port/device.json" |
        python3 -c 'import json, sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1"
}
# download PIN [EXAMPLE]: as Studio does; prints the answer
download() {
    PIN=$1 python3 -c 'import json, os, sys
print(json.dumps({"pin": os.environ["PIN"], "project": json.load(open(sys.argv[1]))}))' "$examples/${2:-Scripts_and_animations}.hmiproj" |
        curl -sS -m 20 -H 'X-RhubarbHMI: 1' -H 'Content-Type: application/json' --data-binary @- "http://$ip:$port/download"
}
runs() {
    [ "$(ask project)" = "Scripts and animations" ] || fail "$1: it runs $(ask project)"
    [ "$(ask scripts)" = None ] || fail "$1: problem with scripts: $(ask scripts)"
    [ "$(ask pin)" = True ] || fail "$1: the PIN is gone"
    echo "PASS $1: project, scripts and PIN"
}
# Without the system's own start, the runtime is started by hand, as its service would
by_hand() {
    [ $boots = 0 ] || return 0
    # Not the function nspawn: then only a shell around the container would be stopped
    systemd-nspawn -q -D "$root" --resolv-conf=replace-host --pipe \
        runuser -u rhubarbhmi -- /usr/bin/rhubarbhmi-runtime --data /var/lib/rhubarbhmi --port $port \
        >> "$shots/runtime.log" 2>&1 < /dev/null &
    background=$!
}
# Stops it, and waits until the container has let go of the system
stop_by_hand() {
    [ $boots = 0 ] || return 0
    kill $background
    wait $background || true
    background=""
    for _ in $(seq 20); do nspawn --pipe true 2>/dev/null && return 0; sleep 1; done
    fail "The container does not end"
}

if [ $boots = 1 ]; then
    step "Start the system"
    systemd-nspawn -q -b -M pi -D "$root" --resolv-conf=replace-host --console=pipe > "$shots/system.log" 2>&1 < /dev/null &
    background=$!
    started
    systemctl -M pi list-units --failed --no-legend || true
fi

step "Install"
# The container has no screen for the kiosk: installed, but off, as after "rhubarbhmi kiosk off"
pi 'mkdir -p /var/lib/rhubarbhmi-kiosk && touch /var/lib/rhubarbhmi-kiosk/off'
pi 'sh /root/installer.run' > "$shots/install.log" 2>&1 < /dev/null || { tail -40 "$shots/install.log"; fail "The installer failed"; }
tail -12 "$shots/install.log"
grep -q 'No PIN is set yet' "$shots/install.log" || fail "The installer does not say that a PIN is missing"
pi 'dpkg-query -W -f "\${Package} \${Version} \${Architecture} \${db:Status-Status}\n" rhubarbhmi-runtime rhubarbhmi-kiosk'
pi 'for p in labwc wlr-randr curl; do command -v $p || exit 1; done; $(command -v chromium || command -v chromium-browser) --version' ||
    fail "A program of the kiosk is missing"

step "PIN and download"
pin=$((RANDOM % 9000 + 1000))
if [ $boots = 1 ]; then
    [ "$(systemctl -M pi is-active rhubarbhmi)" = active ] || fail "The runtime does not run"
    echo "$pin" | pi 'rhubarbhmi pin'
else
    pi 'install -d -o rhubarbhmi -g rhubarbhmi -m 700 /var/lib/rhubarbhmi'
    echo "$pin" | pi 'runuser -u rhubarbhmi -- rhubarbhmi-runtime --data /var/lib/rhubarbhmi --set-pin'
    by_hand
fi
[ "$(ask pin)" = True ] || fail "The runtime has no PIN"
wrong=$(download 0000)
case "$wrong" in *"Wrong PIN"*) echo "PASS a wrong PIN is refused" ;; *) fail "With a wrong PIN: $wrong" ;; esac
right=$(download "$pin")
[ "$right" = '{"error":null}' ] || fail "The download failed: $right"
sleep 3
runs "downloaded"

if [ "$mode" = kiosk ]; then
    [ $boots = 1 ] || fail "This needs a system that starts in the container"
    step "Switch the kiosk on"
    # It can't start in the container, which has no screen, and says so. From here on, only the
    # system itself starts it.
    pi 'rhubarbhmi kiosk on' || echo "(as expected: no screen here)"
    systemctl -M pi stop rhubarbhmi-kiosk || true
    [ "$(systemctl -M pi is-enabled rhubarbhmi-kiosk)" = enabled ] || fail "The kiosk is not enabled"
    echo 'MODULES=most' > "$root/etc/initramfs-tools/conf.d/try-pi"
    pi 'apt-get install -y -q linux-image-arm64' > "$shots/kernel.log" 2>&1 || { tail -30 "$shots/kernel.log"; fail "No kernel for the virtual computer"; }
    kernel=$(cd "$root/boot" && ls vmlinuz-*-arm64 | sort -V | tail -n1)
    version=${kernel#vmlinuz-}
    [ -s "$root/boot/initrd.img-$version" ] || pi "update-initramfs -c -k $version" >> "$shots/kernel.log" 2>&1
    cp "$root/boot/vmlinuz-$version" /tmp/pi-kernel
    cp "$root/boot/initrd.img-$version" /tmp/pi-initrd
    # The computer has a network of its own. Its log goes to the serial port, and from there here.
    rm "$root"/etc/systemd/system/{NetworkManager,NetworkManager-wait-online}.service
    mkdir -p "$root/etc/systemd/journald.conf.d"
    printf '[Journal]\nForwardToConsole=yes\nTTYPath=/dev/ttyAMA0\n' > "$root/etc/systemd/journald.conf.d/99-try-pi.conf"
    machinectl poweroff pi
    wait $background || true
    background=""
    umount "$root"
    losetup -d "$loop"

    ip=127.0.0.1 port=18080
    # shows N: waits until the kiosk's browser says that it draws the page, and looks at the screen
    shows() {
        begin=$SECONDS
        until curl -fsS -m 5 "http://$ip:$port/device.json" 2>/dev/null | grep -q '"panel":true'; do
            if [ $((SECONDS - begin)) -gt 780 ] || ! kill -0 "$computer"; then
                picture "$shots/kiosk-$1-failed.png" || true
                grep -aE 'rhubarbhmi|labwc|start\[|session\[' "$shots/start-$1.log" | tail -40
                fail "Start $1: the kiosk does not come up by itself"
            fi
            sleep 5
        done
        echo "Start $1: the kiosk's page was there after $((SECONDS - begin)) s"
        sleep 20
        picture "$shots/kiosk-$1.png"
        size=$(python3 -c 'import sys; from PIL import Image; print(*Image.open(sys.argv[1]).size)' "$shots/kiosk-$1.png")
        [ "$size" = "720 1280" ] || fail "Start $1: the screen is not upright ($size)"
        python3 "$here/pictures-show.py" "$shots/kiosk-$1.png" || fail "Start $1: the kiosk's screen is empty (see kiosk-$1.png)"
        runs "start $1"
    }
    step "Power on"
    power_on "$img" /tmp/pi-kernel /tmp/pi-initrd "$shots/start-1.log"
    shows 1
    step "Power cut, and on again"
    power_cut
    power_on "$img" /tmp/pi-kernel /tmp/pi-initrd "$shots/start-2.log"
    shows 2
    echo "PASS the kiosk starts by itself"
    step "Touch"
    right=$(download "$pin" Simulator_demo)
    [ "$right" = '{"error":null}' ] || fail "The download failed: $right"
    python3 "$here/touch.py" "$qmp" "$shots" || fail "Touch does not work (see the pictures)"
    power_cut
    exit 0
fi

if [ $boots = 1 ]; then
    step "The kiosk's browser, on a virtual screen"
    # The kiosk's own scripts and user. The list of screens is made up: this computer has none.
    [ -d /sys/class/drm ] || modprobe drm || true
    pi 'mkdir -p /srv/drm/card0-HEADLESS-1 && echo connected > /srv/drm/card0-HEADLESS-1/status &&
        apt-get install -y -q grim' > "$shots/grim.log" 2>&1 || { tail "$shots/grim.log"; fail "No program for the picture"; }
    systemd-run -q -M pi --unit=try-kiosk -p User=rhubarbhmi-kiosk -p RuntimeDirectory=rhubarbhmi-kiosk \
        -p EnvironmentFile=/etc/rhubarbhmi.conf -p EnvironmentFile=/etc/rhubarbhmi-kiosk.conf \
        -p BindReadOnlyPaths=/srv/drm:/sys/class/drm \
        -E XDG_RUNTIME_DIR=/run/rhubarbhmi-kiosk -E WLR_BACKENDS=headless -E WLR_RENDERER=pixman \
        /usr/lib/rhubarbhmi-kiosk/start
    for _ in $(seq 60); do [ "$(ask panel)" = True ] && break; sleep 2; done
    panel=$(ask panel)
    sleep 5
    systemd-run -q -M pi --expand-environment=no --wait --pipe -p User=rhubarbhmi-kiosk -E XDG_RUNTIME_DIR=/run/rhubarbhmi-kiosk \
        sh -c 'WAYLAND_DISPLAY=$(cd $XDG_RUNTIME_DIR && ls -d wayland-? | head -n1) grim -' > "$shots/kiosk.png" || true
    pi 'journalctl -u try-kiosk --no-pager' > "$shots/kiosk.log" 2>&1 || true
    [ "$panel" = True ] || { tail -30 "$shots/kiosk.log"; fail "The kiosk's browser does not show the page"; }
    python3 "$here/pictures-show.py" "$shots/kiosk.png" || fail "The kiosk's screen is empty (see kiosk.png)"
    systemctl -M pi stop try-kiosk

    step "Restart the system"
    pi 'touch /run/before-the-restart'
    systemctl -M pi reboot || true
    sleep 5
    started
    pi 'test ! -e /run/before-the-restart' || fail "It did not restart"
    runs "after a restart"
fi

if [ $boots = 1 ]; then
    step "Change between the HMI and the desktop"
    # There is neither a desktop nor a screen: a service that only sleeps is the desktop, and the
    # kiosk counts as started when systemd tries it.
    pi 'printf "[Service]\nExecStart=/bin/sleep infinity\n" > /etc/systemd/system/display-manager.service && systemctl daemon-reload'
    [ "$(systemctl -M pi is-active rhubarbhmi-screen.path)" = active ] || fail "Nothing waits for the requests"
    state() { systemctl -M pi show -P ActiveState "$1"; }
    pi 'systemctl start rhubarbhmi-kiosk' || true
    pi 'runuser -u rhubarbhmi -- touch /run/rhubarbhmi/show-desktop'
    sleep 5
    echo "desktop: $(state display-manager), kiosk: $(state rhubarbhmi-kiosk)"
    { [ "$(state display-manager)" = active ] && [ "$(state rhubarbhmi-kiosk)" = inactive ]; } || fail "The desktop does not come"
    pi 'runuser -u rhubarbhmi -- touch /run/rhubarbhmi/show-hmi'
    sleep 5
    echo "desktop: $(state display-manager), kiosk: $(state rhubarbhmi-kiosk)"
    { [ "$(state display-manager)" = inactive ] && [ "$(state rhubarbhmi-kiosk)" != inactive ]; } || fail "The HMI does not come back"
    pi 'systemctl stop rhubarbhmi-kiosk; rm /etc/systemd/system/display-manager.service; systemctl daemon-reload'
    echo "PASS to the desktop and back"

    step "Update from Studio"
    before=$(ask started)
    answer=$(curl -sS -m 120 -H 'X-RhubarbHMI: 1' -H "X-RhubarbHMI-PIN: $pin" --data-binary "@$root/usr/bin/rhubarbhmi-runtime" "http://$ip:$port/update")
    case "$answer" in *'"version"'*) ;; *) fail "The update failed: $answer" ;; esac
    for _ in $(seq 30); do sleep 1; [ "$(ask started)" = "$before" ] || break; done
    [ "$(ask started)" != "$before" ] || fail "The update does not start"
    pi 'readlink /proc/$(systemctl show -P MainPID rhubarbhmi)/exe' | grep -q '^/var/lib/rhubarbhmi/runtime/' || fail "The installed runtime still runs"
    runs "after an update from Studio"
fi

step "Update"
stop_by_hand
pi 'sh /root/installer.run' > "$shots/update.log" 2>&1 < /dev/null || { tail -40 "$shots/update.log"; fail "The update failed"; }
if grep -q 'No PIN is set yet' "$shots/update.log"; then fail "The update lost the PIN"; fi
by_hand
runs "after an update"
stop_by_hand

step "Remove"
pi 'sh /root/installer.run --uninstall' > "$shots/remove.log" 2>&1 < /dev/null || { tail -40 "$shots/remove.log"; fail "Removing failed"; }
[ ! -e "$root/usr/bin/rhubarbhmi-runtime" ] || fail "The runtime is still there"
if curl -s -m 3 -o /dev/null "http://$ip:$port/"; then fail "The runtime still runs"; fi
[ -s "$root/var/lib/rhubarbhmi/project.hmiproj" ] || fail "Removing took the project with it"
pi 'sh /root/installer.run --purge' >> "$shots/remove.log" 2>&1 < /dev/null || { tail -40 "$shots/remove.log"; fail "Purging failed"; }
[ ! -e "$root/var/lib/rhubarbhmi" ] || fail "The project and the PIN are still there"
echo "PASS removed; the project only with --purge"
