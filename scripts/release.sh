#!/bin/sh
# Makes the GitHub release of a tag, in three steps that `.github/workflows/ci.yaml` runs:
#   scripts/release.sh draft v1.2.3          creates the draft, with the files that no platform builds
#   scripts/release.sh add v1.2.3 <file>...  puts files in the release, each with its checksum
#   scripts/release.sh publish v1.2.3        checks the files, and makes the release public
# Each step can run again. An example is a build that failed once: when it runs again, it
# finds the release with the files of the other platforms. A maintainer can publish the draft
# before that: each step still works, and so does an install on each platform that is in it.
set -eu
step="$1"
tag="$2"
shift 2

case "$step" in
  draft)
    gh release view "$tag" > /dev/null 2>&1 ||
      gh release create "$tag" --draft --generate-notes --verify-tag
    gh release upload "$tag" scripts/install.sh assets/nvelope.schema.json --clobber
    ;;
  add)
    for file in "$@"; do
      # macOS can lack `sha256sum`.
      if command -v sha256sum > /dev/null; then sum=$(sha256sum < "$file"); else sum=$(shasum -a 256 < "$file"); fi
      echo "${sum%% *}  $file" > "$file.sha256"
      gh release upload "$tag" "$file" "$file.sha256" --clobber
    done
    ;;
  publish)
    # `gh` finds the repository from a folder inside it.
    folder=$(mktemp -d ./release.XXXXXX)
    folder=$(cd "$folder" && pwd)
    trap 'rm -rf "$folder"' EXIT
    cd "$folder"
    # mise and `nvl self-update` find the file of a platform by these names.
    for file in nvl-linux-x64 nvl-linux-arm64 nvl-macos-x64 nvl-macos-arm64 \
      nvl-windows-x64.exe nvl-windows-arm64.exe; do
      gh release download "$tag" --pattern "$file" --pattern "$file.sha256"
      sha256sum -c "$file.sha256"
    done

    # Only a build of a tag knows its version.
    chmod +x nvl-linux-x64
    ./nvl-linux-x64 --version | grep -q "^nvelope ${tag#v} "

    gh release edit "$tag" --draft=false
    ;;
  *)
    echo "release.sh: no step $step: expected draft, add, or publish" >&2
    exit 1
    ;;
esac
