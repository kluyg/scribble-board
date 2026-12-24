# Scribe test app

A small app that checks the riskiest parts of building for a jailbroken 2022
Kindle Scribe: showing text, typing on an on-screen keyboard and drawing with
the pen. It is written in Rust with [Slint](https://slint.dev).

It works on a 2022 Scribe with firmware 5.20.3.0.2, started from KOReader: typing,
fast pen strokes and turning the Scribe while the app is open.

## Install

You need a jailbroken Scribe with KOReader, or one that runs `.sh` files from
the library.

1. Connect the Scribe by USB.
2. Unzip `scribe-test.zip`. Put `scribe-test` in the Kindle's `extensions`
   folder and `scribe-test.sh` in its `documents` folder. Don't drag the outer
   folders across: on a Mac, choosing "Replace" would delete what is in them.
3. Eject the Kindle and unplug it.

## Start

Hold the Kindle any way up, in portrait or landscape. Then use whichever of these
works.

**From KOReader:** open the `documents` folder in its file browser, hold your
finger on `scribe-test.sh` and choose **Execute shell script**. Then exit
KOReader within 5 minutes. The test app opens a few seconds later. It can't run
while KOReader is open, because KOReader takes touch and the pen for itself.

**From the library:** tap **Scribe test**. This needs the jailbreak hotfix to be
active.

**From KUAL:** choose **Scribe test**. Kindle Modding says KUAL
[isn't supported](https://kindlemodding.org/jailbreaking/faq/migration.html)
from firmware 5.19.4.

To remove it, delete `extensions/scribe-test` and `documents/scribe-test.sh`.

## What to try

1. Type a few words, including capitals, numbers, Delete and Enter.
2. Draw slowly, then quickly, with your palm resting on the screen.
3. Turn the Kindle all four ways while the app is open. The picture, ink, touch
   and pen should all follow. If touch and
   pen end up at the opposite corner, tap the spot opposite the **Flip input**
   button to correct it. In landscape the drawing area is narrower, so wide
   drawings are cut off until you turn back.
4. Turn the pen over to try the eraser, if yours has one. Then tap **Clear**.
5. Tap **Quit**. The Kindle's own screen should come back.

The app closes itself after 10 minutes. If it freezes, the launch script stops
it after 11. If that fails too, hold the power button until the Kindle restarts.

Each run writes `extensions/scribe-test/log.txt` with the firmware version,
screen, pen and motion sensor details, a list of the Kindle's input devices, and
pen timings. It never contains what you type.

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
