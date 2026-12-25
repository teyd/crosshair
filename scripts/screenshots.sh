#!/usr/bin/env bash
# Renders the README images into docs/screenshots.
set -euo pipefail
cd "$(dirname "$0")/.."
out=docs/screenshots
mkdir -p "$out"
cargo build --quiet --features snap

snap() { target/debug/crosshair --snap "$out/$1.png" --scene "$2" >/dev/null 2>&1; }
snap settings forest
snap dot dot
snap apps apps
snap app updated
