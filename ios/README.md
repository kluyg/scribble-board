# Scribble Board for iPhone

The notes of the [board](../kindle/README.md), from anywhere: read them, type or draw new ones,
check off lists, and choose the big note. It needs iOS 17 or later, and no account.

![Four screens: the board with a drawn heart as the big note, drawing a letter, a shopping list, and how often the board looks for notes](docs/screens.png)

- **Connect**: scan the code on the board once. Everyone at home scans the same one.
- **Blue means waiting.** The board sleeps with Wi-Fi off and only looks now and then, so a
  note from the phone takes up to half an hour, or less than a minute while the board is awake.
  Until then it is blue on the phone. Without a signal, changes stay on the phone and are sent
  later.
- **Widgets**: the big note, a list to check off right on the Home Screen, and a button that
  opens an empty page to draw on, also for the Lock Screen.
- **Board settings**: the board's battery, and how often it looks for notes. The days next to
  each choice are estimates for a full charge. They assume the 3.9% a day that one Scribe
  used with the clock alone, and 15 seconds at 200 mA for each look.

Notes are encrypted on the phone. The [relay](../relay/README.md) that passes them on can't read
them. There are no push messages: the app looks when it is opened and every 20 seconds while
it is open, and the widgets about every half hour, when iOS lets them.

## Put it on a phone

This needs a paid Apple developer account, and a Mac with Xcode and
[XcodeGen](https://github.com/yonaskolb/XcodeGen). Another person's copy of this repository
needs other names than `io.github.kluyg`, in `project.yml`.

```sh
xcodegen
open ScribbleBoard.xcodeproj
```

Under Signing & Capabilities, choose your team for both the app and the widgets. Xcode then
registers their names and the App Group that they share. Connect the iPhone and press Run. The
app works for up to a year, until you run it again.

For more phones, without a cable, use TestFlight:

1. Choose **Any iOS Device** instead of a phone, and then Product, **Archive**.
2. Choose **Distribute App** and **TestFlight Internal Only**. The first time, Xcode asks for
   what App Store Connect needs to know. The name there has to be one that no other app has, and
   isn't the one on the phone.
3. Once Apple has processed it, open the app in
   [App Store Connect](https://appstoreconnect.apple.com/apps), and under TestFlight make a
   group for internal testing. Internal testers have to be users in App Store Connect.

A build works for 90 days.

## Upload without a Mac

GitHub can also build the app and send it to TestFlight. Once:

1. In [Identifiers](https://developer.apple.com/account/resources/identifiers/list), add an App
   Group named `group.io.github.kluyg.scribbleboard`. Then add two App IDs,
   `io.github.kluyg.scribbleboard` and `io.github.kluyg.scribbleboard.widgets`. Turn on
   App Groups for both, and choose that group.
2. In [App Store Connect](https://appstoreconnect.apple.com/apps), add a new iOS app with the
   first of these App IDs.
3. Under Users and Access, Integrations, choose **Request Access** if it is there. Apple decides
   about that, so it can take a while. Then add a team key with the Admin role. Others can't
   sign apps this way. Download it, which works only once.
4. In this repository's settings on GitHub, under Environments, make one named `testflight`
   that only the branch `main` can use, with these secrets:
   - `APPLE_TEAM_ID`: from [Membership details](https://developer.apple.com/account#MembershipDetailsCard)
   - `APP_STORE_KEY_ID` and `APP_STORE_ISSUER_ID`: next to the key
   - `APP_STORE_KEY`: all that is in the `.p8` file

Then, for each version, open Actions on GitHub, choose **TestFlight** and **Run workflow**. Its
build numbers start at 1, so after uploads from Xcode, first raise `MARKETING_VERSION` in
`project.yml`.

## Without a paid account

On a Mac, Xcode can put the app on your own iPhone with a free Apple account. This is the app
without its widgets, as such an account may not get the App Group that they need. With
[XcodeGen](https://github.com/yonaskolb/XcodeGen):

```sh
xcodegen --spec trial.yml
open ScribbleBoardTrial.xcodeproj
```

Choose your team under Signing & Capabilities, connect the iPhone and press Run. After 7 days
the app stops opening until you press Run again. The notes stay.

To change to the app with widgets later, delete this one, install that one and scan the code. What the
board or the relay already has is there again.

## Sample notes

With `-sample` as an argument, the app shows sample notes and never goes online.

## Test

`Core` has everything but the screens, and its tests also run on Linux, without the encryption:

```sh
swift test --package-path Core
```

GitHub runs them on a Mac too, also against the real relay, and uses the app in a simulator.
The pictures of its screens are with each run, under Artifacts.

## Layout

- `Core/`: the notes, encrypting, merging and sending them. It follows
  [protocol/](../protocol/README.md).
- `App/`: the screens
- `Widgets/`: the widgets
- `Shared/`: what the app and the widgets both use
- `UITests/`: uses the app in a simulator
- `project.yml`: what the Xcode project is made from, and `trial.yml`: the same without widgets
