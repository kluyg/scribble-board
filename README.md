# scribble-board

A shared notes board, a clock and the weather for the fridge or the kitchen counter, on a
jailbroken 2022 Kindle Scribe, with an iPhone app for when you are away from it.

- [kindle/](kindle/README.md): the board, and how to install and build it
- [ios/](ios/README.md): the iPhone app and its widgets
- [relay/](relay/README.md): the mailbox between them, which can't read the notes
- [protocol/](protocol/README.md): how notes travel

![The home screen in portrait and landscape, with the clock, a drawn heart as the big note and four small notes](kindle/docs/home.png)

## License

Scribble Board is licensed under the [GNU General Public License, version 3 only](LICENSE)
(GPL-3.0-only). These parts keep their own licenses:

- `kindle/vendor/slint-backend-kindle/`: [MIT](kindle/vendor/slint-backend-kindle/LICENSE-MIT)
  or [Apache-2.0](kindle/vendor/slint-backend-kindle/LICENSE-APACHE)
- `kindle/app/fonts/`: [SIL Open Font License 1.1](kindle/app/fonts/LICENSE-LiberationSans.txt)
