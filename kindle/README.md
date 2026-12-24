# Scribble Board

A shared board for the fridge or the kitchen counter, on a jailbroken 2022 Kindle
Scribe. Anyone at home can type a note or draw one with the pen, check it off and
delete it. The board stays on the screen while the Kindle sleeps. It is written in
Rust with [Slint](https://slint.dev).

Made for firmware 5.20.3.0.2. Typing, the pen and turning the Scribe were confirmed
there with an earlier test app. Sleeping with the board on screen hasn't been
tried on a Scribe yet.

## Install

You need a jailbroken Scribe with KOReader.

1. Connect the Scribe by USB.
2. Unzip `scribble-board.zip`. Put its `extensions/scribble-board` folder in the
   Kindle's `extensions` folder, and `documents/scribble-board.sh` in its
   `documents` folder. Don't drag the outer folders across: on a Mac, choosing
   "Replace" would delete what is in them.
3. Eject the Kindle and unplug it.

If the Kindle has a passcode, turn it off. It can keep apps from noticing that the
Kindle woke up.

## Start

In KOReader's file browser, open the `documents` folder, hold your finger on
`scribble-board.sh` and choose **Execute shell script**. Then exit KOReader within
5 minutes. The board opens a few seconds later. It can't run while KOReader is open,
because KOReader takes touch and the pen for itself.

**Close** on the board brings the Kindle's own screen back. If the board freezes,
hold the power button until the Kindle restarts.

## Sleep

The Kindle sleeps after 2 minutes without a touch, or 5 while a note is open. The
open note is saved first. Press the power button to wake it. It also sleeps on a
press of the power button.

The app leaves the sleeping to the Kindle's own power manager. The Kindle's sleep
screen stays away because the window manager that shows it is paused.

## Notes

Notes are in `scribble-board/notes` on the Kindle's drive, outside the app's folder,
so replacing the app keeps them. Each is a `.json` file, and a drawing also has a
black-and-white `.png` with the same name. To reach them by USB, close the board
first. While it is open, USB only charges.

Each start writes a new `extensions/scribble-board/log.txt`, which never contains
what notes say.

To remove the app, delete `extensions/scribble-board` and
`documents/scribble-board.sh`. To remove the notes too, delete `scribble-board`.

## Build

With Rust and `zip` installed:

```sh
./build.sh
```

This writes `dist/scribble-board.zip`. The program is statically linked, so it
doesn't depend on the libraries in a particular Kindle firmware.

Tests run without a Kindle, and leave pictures of every screen in `target/tmp`:

```sh
cargo test --workspace --lib --tests
```

## Layout

- `app/`: the app
  - `src/board.rs`: what the buttons do
  - `src/notes.rs`: the saved notes
  - `src/power.rs`: sleeping and waking
  - `ui/`: the interface
- `vendor/slint-backend-kindle/`: the Kindle screen, touch and pen code. See its
  [list of changes](vendor/slint-backend-kindle/CHANGES.md).
- `package/`: the launcher files copied to the Kindle

## Licenses

The app uses Slint under GPLv3, so the app is GPL-3.0-only. The Kindle backend
is MIT or Apache-2.0. Liberation Sans is under the SIL Open Font License.
