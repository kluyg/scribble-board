# The relay

A small mailbox on the internet for the notes. The board sleeps with Wi-Fi off, so a phone
can't reach it. Both leave their changes here instead, and pick up those of the others. How
that works is in [protocol/](../protocol/README.md).

It is a [Cloudflare Worker](https://developers.cloudflare.com/workers/) that keeps each board
in a [Durable Object](https://developers.cloudflare.com/durable-objects/). It fits in the free
plan.

It never sees what notes say, or the key. It does see when phones and the board are online,
from which addresses, and how many notes there are and how large.

## Put it online

You need a free Cloudflare account and Node.js.

```sh
npm ci
npx wrangler login
npx wrangler deploy
```

The last one prints the address, such as `https://scribble-relay.<your name>.workers.dev`.
Anyone with the code on the board can see that address. Then
[build the board's app](../kindle/README.md#build) with it.

Strangers who find the address could make boards of their own, so it takes only
`MAX_BOARDS` of them, 5 at first. Change that in `wrangler.jsonc`. Turning the phones off
on the board, or making a new code, deletes the old board here.

## Test

```sh
npm test
```
