# Scribble Board

A helper for the fridge or the kitchen counter, on a jailbroken 2022 Kindle Scribe.
Its home screen shows the time and the notes at a glance: the note opened last is big,
with the clock above it and four more notes. Tap the clock or a note to open its app:

- **Notes**: a shared board. Anyone at home can type a note, draw one with the
  pen or make a list, check it off and delete it. The note opened last fills two thirds of the
  screen, with the others as small ones beside or below it. Tap a small note to make
  it the big one, and tap the big one to edit it.
- **Clock**: the time and date, as large as fits.
- **Weather**: the temperature now, the next hours and the next six days, for a town
  that you choose. It is also next to the clock. Without a town there is no weather, and
  the app never goes online.
- **Settings**: a 24-hour or 12-hour clock, also for the times on notes, the town for the
  weather, °C or °F, phones, and closing the app.

With the [iPhone app](../ios/README.md), notes can also be read and written away from home.

![The home screen in portrait, with the clock, a drawn heart as the big note and four small notes, and in landscape, with the big note on the left](docs/home.png)

![Notes in portrait, with a drawn heart as the big note and four small notes below it, and in landscape, with a typed list on the left and six small notes on the right](docs/notes.png)

![A shopping list as the big note: in portrait on the home screen with five items, and in landscape in Notes with 20 items on two pages](docs/lists.png)

![The home screen in portrait and landscape, with the temperature next to the clock](docs/home-weather.png)

![The Weather app in portrait and landscape: the weather now, the next hours and six days](docs/weather.png)

![The settings and the clock](docs/settings-clock.png)

Everything turns with the Scribe, in portrait and landscape, either way up.

It is written in Rust with [Slint](https://slint.dev).

Made for firmware 5.20.3.0.2, where it was tried on a Scribe and works.

## Install

You need a jailbroken Scribe with KOReader, and `scribble-board.zip`. There is no
download yet, so [build it](#build) first.

1. Close the app if it is open, then connect the Scribe by USB.
2. Unzip `scribble-board.zip`. Put its `extensions/scribble-board` folder in the
   Kindle's `extensions` folder, and `documents/scribble-board.sh` in its
   `documents` folder. Don't drag the outer folders across: on a Mac, choosing
   "Replace" would delete what is in them.
3. Eject the Kindle and unplug it.

To update, replace the `extensions/scribble-board` folder with the new one. Notes, phones
and settings stay.

If the Kindle has a passcode, turn it off. It can keep apps from noticing that the
Kindle woke up.

## Start

In KOReader's file browser, open the `documents` folder, hold your finger on
`scribble-board.sh` and choose **Execute shell script**. Then exit KOReader within
5 minutes. The home screen opens a few seconds later. It can't run while KOReader is open,
because KOReader takes touch and the pen for itself.

**Close Scribble Board** in Settings brings the Kindle's own screen back. If the app
hangs for about a minute, it is closed the same way, and `log.txt` says what it hung in. If
even that doesn't work, hold the power button until the Kindle restarts.

## Sleep

Without a touch the app goes back to the home screen and rests: after a minute on the
home screen or the clock, 2 minutes in the notes or Settings, and 5 while a note is
open. The open note is saved first. The clock stays open if that is what was on the
screen. A press of the power button does the same right away.

While resting, the buttons are hidden, the front light is off and the Kindle is
suspended. It wakes for a moment every minute to draw the new time. Press the power
button to use it again.

![The home screen while resting, in portrait and landscape: the clock and the notes stay, and a line about the power button takes the place of the buttons](docs/resting.png)

The Kindle's power manager can't do this, as it stays awake for about a minute after
each wake-up. So the app tells it to keep out (`preventScreenSaver`), sets the wake-up
alarm and suspends the Kindle itself. If the Kindle refuses to suspend, it stays awake:
that costs battery, but the time stays right. `log.txt` gets a line every hour with the
battery level and how often suspending worked.

While the Kindle charges, and for 20 seconds after the cable is pulled out, it isn't
suspended.

If the power manager doesn't keep out, it puts the Kindle to sleep by itself. Then the
notes stay on the screen, without a clock. The Kindle's sleep screen stays away because
the window manager that shows it is paused.

The clock shows the Kindle's own time, so set the time and the time zone there.

## Weather

**Keep Wi-Fi off until you know that system updates are blocked.** Once a Kindle is
online, even briefly, it can update itself, and an update can remove the jailbreak.

1. With Wi-Fi off, open Settings in the app and tap **Choose a town**. This doesn't go
   online yet. If it warns about system updates, stop here and
   [block them](https://kindlemodding.org/jailbreaking/post-jailbreak/disable-ota.html)
   first.
2. Without a warning, tap **Back**, close the app and connect the Kindle to your Wi-Fi
   once, in its own settings. The app uses the networks that are saved there.
3. Open **Choose a town** again, type a name or a postal code, tap **Search**, and pick
   the town from the list. Searching is the first time that the app goes online.

The warning means that the update programs `/usr/bin/otaupd` or `/usr/bin/otav3` are in
place, which the usual ways to block updates rename. The app can't tell about other ways.

The forecast is from [Open-Meteo](https://open-meteo.com) (CC BY 4.0), which is free for
non-commercial use and needs no account. It gets the town's position, to within about a
kilometer, over HTTPS. The town isn't in `log.txt`.

A new forecast comes every four hours between 5:00 and 23:00. Wi-Fi is on only for that
moment, and then goes back to how it was. Each forecast has every hour of a week, so the
temperature stays right in between. If Wi-Fi doesn't work, the last forecast stays, with
its time once it is more than 12 hours old, and the app tries again after 15 minutes, an
hour and then every four hours. **Update** in Weather gets a new one at once.

The town and the last forecast are in `scribble-board/weather.json`. **Change town** in
Settings also has a button to turn the weather off.

## Phones

This needs Wi-Fi, so first see [Weather](#weather) about blocking system updates, and a
[relay](../relay/README.md), whose address is in `extensions/scribble-board/relay.txt`.

Open Settings, tap **Add a phone**, and then **Turn on**. A few seconds later there is a code
to scan with the [iPhone app](../ios/README.md). To see it again for the next phone, tap
**Phones** in Settings. All phones use the same code, and whoever has it can read and
change the notes. **New code** disconnects every phone that was added before. **Turn off**
does too, and deletes the notes at the relay. They stay on the board.

![Adding a phone, with a QR code to scan, and the home screen with notes that came from a phone](docs/phones.png)

The board looks for notes every 30 minutes between 5:00 and 23:00, which the phones can
change to 15 minutes, an hour or 4 hours. It also looks when someone wakes it, and about every
25 seconds while it is awake. Each time it also sends what was changed on it, at the latest
once it rests. Wi-Fi is on only for that moment. Notes that arrive say **New** until someone
opens or checks them.

If the same note was changed on both sides, the changes to a list are put together. Of two
texts or drawings, the later one stays. A note that was deleted on one side and changed on the
other stays too.

Without a phone the board never looks. The code and what was sent are in
`scribble-board/sync.json`. `log.txt` says how long each look took, but not the code.

## Notes

**Draw**, **Type** and **List**, on the home screen or in Notes, start a new note, which
becomes the big one once it is saved.
A drawing has a pen, a marker, an eraser and undo. **Done** saves the note, and a note
left empty is removed. While typing, **Up** and **Down** turn the pages of a note that is
longer than the screen. Notes that are checked off go last. If there are more small
notes than fit, **More** in Notes shows the next ones.

A list has an item on each line. When it is the big note, on the home screen or in
Notes, tap an item to check it off or to uncheck it. **Add** opens the list for typing on
a new line at the end, where the other items can be changed too. An item that is changed
there is unchecked again. **Clear checked** removes the checked items for good, without
asking. A list stays when everything on it is cleared, ready for the next time. A list
that is longer than the note has pages. A small one shows only what is left, with each item
on one line, in smaller text if needed.

Notes are in `scribble-board/notes` on the Kindle's drive, outside the app's folder,
so replacing the app keeps them. Each is a `.json` file, which also has the items of a list, and a drawing also has a
black-and-white `.png` with the same name. The file `last-opened` says which note is
the big one. To reach them by USB, close the app
first. While it is open, USB only charges.

Each start writes a new `extensions/scribble-board/log.txt`, and keeps the one from before
as `log-previous.txt`. They never contain what notes say.

The settings are in `scribble-board/settings.json`.

To remove the app, delete `extensions/scribble-board` and
`documents/scribble-board.sh`. To remove the notes and settings too, delete `scribble-board`.

## Build

With Rust, `clang` and `zip` installed:

```sh
./build.sh
```

With a [relay](../relay/README.md) for phones, give its address:

```sh
RELAY_URL=https://scribble-relay.example.workers.dev ./build.sh
```

This writes `dist/scribble-board.zip`. The program is statically linked, so it
doesn't depend on the libraries in a particular Kindle firmware.

Tests run without a Kindle, and leave pictures of every screen in `target/tmp`:

```sh
cargo test --workspace --lib --tests
```

## Adding an app

The Scribe has one slow processor core and a battery that should last for weeks, so an
app on the home screen has to be light:

- **Never hold up the pen.** Input, drawing and the apps share one thread. Anything that
  can wait, such as the network, goes on a thread of its own, which hands over its result
  with `upgrade_in_event_loop`, as the power `Listener` in `src/main.rs` does.
- **Update rarely.** While resting, the Kindle only wakes for a moment each minute to
  draw the time. Use one of those wake-ups instead of adding more, with
  `Clock::set_errand`, and use Wi-Fi a few times a day, not every minute. Weather, for
  example, is fine when it is hours old. `src/weather.rs` shows how.
- **Show what is known.** Draw the last result at once, with its time, and replace it
  when a new one arrives.
- **Only work on a change.** Keep pictures in the size they are shown in, within a fixed
  amount of memory, as `Thumbnails` in `src/board.rs` does. No animations.

`log.txt` says how long the first picture and each turn took, and every hour how the
battery is doing. Compare them before and after adding an app.

## Layout

- `app/`: the app
  - `src/board.rs`: what the buttons do
  - `src/notes.rs`: the saved notes
  - `src/clock.rs`: the time, and sleeping between minutes
  - `src/weather.rs`: when to get the weather, and showing it
  - `src/forecast.rs`: what the weather service says
  - `src/sync.rs`: when to trade notes with the phones, and adding phones
  - `src/post.rs`: encrypting notes, and what the relay says
  - `src/merge.rs`: a note that was changed on both sides
  - `src/wifi.rs`: going online for a moment
  - `src/settings.rs`: the settings
  - `src/power.rs`: sleeping and waking
  - `src/watchdog.rs`: closes the app if it hangs
  - `ui/`: the interface
- `vendor/slint-backend-kindle/`: the Kindle screen, touch and pen code. See its
  [list of changes](vendor/slint-backend-kindle/CHANGES.md).
- `docs/`: the pictures above
- `package/`: the launcher files copied to the Kindle

## Licenses

The app uses Slint under GPLv3, so the app is GPL-3.0-only. The Kindle backend
is MIT or Apache-2.0. Liberation Sans is under the SIL Open Font License.
