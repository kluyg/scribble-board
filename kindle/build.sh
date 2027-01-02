#!/bin/sh
# Builds the Kindle program and packs it into dist/scribble-board.zip.
# With RELAY_URL set to the address of a relay, phones can be added to the board.
set -eu
cd "$(dirname "$0")"
TARGET=armv7-unknown-linux-musleabihf

rustup target add "$TARGET"
cargo build --release --locked --target "$TARGET" -p scribble-board

rm -rf dist
mkdir -p dist
cp -R package dist/scribble-board
cp "${CARGO_TARGET_DIR:-target}/$TARGET/release/scribble-board" dist/scribble-board/extensions/scribble-board/bin/
if [ -n "${RELAY_URL:-}" ]; then
    case "$RELAY_URL" in
        https://*) echo "$RELAY_URL" > dist/scribble-board/extensions/scribble-board/relay.txt ;;
        *) echo "RELAY_URL has to start with https://" >&2; exit 1 ;;
    esac
else
    echo "Without RELAY_URL, this can't connect to phones."
fi
(cd dist/scribble-board && zip -qr ../scribble-board.zip .)
echo "Wrote $(pwd)/dist/scribble-board.zip"
