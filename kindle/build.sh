#!/bin/sh
# Builds the Kindle program and packs it into dist/scribble-board.zip.
set -eu
cd "$(dirname "$0")"
TARGET=armv7-unknown-linux-musleabihf

rustup target add "$TARGET"
cargo build --release --locked --target "$TARGET" -p scribble-board

rm -rf dist
mkdir -p dist
cp -R package dist/scribble-board
cp "${CARGO_TARGET_DIR:-target}/$TARGET/release/scribble-board" dist/scribble-board/extensions/scribble-board/bin/
(cd dist/scribble-board && zip -qr ../scribble-board.zip .)
echo "Wrote $(pwd)/dist/scribble-board.zip"
