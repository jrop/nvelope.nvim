#!/bin/sh
# Makes the GitHub release of a tag, in three steps that `.github/workflows/ci.yaml` runs:
#   scripts/release.sh draft v1.2.3          creates the draft, which only maintainers see
#   scripts/release.sh add v1.2.3 <file>...  puts files in the release
#   scripts/release.sh publish v1.2.3        checks the files, and makes the release public
# Each step can run again. An example is a build that failed once: when it runs again, it
# finds the release with the files of the other platforms. A maintainer can publish the draft
# before that, and each step still works.
set -eu
step="$1"
tag="$2"
shift 2

case "$step" in
  draft)
    gh release view "$tag" > /dev/null 2>&1 ||
      gh release create "$tag" --draft --generate-notes --verify-tag
    ;;
  add)
    gh release upload "$tag" "$@" --clobber
    ;;
  publish)
    # `gh` finds the repository from a folder inside it.
    folder=$(mktemp -d ./release.XXXXXX)
    folder=$(cd "$folder" && pwd)
    trap 'rm -rf "$folder"' EXIT
    cp scripts/install.sh assets/nvelope.schema.json "$folder"
    cd "$folder"
    # mise and `nvl self-update` find the file of a platform by these names.
    for file in nvl-linux-x64 nvl-linux-arm64 nvl-macos-x64 nvl-macos-arm64 \
      nvl-windows-x64.exe nvl-windows-arm64.exe; do
      gh release download "$tag" --pattern "$file"
      sha256sum "$file" > "$file.sha256"
    done

    # Only a build of a tag knows its version.
    chmod +x nvl-linux-x64
    ./nvl-linux-x64 --version | grep -q "^nvelope ${tag#v} "

    gh release upload "$tag" install.sh nvelope.schema.json ./*.sha256 --clobber
    gh release edit "$tag" --draft=false
    ;;
  *)
    echo "release.sh: no step $step: expected draft, add, or publish" >&2
    exit 1
    ;;
esac
