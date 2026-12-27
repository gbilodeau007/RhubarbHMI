#!/bin/sh
# Builds Studio for macOS, on a Mac, into target/installer/:
#
#   RhubarbHMI Studio.app                             universal (Apple Silicon and Intel), macOS 11+
#   rhubarbhmi-studio-<version>-macos-universal.dmg   drag the app onto Applications
#
# Needs Rust (rustup) and the Xcode command line tools (xcode-select --install).
# The app is signed ad hoc, not with an Apple Developer ID: see the README for how to open it
# the first time.
# Usage: packaging/build-installer-macos.sh [--no-build]
set -eu
umask 022

ROOT=$(cd "$(dirname "$0")/.." && pwd)
MAC="$ROOT/packaging/macos"
OUT="$ROOT/target/installer"
APP=rhubarbhmi-studio
APP_NAME="RhubarbHMI Studio"

[ "$(uname -s)" = Darwin ] || { echo "This script runs on macOS." >&2; exit 1; }

cd "$ROOT"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
[ -n "$version" ] || { echo "Could not read the version from Cargo.toml" >&2; exit 1; }

export MACOSX_DEPLOYMENT_TARGET=11.0
if [ "${1:-}" != --no-build ]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    for t in aarch64-apple-darwin x86_64-apple-darwin; do
        cargo build --release --locked -p hmi-ide --target "$t"
    done
fi

mkdir -p "$OUT"
app="$OUT/$APP_NAME.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

# One binary for both kinds of Mac
lipo -create -output "$app/Contents/MacOS/$APP" \
    "target/aarch64-apple-darwin/release/$APP" \
    "target/x86_64-apple-darwin/release/$APP"
strip -x "$app/Contents/MacOS/$APP"
sed "s/@VERSION@/$version/g" "$MAC/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null
cp "$MAC/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
printf 'APPL????' > "$app/Contents/PkgInfo"

# Ad hoc signature: Apple Silicon Macs refuse to run unsigned code at all
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"

# The disk image: the app, a link to Applications to drag it onto, and the examples
stage="$OUT/dmg-stage"
rm -rf "$stage"
mkdir -p "$stage/Examples"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
cp examples/*.hmiproj "$stage/Examples/"
cp README.md LICENSE "$stage/"

dmg="$OUT/$APP-$version-macos-universal.dmg"
rm -f "$dmg"
hdiutil create -quiet -volname "$APP_NAME $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg"
rm -rf "$stage"

lipo -archs "$app/Contents/MacOS/$APP"
cd "$OUT"
shasum -a 256 "$(basename "$dmg")"
