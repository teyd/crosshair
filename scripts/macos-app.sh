#!/usr/bin/env bash
# Wraps the macOS program $1 of version $2 in Crosshair.app and zips it next to the program.
set -euo pipefail
program=$1 version=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
contents="$work/Crosshair.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 "$program" "$contents/MacOS/crosshair"
install -m 644 "$(dirname "$0")/../assets/crosshair.icns" "$contents/Resources/"
cat >"$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>io.github.teyd.Crosshair</string>
  <key>CFBundleName</key><string>Crosshair</string>
  <key>CFBundleExecutable</key><string>crosshair</string>
  <key>CFBundleIconFile</key><string>crosshair</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
ditto -c -k --keepParent "$work/Crosshair.app" "$program.app.zip"
