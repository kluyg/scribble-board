#!/bin/sh
# Builds the Kindle program and packs it into dist/scribe-test.zip.
set -eu
cd "$(dirname "$0")"
TARGET=armv7-unknown-linux-musleabihf

rustup target add "$TARGET"
cargo build --release --locked --target "$TARGET" -p scribe-test

rm -rf dist
mkdir -p dist
cp -R package dist/scribe-test
cp "${CARGO_TARGET_DIR:-target}/$TARGET/release/scribe-test" dist/scribe-test/extensions/scribe-test/bin/
(cd dist/scribe-test && zip -qr ../scribe-test.zip .)
echo "Wrote $(pwd)/dist/scribe-test.zip"
