import assert from "node:assert/strict";
import test from "node:test";

import { xdr } from "@stellar/stellar-sdk";

import { migrate } from "../src/db.ts";
import { decodeEvent } from "../src/events.ts";
import { ingestContract } from "../src/ingest.ts";
import { fold } from "../src/project.ts";
import { addContract, getCursor, listContracts, loadEvents, rebuildDerived, rewind } from "../src/store.ts";
import { NOT_DERIVABLE, compare } from "../src/verify.ts";
import { FakeSource, G, addr, bytes32, freshDb, i128, lifecycle, rawEvent, realSpec, sym, variant } from "./helpers.ts";

const ESCROW = "CDZZXVGUCLBUTE3WDD6TF2NXPTBPOYTVPPBBIZMSPVIQLUG226XJ4PAN";
const FACTORY = "CDZZZPYQALFRBQAZD5KCW2SZK4ZF455PJVD7H53AGHXTWAJO4BYVPP2V";
const NEXT_ESCROW = "CAFC34O2KANLBWHYIPDT6MHPOETAEM7VXYSLHASJRUHEWUDMHNJW6SDL";

async function followed(kind: "escrow" | "factory" = "escrow") {
  const db = await freshDb();
  await addContract(db, kind === "escrow" ? ESCROW : FACTORY, kind);
  return db;
}

const run = (db: Awaited<ReturnType<typeof freshDb>>, source: FakeSource, id = ESCROW, kind: "escrow" | "factory" = "escrow", limit = 3) =>
  ingestContract(db, source, { id, kind }, { limit });

// ---------------------------------------------------------------------------
// schema and decoding
// ---------------------------------------------------------------------------

test("the schema can be applied again and again", async () => {
  const db = await freshDb();
  await migrate(db);
  await migrate(db);
  const { rows } = await db.query("SELECT count(*)::int AS n FROM information_schema.tables WHERE table_schema = 'public'");
  assert.equal(rows[0].n, 8, "three bookkeeping tables, the event log and four derived tables, and nothing duplicated");
});

test("events decode with the real contract spec, by name, with amounts kept exact", () => {
  const spec = realSpec();
  const [created, status, , , claimed, , , , payout] = lifecycle().map((raw) => decodeEvent(spec, raw));

  assert.equal(created.name, "commitment_created");
  assert.deepEqual(created.fields.meta, { agreement_hash: "07".repeat(32), crop: "MAIZE", region: "KADUNA", season: 2026 });
  assert.equal(status.name, "status_changed");
  assert.deepEqual([status.fields.from, status.fields.to], ["Draft", "Locked"]);
  assert.equal(claimed.name, "tranche_claimed");
  assert.equal(claimed.fields.tranche, 1);
  assert.equal(payout.fields.amount, "9007199254740993", "above 2^53, so it travels as a decimal string");
});

test("an event the spec does not know is kept, raw, rather than dropped", () => {
  const unknown = rawEvent("brand_new_event", { ledger: 5, topics: [], data: { x: i128(1) } });
  const decoded = decodeEvent(realSpec(), unknown);
  assert.equal(decoded.name, "<unrecognised>");
  assert.deepEqual(decoded.rawTopics, unknown.topics);
  assert.equal(decoded.rawData, unknown.data);
});

// ---------------------------------------------------------------------------
// folding events into state
// ---------------------------------------------------------------------------

function rows(raws = lifecycle()) {
  const spec = realSpec();
  return raws.map((raw) => {
    const d = decodeEvent(spec, raw);
    return { eventId: d.eventId, ledger: d.ledger, closedAt: d.closedAt, txHash: d.txHash, name: d.name, fields: d.fields as Record<string, any> };
  });
}

test("a lifecycle folds into the state its events imply", () => {
  const state = fold(rows());
  assert.equal(state.status, "Settled");
  assert.equal(state.meta?.crop, "MAIZE");
  assert.equal(state.buyerReassignedTo, G.newBuyer);
  assert.deepEqual(state.tranches["1"], { claimed: true, reclaimed: false });
  assert.equal(state.tranches["2"].claimed, false);
  assert.equal(state.remainderFunded, true);
  assert.deepEqual(state.delivery, { deliveredQuantity: "950", gradeIndex: "1", settlementBps: "9000" });
  assert.equal(state.payouts.total, "9007199259740993", "9,007,199,254,740,993 + 5,000,000, exactly");
  assert.deepEqual(state.payouts.byReason, { coop_pay: "9007199254740993", refund: "5000000" });
  assert.equal(state.eventCount, 10);
  assert.equal(state.lastLedger, 107);
});

test("folding is deterministic, so the derived tables can always be rebuilt", () => {
  assert.deepEqual(fold(rows()), fold(rows()));
  assert.equal(fold([]).status, null);
});

test("a dispute is opened, evidenced and closed", () => {
  const events = rows([
    rawEvent("commitment_created", { ledger: 1, topics: [], data: { meta: xdr.ScVal.scvMap([
      new xdr.ScMapEntry({ key: sym("agreement_hash"), val: bytes32(1) }),
      new xdr.ScMapEntry({ key: sym("crop"), val: sym("RICE") }),
      new xdr.ScMapEntry({ key: sym("region"), val: sym("X") }),
      new xdr.ScMapEntry({ key: sym("season"), val: xdr.ScVal.scvU32(1) }),
    ]) } }),
    rawEvent("status_changed", { ledger: 2, topics: [variant("Draft"), variant("Disputed")] }),
    rawEvent("evidence_added", { ledger: 2, index: 1, topics: [addr(G.buyer)], data: { evidence_hash: bytes32(9), index: xdr.ScVal.scvU32(0) } }),
  ]);
  const state = fold(events);
  assert.equal(state.status, "Disputed");
  assert.equal(state.dispute.evidence.length, 1);
  assert.equal(state.dispute.evidence[0].hash, "09".repeat(32));
});

// ---------------------------------------------------------------------------
// ingesting
// ---------------------------------------------------------------------------

test("ingest stores every event, advances the cursor, and fills the derived tables", async () => {
  const db = await followed();
  const source = new FakeSource({ events: lifecycle(), latestLedger: 110 });

  const result = await run(db, source);
  assert.equal(result.inserted, 10);
  assert.equal(result.replaced, 0);
  assert.equal(result.pages > 1, true, "ten events at three a page need several pages");
  assert.equal(result.lastLedger, 110, "caught up to the RPC's latest ledger");

  assert.deepEqual(await getCursor(db, ESCROW), { lastLedger: 110, cursor: lifecycle().at(-1)!.id });
  assert.equal((await loadEvents(db, ESCROW)).length, 10);

  const changes = await db.query("SELECT from_status, to_status FROM status_changes ORDER BY ledger");
  assert.deepEqual(changes.rows.map((r) => `${r.from_status}>${r.to_status}`), ["Draft>Locked", "Locked>Advance1Released", "Advance1Released>Settled"]);
  const commitment = (await db.query("SELECT * FROM commitments")).rows[0];
  assert.equal(commitment.status, "Settled");
  assert.equal(commitment.crop, "MAIZE");
  assert.equal(commitment.total_paid, "9007199259740993", "numeric keeps what a double would round");
});

test("reading everything again changes nothing", async () => {
  const db = await followed();
  const source = new FakeSource({ events: lifecycle(), latestLedger: 110 });
  await run(db, source);
  const before = (await db.query("SELECT * FROM events ORDER BY event_id")).rows;

  // Forget the cursor so the whole stream is served again, as after a restore from backup.
  await db.query("DELETE FROM indexer_cursors");
  const again = await run(db, source);
  assert.equal(again.inserted, 0);
  assert.equal(again.replaced, 0);
  assert.equal(again.unchanged, 10);
  assert.deepEqual((await db.query("SELECT * FROM events ORDER BY event_id")).rows, before);
  assert.equal((await db.query("SELECT count(*)::int AS n FROM payouts")).rows[0].n, 2, "the derived rows are not doubled");
});

test("a crash mid-run loses nothing and duplicates nothing", async () => {
  const db = await followed();
  const all = lifecycle();

  const crashing = new FakeSource({ events: all, latestLedger: 110, failOnPage: 3 });
  await assert.rejects(run(db, crashing), /rpc went away/);
  const mid = await getCursor(db, ESCROW);
  assert.equal((await loadEvents(db, ESCROW)).length, 6, "two full pages of three were committed");
  assert.equal(mid!.cursor, all[5].id, "the cursor sits exactly after the last stored event");

  const healthy = new FakeSource({ events: all, latestLedger: 110 });
  const resumed = await run(db, healthy);
  assert.equal(resumed.inserted, 4);
  assert.equal((await loadEvents(db, ESCROW)).length, 10);
  assert.equal(healthy.calls, 2, "it resumed from the cursor, not from the start");
});

test("a page that fails to store leaves the cursor where it was", async () => {
  const db = await followed();
  const events = lifecycle().slice(0, 3);
  // A transaction that throws halfway must roll back events and cursor together.
  const poisoned = { ...events[1], topics: events[1].topics, data: events[1].data, ledger: Number.NaN };
  const source = new FakeSource({ events: [events[0], poisoned as typeof events[0], events[2]] });
  await assert.rejects(run(db, source));
  assert.equal((await loadEvents(db, ESCROW)).length, 0, "nothing from the failed page was kept");
  assert.equal(await getCursor(db, ESCROW), null, "and the cursor did not move");
});

test("if the RPC later serves different content for the same event, the log follows it", async () => {
  const db = await followed();
  const original = lifecycle();
  const source = new FakeSource({ events: original, latestLedger: 110 });
  await run(db, source);

  const changed = original.map((e, i) =>
    i === 4 ? rawEvent("tranche_claimed", { ledger: 104, topics: [xdr.ScVal.scvU32(1)], data: { to: addr(G.coop), amount: i128(1) } }) : e,
  );
  source.options.events = changed;
  await db.query("DELETE FROM indexer_cursors");
  const result = await run(db, source);
  assert.equal(result.replaced, 1);
  assert.equal(result.unchanged, 9);
  const stored = (await loadEvents(db, ESCROW)).find((e) => e.name === "tranche_claimed")!;
  assert.equal(stored.fields.amount, "1");
});

test("rewind forgets a range, and ingesting again restores it", async () => {
  const db = await followed();
  const source = new FakeSource({ events: lifecycle(), latestLedger: 110 });
  await run(db, source);

  const removed = await rewind(db, ESCROW, 105);
  assert.equal(removed, 5, "ledgers 105, 106 and the three at 107");
  assert.equal((await loadEvents(db, ESCROW)).length, 5);
  assert.equal((await db.query("SELECT status FROM commitments")).rows[0].status, "Advance1Released", "derived state was rebuilt from what remains");
  assert.deepEqual(await getCursor(db, ESCROW), { lastLedger: 104, cursor: null });

  const restored = await run(db, source);
  assert.equal(restored.inserted, 5);
  assert.equal((await db.query("SELECT status FROM commitments")).rows[0].status, "Settled");
});

// ---------------------------------------------------------------------------
// retention
// ---------------------------------------------------------------------------

test("a gap is recorded when the RPC forgot ledgers before the indexer came back", async () => {
  const db = await followed();
  await run(db, new FakeSource({ events: lifecycle().slice(0, 4), latestLedger: 110 }));
  const before = await getCursor(db, ESCROW);
  assert.equal(before!.lastLedger, 110);

  // The indexer is away; the RPC's window moves on past ledger 110.
  const later = new FakeSource({ events: lifecycle(), latestLedger: 500, oldestLedger: 300 });
  const result = await run(db, later);
  assert.deepEqual(result.gap, { from: 111, to: 299 });
  const gaps = (await db.query("SELECT from_ledger, to_ledger FROM indexer_gaps")).rows;
  assert.deepEqual(gaps.map((g) => [Number(g.from_ledger), Number(g.to_ledger)]), [[111, 299]]);
});

test("a new contract cannot be started from before the RPC's window", async () => {
  const db = await followed();
  const source = new FakeSource({ events: [], latestLedger: 500, oldestLedger: 300 });
  await assert.rejects(
    ingestContract(db, source, { id: ESCROW, kind: "escrow" }, { limit: 10, fromLedger: 100 }),
    /older than the RPC retains \(oldest: 300\)/,
  );
});

// ---------------------------------------------------------------------------
// factories
// ---------------------------------------------------------------------------

test("a factory's rollover events add the new escrow to the index", async () => {
  const db = await followed("factory");
  const rollover = rawEvent("escrow_rolled_over", {
    ledger: 50,
    topics: [addr("GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF"), addr(NEXT_ESCROW)],
    data: { buyer: addr(G.buyer), cooperative: addr(G.coop) },
  });
  // The topics are contract addresses in real rollovers; build them properly.
  const proper = rawEvent("escrow_rolled_over", {
    ledger: 50,
    topics: [addr(ESCROW), addr(NEXT_ESCROW)],
    data: { buyer: addr(G.buyer), cooperative: addr(G.coop) },
  });
  void rollover;

  const result = await ingestContract(db, new FakeSource({ events: [proper], latestLedger: 60 }), { id: FACTORY, kind: "factory" }, { limit: 10 });
  assert.deepEqual(result.discovered, [NEXT_ESCROW]);
  const contracts = await listContracts(db);
  const found = contracts.find((c) => c.contract_id === NEXT_ESCROW)!;
  assert.deepEqual([found.kind, found.discovered_from], ["escrow", FACTORY]);

  const again = await ingestContract(db, new FakeSource({ events: [proper], latestLedger: 60 }), { id: FACTORY, kind: "factory" }, { limit: 10 });
  assert.deepEqual(again.discovered, [], "found once, not added twice");
});

// ---------------------------------------------------------------------------
// rebuilding from events and comparing with the contract's own view
// ---------------------------------------------------------------------------

/** What get_commitment_view returns for the lifecycle above, for the fields events carry. */
function viewAfterLifecycle(overrides: Record<string, any> = {}) {
  return {
    status: "Settled",
    meta: { crop: "MAIZE", region: "KADUNA", season: 2026, agreement_hash: "07".repeat(32) },
    parties: { buyer: G.newBuyer, cooperative: G.coop },
    tranches: { advance1: { claimed: true }, advance2: { claimed: false } },
    funding: { remainder_funded: true, floor_topup_funded: false },
    delivery: { delivered_quantity: "950", grade_index: "1", settlement_bps: "9000" },
    fx: { resolved: false, adjusted_total: "0", shortfall_amount: "0", shortfall_funded: false, shortfall_deadline: "0", quote_stale: false },
    dispute: { pre_status: "Draft", deadline: "0" },
    ...overrides,
  };
}

test("a commitment rebuilt from stored events matches the contract's view", async () => {
  const db = await followed();
  await run(db, new FakeSource({ events: lifecycle(), latestLedger: 110 }));
  const state = await rebuildDerived(db, ESCROW);

  const result = compare(state, viewAfterLifecycle());
  assert.deepEqual(result.mismatched, []);
  assert.ok(result.matched.includes("status") && result.matched.includes("meta.agreement_hash") && result.matched.includes("parties.buyer"));
  assert.ok(result.matched.length >= 15);
  assert.deepEqual(result.notDerivable, NOT_DERIVABLE, "and it says what events cannot tell");
});

test("a difference between the events and the contract is reported field by field", async () => {
  const state = fold(rows());
  const result = compare(state, viewAfterLifecycle({ status: "Cancelled", delivery: { delivered_quantity: "1", grade_index: "1", settlement_bps: "9000" } }));
  assert.deepEqual(
    result.mismatched.map((m) => [m.field, m.fromEvents, m.fromContract]),
    [["status", "Settled", "Cancelled"], ["delivery.delivered_quantity", "950", "1"]],
  );
});

// ---------------------------------------------------------------------------
// the point of it: SQL over durable history
// ---------------------------------------------------------------------------

test("the history can be queried with ordinary SQL", async () => {
  const db = await followed();
  await run(db, new FakeSource({ events: lifecycle(), latestLedger: 110 }));

  const paid = await db.query(
    "SELECT recipient, sum(amount)::text AS total FROM payouts GROUP BY recipient ORDER BY recipient",
  );
  assert.equal(paid.rows.length, 2);
  assert.equal(paid.rows.find((r) => r.recipient === G.coop)!.total, "9007199254740993");

  const byName = await db.query("SELECT name, count(*)::int AS n FROM events GROUP BY name ORDER BY name");
  assert.deepEqual(byName.rows.find((r) => r.name === "status_changed"), { name: "status_changed", n: 3 });

  const settled = await db.query("SELECT contract_id FROM commitments WHERE status = 'Settled'");
  assert.deepEqual(settled.rows, [{ contract_id: ESCROW }]);
});
