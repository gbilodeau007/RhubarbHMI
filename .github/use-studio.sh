#!/bin/bash
# Uses an installed Studio on a virtual screen, as an ordinary user (see try-linux.sh).
#
#   dbus-run-session bash use-studio.sh short|all|wayland FOLDER-FOR-PICTURES [RUNTIME]
#
#   short     start it from the menu, open a project as a double-click does, close it
#   all       that, and unsaved changes, the preview and a download to RUNTIME as the panel
#   wayland   open, change and save a project without X11
set -eu
mode=$1 shots=$2 runtime=${3:-}
here=$(cd "$(dirname "$0")" && pwd)
examples=$here/../examples
work=$(mktemp -d)
pids=""
mkdir -p "$shots"

step() { echo; echo "== $*"; }
fail() { echo "::error::$*"; exit 1; }
window() { python3 "$here/linux-window.py" "$@"; }
finish() {
    result=$?
    [ $result = 0 ] || [ "$mode" = wayland ] || window shot "$shots/$mode-failed.png" || true
    for p in $pids; do kill "$p" 2>/dev/null || true; done
    exit $result
}
trap finish EXIT

# The menu entry, as desktops start it
from_menu() { gtk-launch rhubarbhmi-studio "$@"; }

# Opens a copy of an example as a double-click in the file manager does
open_example() { # EXAMPLE NAME
    cp "$examples/$1.hmiproj" "$work/$2.hmiproj"
    gio open "$work/$2.hmiproj"
    window wait "*($2.hmiproj) - RhubarbHMI Studio"
    studio=$(window pid)
    sleep 3
    window front
}
ended() { # waits for the end of the Studio with the process id $studio
    for _ in $(seq 30); do kill -0 "$studio" 2>/dev/null || return 0; sleep 0.5; done
    fail "Studio does not close"
}
close_studio() { window close; ended; }

# ---- Wayland ---------------------------------------------------------------
if [ "$mode" = wayland ]; then
    step "Without X11"
    export XDG_RUNTIME_DIR=$work/run
    mkdir -m 700 "$XDG_RUNTIME_DIR"
    unset DISPLAY WAYLAND_DISPLAY
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 labwc > "$shots/wayland-labwc.log" 2>&1 &
    pids="$pids $!"
    for _ in $(seq 20); do socket=$(cd "$XDG_RUNTIME_DIR"; ls -d wayland-? 2>/dev/null) && break; sleep 0.5; done
    export WAYLAND_DISPLAY=${socket:?labwc does not start}
    cp "$examples/Trend_and_alarms.hmiproj" "$work/CI_wayland.hmiproj"
    program=$(command -v rhubarbhmi-studio || echo "$HOME/.local/bin/rhubarbhmi-studio")
    "$program" "$work/CI_wayland.hmiproj" > "$shots/wayland-studio.log" 2>&1 &
    studio=$!
    pids="$studio $pids"
    sleep 8
    grim "$shots/wayland.png"
    cat "$shots/wayland-studio.log"
    kill -0 $studio || fail "Studio ended"
    python3 "$here/studio-drawn.py" "$shots/wayland.png" || fail "The window is empty (see wayland.png)"
    # Select all, delete, save. All with one wtype: it plugs its own keyboard in and out again,
    # and Studio must have noticed it before the first key, as it has on a real computer.
    wtype -s 1500 -M ctrl a -m ctrl -s 700 -k Delete -s 700 -M ctrl s -m ctrl -s 1500
    grim "$shots/wayland-changed.png"
    # Saving alone changes the file too, so look at what is in it
    objects() { python3 -c 'import json,sys; print(len(next(s for s in json.load(open(sys.argv[1]))["screens"] if s["name"] == "Main")["objects"]))' "$1"; }
    echo "Objects before: $(objects "$examples/Trend_and_alarms.hmiproj"), saved: $(objects "$work/CI_wayland.hmiproj")"
    test "$(objects "$work/CI_wayland.hmiproj")" = 0 || fail "The keys deleted nothing, or it was not saved (see wayland-changed.png)"
    exit 0
fi

# ---- X11 -------------------------------------------------------------------
Xvfb -displayfd 3 -screen 0 1920x1080x24 3> "$work/display" 2> "$shots/$mode-x.log" &
pids="$pids $!"
for _ in $(seq 20); do test -s "$work/display" && break; sleep 0.5; done
DISPLAY=:$(cat "$work/display")
export DISPLAY
unset WAYLAND_DISPLAY
openbox > "$shots/$mode-openbox.log" 2>&1 &
pids="$! $pids"
sleep 2

step "Start it from the menu"
from_menu
window wait 'New project (not saved) - RhubarbHMI Studio'
studio=$(window pid)
sleep 4
window shot "$shots/$mode-1-started.png"
python3 "$here/studio-drawn.py" "$shots/$mode-1-started.png" || fail "The window is empty (see $mode-1-started.png)"
close_studio

step "Open a project as a double-click does"
open_example Trend_and_alarms CI_first
window shot "$shots/$mode-2-project.png"
if [ "$mode" = short ]; then close_studio; exit 0; fi

step "Close it with unsaved changes"
window keys Ctrl+a Delete
window wait '● *(CI_first.hmiproj) - RhubarbHMI Studio'
window close
sleep 3
window shot "$shots/$mode-3-unsaved.png"
kill -0 "$studio" || fail "It closed without asking about unsaved changes"
kill "$studio"
ended

step "Preview with scripts"
open_example Scripts_and_animations CI_scripts
window keys F5  # asks whether to run the scripts
sleep 1
window shot "$shots/$mode-4-scripts-question.png"
window keys Tab space  # to "Run them"
port=""
for _ in $(seq 15); do
    port=$(ss -Hltnp | sed -n "s/.*127\.0\.0\.1:\([0-9]*\) .*pid=$studio,.*/\1/p" | head -n1)
    [ -z "$port" ] || break
    sleep 1
done
[ -n "$port" ] || fail "The preview did not start"
python3 "$here/check-preview.py" "http://127.0.0.1:$port/" || fail "The preview does not work"
# A page can be connected and still look empty
sleep 3
window shot "$shots/$mode-5-preview-browser.png"
python3 "$here/pictures-show.py" "$shots/$mode-5-preview-browser.png" || fail "The browser does not show the preview (see $mode-5-preview-browser.png)"
window front
window shot "$shots/$mode-6-preview-studio.png"
close_studio
if curl -s -m 3 -o /dev/null "http://127.0.0.1:$port/"; then fail "The preview still runs"; fi

step "Download to a panel"
# At the computer's network address the panel takes Studio for another computer, so it wants
# the PIN, as a real panel does
ip=$(python3 -c 'import socket; s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.connect(("192.0.2.1", 9)); print(s.getsockname()[0])')
data=$work/panel
pin=$((RANDOM % 9000 + 1000))
echo "$pin" | "$runtime" --data "$data" --set-pin
"$runtime" --data "$data" --port 8090 > "$shots/$mode-panel.log" 2>&1 &
pids="$! $pids"
sleep 2
ask() { curl -s -m 5 "http://$ip:8090/device.json" | python3 -c "import json,sys; print(json.load(sys.stdin)['$1'])"; }
test "$(ask pin)" = True || fail "The panel has no PIN"
open_example Simulator_demo CI_download
# The keys of the test download_by_keyboard_with_the_pin
window keys '6*Tab' space Escape  # "Download to panel…", then no focus
window keys '4*Shift+Tab'         # back to the address
window text "$ip:8090"
window keys Tab
window text "$pin"
window keys '2*Tab' space         # to "Download"
sleep 3
window shot "$shots/$mode-7-download-question.png"
test ! -e "$data/project.hmiproj" || fail "Downloaded without asking"
window keys Tab space             # to "Replace it"
for _ in $(seq 20); do test -e "$data/project.hmiproj" && break; sleep 1; done
sleep 3
window shot "$shots/$mode-8-downloaded.png"
cat "$shots/$mode-panel.log"
test "$(ask project)" = "Simulator demo" || fail "The panel does not run the project"
"$runtime" --check "$data/project.hmiproj"
close_studio
