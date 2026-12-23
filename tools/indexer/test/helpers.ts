import { readFileSync } from "node:fs";

import { PGlite } from "@electric-sql/pglite";
import { Address, Keypair, contract, nativeToScVal, xdr } from "@stellar/stellar-sdk";

import type { Db } from "../src/db.ts";
import { migrate } from "../src/db.ts";
import type { RawEvent } from "../src/events.ts";
import type { EventPage, EventSource, Health, PageRequest } from "../src/source.ts";

// ---------------------------------------------------------------------------
// Postgres: PGlite, a real Postgres engine compiled to WebAssembly
// ---------------------------------------------------------------------------

function wrap(pg: { query: PGlite["query"] }, transaction: Db["transaction"]): Db {
  return {
    query: async (sql, params) => ({ rows: (await pg.query(sql, params as any[])).rows as any[] }),
    transaction,
    close: async () => {},
  };
}

export async function freshDb(): Promise<Db> {
  const pg = new PGlite();
  const db: Db = wrap(
    pg as any,
    (fn) => pg.transaction(async (tx) => fn(wrap(tx as any, () => Promise.reject(new Error("transactions do not nest"))))),
  );
  db.close = () => pg.close();
  await migrate(db);
  return db;
}

// ---------------------------------------------------------------------------
// The real contract spec, as extracted by scripts/extract-spec.ts
// ---------------------------------------------------------------------------

export function realSpec(): contract.Spec {
  const fixture = JSON.parse(readFileSync(new URL("../fixtures/escrow-events.spec.json", import.meta.url), "utf8"));
  return new contract.Spec(fixture.entries);
}

// ---------------------------------------------------------------------------
// Events encoded the way docs/events.md says the contract emits them:
// topic 0 is the name as a Symbol, each #[topic] field follows in order, and
// the data is a Map keyed by field name. A unit enum is a one-element Vec
// holding the variant name.
// ---------------------------------------------------------------------------

export const sym = (name: string) => xdr.ScVal.scvSymbol(name);
export const variant = (name: string) => xdr.ScVal.scvVec([sym(name)]);
export const addr = (g: string) => new Address(g).toScVal();
export const i128 = (n: bigint | number) => nativeToScVal(BigInt(n), { type: "i128" });
export const u64 = (n: bigint | number) => nativeToScVal(BigInt(n), { type: "u64" });
export const u32 = (n: number) => xdr.ScVal.scvU32(n);
export const bool = (b: boolean) => xdr.ScVal.scvBool(b);
export const bytes32 = (fill: number) => xdr.ScVal.scvBytes(Buffer.alloc(32, fill));

/** A Soroban map, keyed by symbol and sorted by key as the host requires. */
export const dataMap = (fields: Record<string, xdr.ScVal> = {}) =>
  xdr.ScVal.scvMap(
    Object.keys(fields)
      .sort()
      .map((k) => new xdr.ScMapEntry({ key: sym(k), val: fields[k] })),
  );

export interface Emitted {
  ledger: number;
  /** Position within the ledger; makes the event id unique and ordered. */
  index?: number;
  tx?: string;
  topics: xdr.ScVal[];
  data?: Record<string, xdr.ScVal>;
}

export function rawEvent(name: string, e: Emitted): RawEvent {
  const index = e.index ?? 0;
  return {
    // Same shape as the RPC's ids: zero-padded, so they sort as text.
    id: `${String(e.ledger).padStart(10, "0")}0000-${String(index).padStart(10, "0")}`,
    ledger: e.ledger,
    closedAt: new Date(Date.UTC(2026, 11, 1, 0, 0, e.ledger % 60)).toISOString(),
    txHash: e.tx ?? `tx${e.ledger}`.padEnd(64, "0"),
    topics: [sym(name), ...e.topics].map((t) => t.toXDR("base64")),
    data: dataMap(e.data).toXDR("base64"),
  };
}

export const G = {
  buyer: Keypair.random().publicKey(),
  newBuyer: Keypair.random().publicKey(),
  coop: Keypair.random().publicKey(),
};

/** One full happy-path lifecycle, in ledger order. */
export function lifecycle(): RawEvent[] {
  return [
    rawEvent("commitment_created", {
      ledger: 100,
      topics: [],
      data: {
        meta: xdr.ScVal.scvMap([
          new xdr.ScMapEntry({ key: sym("agreement_hash"), val: bytes32(7) }),
          new xdr.ScMapEntry({ key: sym("crop"), val: sym("MAIZE") }),
          new xdr.ScMapEntry({ key: sym("region"), val: sym("KADUNA") }),
          new xdr.ScMapEntry({ key: sym("season"), val: u32(2026) }),
        ]),
      },
    }),
    rawEvent("status_changed", { ledger: 101, topics: [variant("Draft"), variant("Locked")] }),
    rawEvent("buyer_reassigned", { ledger: 102, topics: [addr(G.buyer), addr(G.newBuyer)] }),
    rawEvent("status_changed", { ledger: 103, topics: [variant("Locked"), variant("Advance1Released")] }),
    rawEvent("tranche_claimed", { ledger: 104, topics: [u32(1)], data: { to: addr(G.coop), amount: i128(15_000_000) } }),
    rawEvent("remainder_funded", { ledger: 105, topics: [], data: { from: addr(G.newBuyer), amount: i128(65_000_000) } }),
    rawEvent("delivery_confirmed", { ledger: 106, topics: [u32(1)], data: { delivered_quantity: u32(950), settlement_bps: u32(9000) } }),
    rawEvent("status_changed", { ledger: 107, topics: [variant("Advance1Released"), variant("Settled")] }),
    // i128 amounts above 2^53 must survive: they are not representable as a JS number.
    rawEvent("payout", { ledger: 107, index: 1, topics: [sym("coop_pay")], data: { to: addr(G.coop), amount: i128(9_007_199_254_740_993n) } }),
    rawEvent("payout", { ledger: 107, index: 2, topics: [sym("refund")], data: { to: addr(G.newBuyer), amount: i128(5_000_000) } }),
  ];
}

// ---------------------------------------------------------------------------
// A fake RPC with real paging semantics
// ---------------------------------------------------------------------------

export interface FakeOptions {
  events: RawEvent[];
  latestLedger?: number;
  oldestLedger?: number;
  /** Throws on the n-th call to page() (1-based), to simulate a crash mid-run. */
  failOnPage?: number;
}

export class FakeSource implements EventSource {
  calls = 0;
  constructor(public options: FakeOptions, private specs: Record<string, contract.Spec> = {}) {}

  async health(): Promise<Health> {
    return {
      latestLedger: this.options.latestLedger ?? 10_000,
      oldestLedger: this.options.oldestLedger ?? 1,
    };
  }

  async spec(contractId: string) {
    return this.specs[contractId] ?? realSpec();
  }

  async page(request: PageRequest): Promise<EventPage> {
    this.calls += 1;
    if (this.options.failOnPage === this.calls) throw new Error("rpc went away");
    const all = [...this.options.events].sort((a, b) => a.id.localeCompare(b.id));
    const from = request.cursor
      ? all.findIndex((e) => e.id > request.cursor!)
      : all.findIndex((e) => e.ledger >= request.startLedger!);
    const slice = from === -1 ? [] : all.slice(from, from + request.limit);
    return {
      events: slice,
      cursor: slice.length ? slice[slice.length - 1].id : (request.cursor ?? null),
      latestLedger: this.options.latestLedger ?? 10_000,
    };
  }
}
