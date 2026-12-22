#!/bin/sh
# Publishes the current v* tag as a GitHub release: `nvl run release`.
set -eu

# `--exact-match` refuses a commit that is not itself tagged, so the version
# stamped below always names this exact release.
tag="$(git describe --tags --exact-match --match 'v*' HEAD 2>/dev/null)" || {
  echo "release: HEAD must be at a v* tag" >&2
  exit 1
}

test -z "$(git status --porcelain)" || {
  echo "release: working tree is not clean" >&2
  exit 1
}

nvl run ci

# Bundle with the checkout's own bundler. --bin adds the shebang, the modeline,
# and the executable bit, and inlines the vendored parser. The output name has
# no .lua extension because it is published as a command. --define replaces the
# version that lua/nvelope/version.lua reads, so the asset names this tag.
nvl \
  bundle --bin --root lua --out dist/nvl \
  --define "vim.g.nvelope_version='${tag#v}'" nvelope

# Only the bundle has the shebang and the inlined parser, so check those.
./dist/nvl --version | grep -q "^nvelope ${tag#v} (Neovim "

# mise installs only a file whose name scores above zero, by naming a platform,
# an archive format, or the repository. `nvl` names none of them, so mise
# installs the tarball, and the curl line and `nvl self-update` download `nvl`.
# Hash from inside dist so each checksum names its file.
(
  cd dist
  tar -czf nvl.tar.gz nvl
  shasum -a 256 nvl > nvl.sha256
  shasum -a 256 nvl.tar.gz > nvl.tar.gz.sha256
)

gh release create "$tag" \
  dist/nvl \
  dist/nvl.sha256 \
  dist/nvl.tar.gz \
  dist/nvl.tar.gz.sha256 \
  --generate-notes \
  --verify-tag
