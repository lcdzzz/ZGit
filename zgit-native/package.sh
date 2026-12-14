#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
source env.sh
out="${ZGIT_DIST:-dist}"
app="$out/ZGit.app"
contents="$app/Contents"
mkdir -p build/ZGit.iconset "$contents/MacOS" "$contents/Resources"
cargo build --locked --release
swift -module-cache-path "$PWD/build/SwiftCache" icon.swift
iconutil -c icns -o "$contents/Resources/ZGit.icns" build/ZGit.iconset
cp Info.plist "$contents/"
install -m 755 target/release/zgit-app "$contents/MacOS/ZGit"
plutil -lint "$contents/Info.plist"
codesign --force --sign - --options runtime "$app"
codesign --verify --deep --strict --verbose=2 "$app"
ditto -c -k --keepParent "$app" "$out"/ZGit-arm64.zip
image="$out"/ZGit-arm64.dmg
hdiutil create -quiet -ov -fs HFS+ -volname ZGit -srcfolder "$app" -format UDZO "$image"
hdiutil verify "$image"
