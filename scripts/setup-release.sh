#!/usr/bin/env bash
# Creates the key that signs updates. Run it once, after the GitHub repository exists.
#
# The private half goes straight into a GitHub Actions secret and is kept nowhere else. If that
# secret is lost, installed copies can't be updated anymore and users must download again.
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$(sed -n 's|^repository = "https://github.com/\(.*\)"|\1|p' Cargo.toml)

if gh secret list --repo "$repo" --json name --jq '.[].name' | grep -qx CROSSHAIR_SIGNING_KEY; then
  echo "$repo already has a signing key. A new one would cut off every installed copy." >&2
  exit 1
fi

tools=$(mktemp -d)
trap 'rm -rf "$tools"' EXIT
scripts/signer.sh "$tools"
pair=$("$tools/bin/rune-update-sign" keygen)
sed -n 's/^public_key_hex: //p' <<<"$pair" | tr -d '\n' | gh variable set CROSSHAIR_UPDATE_KEY --repo "$repo"
sed -n 's/^secret_key_base64: //p' <<<"$pair" | tr -d '\n' | gh secret set CROSSHAIR_SIGNING_KEY --repo "$repo"
echo "$repo can now publish signed releases."
