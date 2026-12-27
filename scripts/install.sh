#!/bin/sh
# Installs the latest nvl for this computer as ~/.local/bin/nvl.
set -eu
releases="${NVL_RELEASES_URL:-https://github.com/jrop/nvelope.nvim/releases/latest/download}"
folder="$HOME/.local/bin"

fail() {
  echo "install nvl: $1" >&2
  exit 1
}

suffix=""
case "$(uname -s)" in
  Linux) system=linux ;;
  Darwin) system=macos ;;
  MINGW* | MSYS*) system=windows suffix=.exe ;;
  *) fail "there is no nvl for $(uname -s)" ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) processor=x64 ;;
  aarch64 | arm64) processor=arm64 ;;
  *) fail "there is no nvl for $(uname -m)" ;;
esac
file="nvl-$system-$processor$suffix"

part="$(mktemp -d)"
trap 'rm -rf "$part"' EXIT
curl -fsSL "$releases/$file" -o "$part/$file"
curl -fsSL "$releases/$file.sha256" -o "$part/$file.sha256"
(
  cd "$part"
  if command -v sha256sum > /dev/null; then
    sha256sum -c "$file.sha256" > /dev/null
  else
    shasum -a 256 -c "$file.sha256" > /dev/null
  fi
) || fail "the download does not match $file.sha256"

mkdir -p "$folder"
chmod +x "$part/$file"
mv "$part/$file" "$folder/nvl$suffix"
echo "installed $("$folder/nvl$suffix" --version | cut -d' ' -f1,2) as $folder/nvl$suffix"
case ":$PATH:" in
  *":$folder:"*) ;;
  *) echo "add $folder to PATH to run it as nvl" ;;
esac
