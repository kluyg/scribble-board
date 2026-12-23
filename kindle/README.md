# Scribe test app

A small app that checks the riskiest parts of building for a jailbroken 2022
Kindle Scribe: showing text, typing on an on-screen keyboard and drawing with
the pen. It is written in Rust with [Slint](https://slint.dev).

**It has not been run on a Scribe yet.**

## Install

You need a jailbroken Scribe with KUAL, or one that runs `.sh` files from the
library.

1. Connect the Scribe by USB.
2. Unzip `scribe-test.zip` and copy the `extensions` and `documents` folders
   to the top level of the Kindle drive. Merge them with the folders there.
3. Eject the Kindle and unplug it.
4. Hold it upright, then open **Scribe test** from KUAL or from the library.

To remove it, delete `extensions/scribe-test` and `documents/scribe-test.sh`.

## What to try

1. Type a few words, including capitals, numbers, Delete and Enter.
2. Draw slowly, then quickly, with your palm resting on the screen.
3. If ink appears at the opposite corner, tap **Flip pen**.
4. Turn the pen over to try the eraser, if yours has one. Then tap **Clear**.
5. Tap **Quit**. The Kindle's own screen should come back.

The app closes itself after 10 minutes. If it freezes, the launch script stops
it after 11. If that fails too, hold the power button until the Kindle restarts.

Each run writes `extensions/scribe-test/log.txt` with the firmware version,
screen and pen details, and pen timings. It never contains what you type.

## Build

With Rust and `zip` installed:

```sh
./build.sh
```

This writes `dist/scribe-test.zip`. The program is statically linked, so it
doesn't depend on the libraries in a particular Kindle firmware.

Tests run without a Kindle:

```sh
cargo test --workspace --lib --tests
```

## Layout

- `app/`: the app and its interface
- `vendor/slint-backend-kindle/`: the Kindle screen, touch and pen code. See its
  [list of changes](vendor/slint-backend-kindle/CHANGES.md).
- `package/`: the launcher files copied to the Kindle

## Licenses

The app uses Slint under GPLv3, so the app is GPL-3.0-only. The Kindle backend
is MIT or Apache-2.0. Liberation Sans is under the SIL Open Font License.
