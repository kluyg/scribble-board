# How notes travel

The board sleeps with Wi-Fi off, so nothing can reach it. Instead, the board and the phones
each leave their changes at a small [relay](../relay/README.md) and pick up those of the
others. The relay only sees encrypted notes.

`vectors.json` has examples of everything below. The tests of the Kindle app and of the
iPhone app both use them, so that the two can't drift apart.

## Pairing

The board makes up a key of 32 random bytes, and shows it as a QR code with this address:

    scribbleboard://join?relay=<https address of the relay>&key=<key, base64url without padding>

Whoever has the key can read and change the notes. From it come, with HKDF-SHA256, an empty
salt and 32 bytes of output:

- the **token**, with the info `scribble-board token v1`, in base64url without padding. It
  tells the relay which board is meant.
- the **encryption key**, with the info `scribble-board notes v1`. The relay never gets it.

A new code is a new key, and so another board at the relay. The old one is deleted.

## Records

The relay keeps records. Each has an id of up to 40 letters, digits and hyphens, a revision,
and its data, which is null once the note is deleted. Each change gives the record the next
revision of the whole board, so that "what is new since revision 12" has a simple answer.

The data is JSON, encrypted with ChaCha20-Poly1305. The nonce of 12 random bytes comes first,
then the encrypted text and the tag, all in base64. The id of the record is the additional
authenticated data, so the relay can't swap two notes.

### Notes

The same as the note's `.json` file on the board, with two more fields:

- `png`: for a drawing, its picture in base64. It is 1760 by 1760 pixels, grayscale with
  1 bit, and not interlaced.
- `from`: `board` or `phone`, for who wrote this record. What the board wrote is on the
  board.

### `status`, written by the board only

- `at`: when it was last online, and `next`: when it will look again at the latest, both in
  milliseconds since 1970
- `through`: the revision up to which it knows everything
- `battery`: in percent, or null
- `big`: the id of the big note, or null
- `every`: how often it looks, in minutes

### `wishes`, written by the phones only

- `big`: the id of the note to make the big one, and `big_at`: when that was asked
- `every`: how often to look, in minutes (15, 30, 60 or 240), and `every_at`

The board follows a wish once, when its time is another than that of the last one it
followed. All of these can be missing.

## Syncing

`POST /v1/sync` with `Authorization: Bearer <token>`:

    {"since": 12, "changes": [{"id": "1798105260000", "base": 9, "data": "…"}], "create": true}

- `since`: the revision up to which the sender knows everything
- `base`: the revision of the record that was changed, or 0 for a new one
- `create`: only from the board. Without it, a board that isn't there answers 404.

    {"rev": 14, "accepted": {"1798105260000": 13}, "records": [{"id": "…", "rev": 14, "data": "…"}], "more": false}

- A change is only accepted if nobody else changed the record since `base`. Otherwise its
  current version is among the `records`. The sender merges the two and tries again.
- `records` has what is newer than `since`, except for what was just accepted.
- `rev` is the next `since`. With `more`, ask again right away. A record with a revision that
  the sender already has is to be skipped.
- `{"reset": true}` means that the relay lost its memory. Forget all revisions and start over
  from 0, with every note as a change.

`DELETE /v1/board` deletes everything.

## Merging

Each side remembers every note as it was when it last agreed with the relay: the **base**.
A note that differs from its base was changed here.

When both sides changed a note:

- **Checked off**: what was changed here counts, otherwise what is there.
- **Lists**: item by item. An item is known by its text, and by being the first, second and so
  on with that text. Start with the items there, in their order. Leave out those that were
  removed here. Where an item was checked or unchecked here, that counts. Then add those that
  are new here at the end. Without a base, an item on both sides is checked if it is on either.
- **Text and pictures**: if only one side changed it, that one. If both did, the one with the
  later `updated`, and in a tie the one there. Without a base, both count as changed.
- `updated` is that of the one there if the result is the same as that. Otherwise it is
  one more than the later of the two, and the result is sent as a change.

A note that was deleted on one side and changed on the other is kept.
