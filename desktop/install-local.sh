#!/bin/bash
# Build và cài thẳng vào /Applications (macOS)
set -e
cd "$(dirname "$0")/src-tauri"
cargo tauri build --bundles app --config tauri.local.conf.json
rm -rf /Applications/ShortPilot.app
cp -R ../../target/release/bundle/macos/ShortPilot.app /Applications/
echo "Đã cài /Applications/ShortPilot.app"
