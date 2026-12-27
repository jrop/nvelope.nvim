#!/bin/sh
# Publishes the binaries in a folder as the GitHub release of a tag. The release job of
# `.github/workflows/ci.yaml` runs it: `scripts/release.sh v1.2.3 <folder>`.
set -eu
tag="$1"
folder="$2"

# mise and `nvl self-update` find the file of a platform by these names.
cp scripts/install.sh "$folder"
cd "$folder"
set -- nvl-linux-x64 nvl-linux-arm64 nvl-macos-x64 nvl-macos-arm64 \
  nvl-windows-x64.exe nvl-windows-arm64.exe
for file in "$@"; do
  sha256sum "$file" > "$file.sha256"
done

# Only a build of the release job knows its version.
chmod +x nvl-linux-x64
./nvl-linux-x64 --version | grep -q "^nvelope ${tag#v} "

gh release create "$tag" install.sh "$@" ./*.sha256 --generate-notes --verify-tag
