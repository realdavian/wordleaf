#!/bin/sh
# Puts what the app comes with into src-tauri/helpers: the fonts for PDF files, the programs and the models that read
# text in pictures and find the parts of pages, the programs that run the local model and ask the Mac's own text
# recognition, and the licences of all of it. Build those first (mac-programs/README.md, engine/README.md, engine/fonts/make_fonts.py, engine/text-models/make_text_models.py).
#
#   scripts/collect-helpers.sh <folder with translate-text> <recognise-text>
set -eu
translate_text_folder=$1
recognise_text=$2
app="$(cd "$(dirname "$0")/.." && pwd)"
engine="$app/../engine"
helpers="$app/src-tauri/helpers"
mkdir -p "$helpers/fonts"
cp -f "$translate_text_folder/translate-text" "$recognise_text" "$helpers/"
rm -rf "$helpers/mlx-swift_Cmlx.bundle" "$helpers/text-models"
cp -R "$translate_text_folder/mlx-swift_Cmlx.bundle" "$helpers/"
cp -f "$engine/target/release/recognise-text-paddleocr" "$engine/target/release/find-layout-paddleocr" "$helpers/"
cp -R "$engine/text-models/files" "$helpers/text-models"
cp -f "$engine/fonts/files"/*.ttf "$helpers/fonts/"
# Xcode keeps the packages that translate-text is made of beside what it builds.
python3 "$app/scripts/collect-licences.py" "$translate_text_folder/../../../SourcePackages/checkouts" "$helpers/licences.txt"
echo "Collected in $helpers"
