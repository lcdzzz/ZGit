#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
source env.sh
out="${ZGIT_DIST:-dist}"
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
./package.sh
unzip -tq "$out"/ZGit-arm64.zip
mkdir -p build/volume
volume="$PWD/build/volume"
hdiutil attach -readonly -nobrowse -mountpoint "$volume" "$out"/ZGit-arm64.dmg
trap 'hdiutil detach "$volume"' EXIT
codesign --verify --deep --strict --verbose=2 "$volume/ZGit.app"
export ZGIT_TEST_EXE="$volume/ZGit.app/Contents/MacOS/ZGit"
cmp "$ZGIT_TEST_EXE" "$out"/ZGit.app/Contents/MacOS/ZGit
file "$ZGIT_TEST_EXE"
cargo test --locked --release -- --include-ignored --test-threads=1 --nocapture
shasum -a 256 "$out"/ZGit-arm64.{zip,dmg}
