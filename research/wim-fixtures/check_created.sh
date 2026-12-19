#!/usr/bin/env bash
# Read created images with wimlib-imagex and 7-Zip and compare them with the
# folder they were made from. Runs in a container.
#
# Usage: check_created.sh TREE IMAGE...
set -euo pipefail

tree=$(realpath "$1")
shift
work=$(mktemp -d)

files() { (cd "$1" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum); }
folders() { (cd "$1" && find . -mindepth 1 -type d | LC_ALL=C sort); }

files "$tree" > "$work/files"
folders "$tree" > "$work/folders"
echo "$(wc -l < "$work/files") files, $(wc -l < "$work/folders") folders"
for image in "$@"; do
  name=$(basename "$image" .wim)
  wimlib-imagex verify "$image" > "$work/$name.log"
  mkdir "$work/$name.wimlib"
  wimlib-imagex apply "$image" 1 "$work/$name.wimlib" --check >> "$work/$name.log"
  7z t "$image" >> "$work/$name.log"
  7z x -y -o"$work/$name.7zip" "$image" >> "$work/$name.log"
  for reader in wimlib 7zip; do
    files "$work/$name.$reader/$(basename "$tree")" | cmp - "$work/files"
    folders "$work/$name.$reader/$(basename "$tree")" | cmp - "$work/folders"
  done
  echo "$name: $(stat -c %s "$image") bytes; wimlib-imagex and 7-Zip verify it and give equal files and folders"
done
