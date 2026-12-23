// The production database path, `pg` over a real Postgres connection.
//
// The other tests drive PGlite directly. This one starts PGlite as a Postgres
// *server* (the wire protocol, on a local port) and connects to it with the
// same `pgDb` the indexer uses, so the driver, the pooling, the parameter and
// array encoding, and the BEGIN/COMMIT/ROLLBACK handling are exercised for
// real rather than assumed.

import assert from "node:assert/strict";
import { createServer } from "node:net";
import test from "node:test";

import { PGlite } from "@electric-sql/pglite";
import { PGLiteSocketServer } from "@electric-sql/pglite-socket";

import { migrate, pgDb } from "../src/db.ts";
import { decodeEvent } from "../src/events.ts";
import { ingestContract } from "../src/ingest.ts";
import { addContract, getCursor, loadEvents } from "../src/store.ts";
import { FakeSource, lifecycle, realSpec } from "./helpers.ts";

async function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const probe = createServer();
    probe.listen(0, "127.0.0.1", () => {
      const { port } = probe.address() as { port: number };
      probe.close(() => resolve(port));
    });
    probe.on("error", reject);
  });
}

test("the pg driver works end to end against a Postgres server", async () => {
  const pglite = await PGlite.create();
  const port = await freePort();
  const server = new PGLiteSocketServer({ db: pglite, port, host: "127.0.0.1" });
  await server.start();
  const db = await pgDb(`postgres://postgres:postgres@127.0.0.1:${port}/postgres`);

  try {
    await migrate(db);
    await migrate(db);

    const id = "CDZZXVGUCLBUTE3WDD6TF2NXPTBPOYTVPPBBIZMSPVIQLUG226XJ4PAN";
    await addContract(db, id, "escrow");
    const result = await ingestContract(db, new FakeSource({ events: lifecycle(), latestLedger: 110 }), { id, kind: "escrow" }, { limit: 4 });
    assert.equal(result.inserted, 10);

    // Text[] and jsonb parameters, and numeric, round-trip through the real driver.
    const events = await loadEvents(db, id);
    assert.equal(events.length, 10);
    assert.equal(events[0].name, "commitment_created");
    const raw = (await db.query("SELECT raw_topics FROM events ORDER BY event_id LIMIT 1")).rows[0].raw_topics;
    assert.ok(Array.isArray(raw) && raw.every((t: unknown) => typeof t === "string"));
    assert.equal((await db.query("SELECT total_paid::text AS t FROM commitments")).rows[0].t, "9007199259740993");
    assert.deepEqual(await getCursor(db, id), { lastLedger: 110, cursor: lifecycle().at(-1)!.id });

    // A transaction commits on success and rolls back on failure.
    await db.transaction(async (tx) => {
      await tx.query("INSERT INTO indexer_contracts (contract_id, kind) VALUES ($1, 'escrow')", ["CCOMMITTED"]);
    });
    await assert.rejects(
      db.transaction(async (tx) => {
        await tx.query("INSERT INTO indexer_contracts (contract_id, kind) VALUES ($1, 'escrow')", ["CROLLEDBACK"]);
        throw new Error("boom");
      }),
      /boom/,
    );
    const ids = (await db.query("SELECT contract_id FROM indexer_contracts ORDER BY contract_id")).rows.map((r) => r.contract_id);
    assert.ok(ids.includes("CCOMMITTED"));
    assert.ok(!ids.includes("CROLLEDBACK"), "a rolled-back insert leaves nothing behind");

    // Decoding is independent of the driver, but pin it here too.
    assert.equal(decodeEvent(realSpec(), lifecycle()[1]).name, "status_changed");
  } finally {
    await db.close();
    await server.stop();
    await pglite.close();
  }
});
