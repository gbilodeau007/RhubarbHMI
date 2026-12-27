# Functions of the macOS workflow (workflows/macos.yml).

# opened NAME: waits until Studio has opened the project file NAME.hmiproj. Studio notes the
# files it opened last; if it can't start, it only shows an error and notes nothing.
opened() {
    for _ in $(seq 45); do
        if grep -rqs "$1" "$HOME/.local/share/rhubarbhmi-studio"; then sleep 5; return 0; fi
        sleep 1
    done
    screencapture -x "shots/failed-$1.png" || true
    echo "::error::$1 was not opened"
    return 1
}

# Ends a Studio that a failed step left open, so that the next step starts afresh
fresh() {
    if pkill -x rhubarbhmi-studio; then sleep 3; fi
}
