// The mailbox between the board and the phones. See ../../protocol/README.md.
//
// It only ever sees encrypted notes, and who may read a board is whoever knows its
// token. A board is kept under the hash of that token, never the token itself.

import { DurableObject } from "cloudflare:workers";

const MAX_REQUEST = 4 << 20;
const MAX_DATA = 1_000_000;
const MAX_CHANGES = 500;
const MAX_RECORDS = 5000;
/** An answer ends after the record that goes over this many characters. */
const PAGE = 1_000_000;
const ID = /^[A-Za-z0-9-]{1,40}$/;

const reply = (body, status = 200) =>
  Response.json(body, { status, headers: { "cache-control": "no-store" } });
const failure = (status, error) => reply({ error }, status);

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    const [, token] = /^Bearer ([A-Za-z0-9_-]{43})$/.exec(request.headers.get("authorization") ?? "") ?? [];
    if (!token) return failure(401, "no token");
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(token)));
    const name = Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("");
    const board = env.BOARDS.get(env.BOARDS.idFromName(name));
    const guests = env.GUESTS.get(env.GUESTS.idFromName("all"));

    if (pathname === "/v1/board" && request.method === "DELETE") {
      await board.remove();
      await guests.leave(name);
      return reply({});
    }
    if (pathname !== "/v1/sync" || request.method !== "POST") return failure(404, "no such page");

    if (Number(request.headers.get("content-length") ?? 0) > MAX_REQUEST) return failure(413, "too big");
    let body;
    try {
      const text = await request.text();
      if (text.length > MAX_REQUEST) return failure(413, "too big");
      body = JSON.parse(text);
    } catch {
      return failure(400, "not JSON");
    }
    const problem = check(body);
    if (problem) return failure(400, problem);

    let result = await board.sync(body.since, body.changes);
    if (!result) {
      // Only the board itself may make a new one, so that a phone notices when its code
      // doesn't count any more.
      if (body.create !== true) return failure(404, "no such board");
      if (!(await guests.enter(name, Number(env.MAX_BOARDS) || 5))) return failure(403, "no room for another board");
      await board.create();
      result = await board.sync(body.since, body.changes);
    }
    return result.full ? failure(507, "the board is full") : reply(result);
  },
};

function check(body) {
  const whole = (n) => Number.isSafeInteger(n) && n >= 0;
  if (typeof body !== "object" || body === null || !whole(body.since)) return "bad since";
  if (!Array.isArray(body.changes) || body.changes.length > MAX_CHANGES) return "bad changes";
  const seen = new Set();
  for (const change of body.changes) {
    if (typeof change !== "object" || change === null) return "bad change";
    const { id, base, data } = change;
    if (typeof id !== "string" || !ID.test(id) || seen.has(id)) return "bad id";
    seen.add(id);
    if (!whole(base)) return "bad base";
    if (data !== null && (typeof data !== "string" || data.length > MAX_DATA)) return "bad data";
  }
}

/** One household's notes. Everything in `sync` happens at once: nothing else gets between. */
export class Board extends DurableObject {
  get #sql() {
    return this.ctx.storage.sql;
  }

  #exists() {
    return this.#sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'records'").toArray().length > 0;
  }

  create() {
    this.ctx.storage.transactionSync(() => {
      this.#sql.exec("CREATE TABLE IF NOT EXISTS records (id TEXT PRIMARY KEY, rev INTEGER NOT NULL, data TEXT) WITHOUT ROWID");
      this.#sql.exec("CREATE UNIQUE INDEX IF NOT EXISTS by_rev ON records (rev)");
    });
  }

  async remove() {
    await this.ctx.storage.deleteAll();
  }

  /** Nothing if there is no such board. */
  sync(since, changes) {
    if (!this.#exists()) return null;
    return this.ctx.storage.transactionSync(() => {
      const sql = this.#sql;
      let { rev, count } = sql.exec("SELECT COALESCE(MAX(rev), 0) AS rev, COUNT(*) AS count FROM records").one();
      // This isn't the board that they knew. They have to start over.
      if (since > rev) return { reset: true };

      const accepted = {};
      for (const { id, base, data } of changes) {
        const [known] = sql.exec("SELECT rev FROM records WHERE id = ?", id).toArray();
        if ((known?.rev ?? 0) !== base) continue;
        if (!known && ++count > MAX_RECORDS) return { full: true };
        rev += 1;
        sql.exec("INSERT OR REPLACE INTO records (id, rev, data) VALUES (?, ?, ?)", id, rev, data);
        accepted[id] = rev;
      }

      const records = [];
      let size = 0;
      let more = false;
      for (const record of sql.exec("SELECT id, rev, data FROM records WHERE rev > ? ORDER BY rev", since)) {
        if (accepted[record.id] === record.rev) continue;
        if (size > PAGE) {
          more = true;
          break;
        }
        records.push(record);
        size += record.data?.length ?? 0;
      }
      return { rev: more ? records.at(-1).rev : rev, accepted, records, more };
    });
  }
}

/** Counts the boards. */
export class GuestList extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    ctx.storage.sql.exec("CREATE TABLE IF NOT EXISTS boards (name TEXT PRIMARY KEY)");
  }

  enter(name, most) {
    const sql = this.ctx.storage.sql;
    if (sql.exec("SELECT 1 FROM boards WHERE name = ?", name).toArray().length) return true;
    if (sql.exec("SELECT COUNT(*) AS count FROM boards").one().count >= most) return false;
    sql.exec("INSERT INTO boards VALUES (?)", name);
    return true;
  }

  leave(name) {
    this.ctx.storage.sql.exec("DELETE FROM boards WHERE name = ?", name);
  }
}
