#!/bin/sh
# Builds the app as others get it: a disk image, without the folder names of this computer in any program. For the Mac.
# What the app comes with has to be collected first (collect-helpers.sh).
#
#   scripts/build-release.sh <folder for the disk image>
set -eu
app="$(cd "$(dirname "$0")/.." && pwd)"
repository="$(cd "$app/.." && pwd)"
mkdir -p "$1"
out="$(cd "$1" && pwd)"

# Programs name the source files they are made of, for their error messages. Of the places that fit, the last one counts.
between="$(printf '\037')"
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=home${between}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo${between}--remap-path-prefix=$repository=source"
CFLAGS="-ffile-prefix-map=$HOME=home"
CXXFLAGS="$CFLAGS"
export CARGO_ENCODED_RUSTFLAGS CFLAGS CXXFLAGS

(cd "$repository/engine" && cargo build --release --locked -p paddleocr)
for program in recognise-text-paddleocr find-layout-paddleocr; do
  cp -f "$repository/engine/target/release/$program" "$app/src-tauri/helpers/"
done
for helper in translate-text recognise-text; do
  # What is only for finding faults names folders too.
  strip -S -x "$app/src-tauri/helpers/$helper"
  codesign --force --sign - "$app/src-tauri/helpers/$helper"
done
(cd "$app" && npx tauri build --bundles app)

bundle="$app/src-tauri/target/release/bundle/macos/Wordleaf.app"
codesign --verify --deep --strict "$bundle"
if grep -rlaF "$HOME" "$bundle"; then
  echo "The files above name a folder of this computer." >&2
  exit 1
fi

version="$(plutil -extract CFBundleShortVersionString raw "$bundle/Contents/Info.plist")"
image="$out/Wordleaf-$version.dmg"
uv run --no-project --with dmgbuild==1.6.7 --with pillow==12.0.0 "$app/scripts/make_disk_image.py" "$bundle" "$image"

# The app has to be whole in there as well, or other Macs call it damaged.
opened="$(mktemp -d)"
hdiutil attach -quiet -nobrowse -noautoopen -readonly -mountpoint "$opened" "$image"
trap 'hdiutil detach -quiet "$opened"' EXIT
codesign --verify --deep --strict "$opened/Wordleaf.app"
echo "$image"
