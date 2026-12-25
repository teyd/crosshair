#!/usr/bin/env bash
# Builds Rune's signing tool into the directory $1, from the revision the app itself uses.
set -euo pipefail
cd "$(dirname "$0")/.."
rev=$(sed -n 's/^rune-update = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml | head -1)
cargo install --quiet --locked --git https://github.com/anomalyco/rune --rev "$rev" rune-update \
  --no-default-features --features manifest-sign --bin rune-update-sign --root "$1"
