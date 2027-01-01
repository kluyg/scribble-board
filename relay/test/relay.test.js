import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { Miniflare } from "miniflare";

const token = (letter) => letter.repeat(43);
let relay;

before(() => {
  relay = new Miniflare({
    modules: [{ type: "ESModule", path: new URL("../src/index.js", import.meta.url).pathname }],
    compatibilityDate: "2026-08-01",
    bindings: { MAX_BOARDS: "3" },
    durableObjects: {
      BOARDS: { className: "Board", useSQLite: true },
      GUESTS: { className: "GuestList", useSQLite: true },
    },
  });
});
after(() => relay.dispose());

async function call(who, body, { method = "POST", path = "/v1/sync" } = {}) {
  const answer = await relay.dispatchFetch(`http://relay${path}`, {
    method,
    headers: who ? { authorization: `Bearer ${who}` } : {},
    body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body),
  });
  return { status: answer.status, ...(await answer.json()) };
}
const sync = (who, since, changes = [], more = {}) => call(who, { since, changes, ...more });

test("notes reach the others, and only them", async () => {
  const [home, other] = [token("a"), token("b")];
  assert.equal((await sync(home, 0)).status, 404);
  const made = await sync(home, 0, [{ id: "1", base: 0, data: "milk" }, { id: "2", base: 0, data: "heart" }], { create: true });
  assert.deepEqual(made, { status: 200, rev: 2, accepted: { 1: 1, 2: 2 }, records: [], more: false });
  assert.deepEqual((await sync(home, 0)).records, [{ id: "1", rev: 1, data: "milk" }, { id: "2", rev: 2, data: "heart" }]);
  assert.deepEqual((await sync(home, 2)).records, []);
  assert.deepEqual((await sync(other, 0, [], { create: true })).records, []);
});

test("an old change is turned down, with what is there now", async () => {
  const home = token("a");
  assert.deepEqual((await sync(home, 2, [{ id: "1", base: 1, data: "milk, eggs" }])).accepted, { 1: 3 });
  const late = await sync(home, 2, [{ id: "1", base: 1, data: "milk, bread" }, { id: "2", base: 2, data: null }]);
  assert.deepEqual(late.accepted, { 2: 4 });
  assert.deepEqual(late.records, [{ id: "1", rev: 3, data: "milk, eggs" }]);
  assert.equal(late.rev, 4);
  // A deleted note stays known as deleted.
  assert.deepEqual((await sync(home, 3)).records, [{ id: "2", rev: 4, data: null }]);
  assert.deepEqual((await sync(home, 4, [{ id: "2", base: 0, data: "again" }])).accepted, {});
});

test("a long answer comes in parts", async () => {
  const home = token("c");
  const big = "x".repeat(900_000);
  for (const id of ["1", "2", "3"]) await sync(home, 0, [{ id, base: 0, data: big }], { create: true });
  const first = await sync(home, 0);
  assert.deepEqual([first.records.length, first.rev, first.more], [2, 2, true]);
  const second = await sync(home, first.rev);
  assert.deepEqual([second.records.length, second.rev, second.more], [1, 3, false]);
});

test("a board that is gone is noticed", async () => {
  const home = token("b");
  assert.equal((await sync(token("d"), 0, [], { create: true })).status, 403);
  assert.equal((await call(home, undefined, { method: "DELETE", path: "/v1/board" })).status, 200);
  assert.equal((await sync(home, 0)).status, 404);
  // That also made room.
  assert.equal((await sync(token("d"), 0, [], { create: true })).status, 200);
  assert.equal((await sync(token("d"), 7)).reset, true);
});

test("nonsense is refused", async () => {
  const home = token("a");
  for (const [who, body, status] of [
    [null, {}, 401],
    ["short", {}, 401],
    [home, "{", 400],
    [home, "null", 400],
    [home, { since: -1, changes: [] }, 400],
    [home, { since: 0 }, 400],
    [home, { since: 0, changes: [null] }, 400],
    [home, { since: 0, changes: [{ id: "../x", base: 0, data: "" }] }, 400],
    [home, { since: 0, changes: [{ id: "1", base: 0, data: 5 }] }, 400],
    [home, { since: 0, changes: [{ id: "1", base: 0, data: "x".repeat(1_000_001) }] }, 400],
    [home, { since: 0, changes: [{ id: "1", base: 0, data: null }, { id: "1", base: 0, data: null }] }, 400],
    [home, "x".repeat((4 << 20) + 1), 413],
  ]) {
    assert.equal((await call(who, body)).status, status, JSON.stringify(body).slice(0, 80));
  }
  assert.equal((await call(home, undefined, { method: "GET", path: "/" })).status, 404);
});
