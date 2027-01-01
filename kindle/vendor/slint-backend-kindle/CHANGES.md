# Local changes

This is a copy of [slint-kindle-backend](https://github.com/sverrejb/slint-kindle-backend)
0.7.1, commit 864bb5e3adec8b7728cbc9d5c39e883334a1b3ff, licensed MIT or Apache-2.0.
The examples are left out. These changes were made for the Scribe:

- `src/pen.rs` (new): reads the pen, with pressure and the eraser end.
- `src/ink.rs` (new): holds the open drawing, with pen, marker, eraser and undo, and draws strokes without a Slint redraw. Groups screen updates, so that they don't queue up.
- `src/orientation.rs` (new): turns touch and pen to match how the Scribe is held, and turns everything when it is turned, in portrait and landscape. Replaces upstream's own check at launch, which would turn the Scribe's picture twice.
- `src/power_key.rs` (new): watches the power button.
- `src/power.rs`: adds a suspend that only happens with a wake-up alarm set.
- `src/platform.rs`: handles pen input, suspends when the app asks, ignores input while the app says the Kindle sleeps, can redraw everything without ghosts, turns off cursor blinking, logs how long the first picture and each turn take, and restores the previous screen on exit.
- `src/touch.rs`: ignores touches while the pen is near, so a resting palm does nothing. Programs that the app starts no longer inherit the touch screen. Turning positions moved to `src/orientation.rs`.
- `src/framebuffer/`: adds a fast black-and-white refresh for ink, turns on the MediaTek fast mode, and sets the two history waveforms for MediaTek Kindles.
- `src/lib.rs`: adds the calls for drawings (`load_drawing`, `drawing`, `place_drawing`, `set_pen_tool`, `undo_ink`, `clear_ink`, `on_stroke`), `refresh_screen`, `set_asleep`, `on_input_asleep`, `idle_time`, `suspend`, `on_resume`, `has_power_key` and `on_power_key`.

The example in the crate's documentation needs font files that aren't in the
crate, so its doctest doesn't compile. Run tests with `--lib --tests`.
