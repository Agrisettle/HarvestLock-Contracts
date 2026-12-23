# HarvestLock indexer

Soroban RPC keeps events for a limited window (about seven days on the public
networks), so an application that falls behind cannot rebuild a commitment's
history from it. This indexer reads the escrow and factory events into
Postgres and keeps them, so every client has a durable, queryable history.

```text
RPC getEvents ──► decode with the contract's own spec ──► events (the log)
                                                            │
                                  rebuilt wholesale for a contract, as a pure
                                  function of the log
                                                            ▼
                          status_changes · payouts · evidence · commitments
```

It is TypeScript on the Stellar SDK, like the other tools in this repository,
and decodes with the spec embedded in the deployed WASM (the same way
[`tools/event-timeline`](../event-timeline) does), so an event added to the
contract is stored under its documented name as soon as the new WASM is
deployed, with no decoder to write.

## Run it

```sh
cd tools/indexer
npm install

export DATABASE_URL=postgres://user:pass@localhost:5432/harvestlock
export STELLAR_RPC_URL=https://soroban-testnet.stellar.org   # the default

npx tsx src/cli.ts migrate                       # create the schema (safe to repeat)
npx tsx src/cli.ts add C...ESCROW                # follow a commitment
npx tsx src/cli.ts add C...FACTORY --factory     # follow a factory: rollovers add escrows
npx tsx src/cli.ts backfill                      # read everything up to now, once
npx tsx src/cli.ts follow --interval 15          # ...and keep reading
npx tsx src/cli.ts status
```

No Postgres to hand? `npx tsx scripts/pglite-server.ts` starts a throwaway,
in-memory one and prints the `DATABASE_URL`.

## What is stored

[`schema.sql`](schema.sql) is idempotent. `events` is the source of truth; the
other tables are derived from it for convenience.

| Table | Holds |
| --- | --- |
| `events` | Every event, decoded (`name`, `fields` as JSON) and raw (base64 XDR), keyed by `(contract_id, event_id)` |
| `status_changes` | `status_changed`: every transition, in order |
| `payouts` | `payout`: one row per leg, with its [`reason`](../../docs/events.md#payout), recipient and amount |
| `evidence` | `evidence_added`: the on-chain anchors of dispute evidence |
| `commitments` | One row per escrow: the state its events imply, with `state` as the full projection |
| `indexer_contracts`, `indexer_cursors`, `indexer_gaps` | What is followed, how far, and what was lost |

Event names are the ones in [`docs/events.md`](../../docs/events.md): topic 0,
`commitment_created`, `status_changed`, `tranche_claimed`, and so on (the
spec's own name for an event is its Rust type, which is not what anyone
filters on). Amounts are `i128` in the settlement token's smallest unit; they
are stored as `numeric`, and travel as decimal strings in JSON because they do
not fit a JavaScript number.

```sql
-- who was paid what, ever
SELECT recipient, reason, sum(amount) FROM payouts GROUP BY recipient, reason;

-- how long commitments sit in each status
SELECT to_status, count(*) FROM status_changes GROUP BY to_status;
```

## Cursors, idempotency and "reorgs"

- **Checkpoints.** A page of events and the cursor past it are written in one
  transaction. A crash loses at most the page in flight, and the next run
  resumes from the cursor, not from the start.
- **Idempotent upserts.** Events are keyed by the RPC's own event id, so
  reading a page twice stores nothing twice. If the RPC ever serves *different*
  content for an id already stored, the stored copy is replaced and counted,
  not silently kept.
- **Derived tables are a pure function of the log.** They are deleted and
  rebuilt for a contract after each ingest, so they cannot drift.
- **Reorgs.** Stellar closes ledgers by consensus and does not fork, so there
  is no reorg to undo in the Ethereum sense. What *can* go wrong is a range
  that was read wrongly or incompletely; `rewind CONTRACT --from-ledger N`
  forgets everything from ledger `N`, rebuilds, and the next `backfill`
  re-reads it.
- **Gaps are recorded, not hidden.** If the indexer was away longer than the
  RPC retains, the missing ledgers cannot be recovered from RPC. They are
  written to `indexer_gaps` and shown by `status`.

## Verify against the contract

```sh
npx tsx src/cli.ts verify C...ESCROW
```

Rebuilds the commitment from the stored events and compares every field of
`get_commitment_view` that events can reproduce; exits non-zero on a
difference.

### What events cannot tell you

The issue asked to rebuild a commitment's *full* state from events alone. The
events do not carry all of it, and no indexer can recover what is never
emitted. `initialize` emits `commitment_created` with only the immutable
`meta`, so these never appear in the stream:

- the parties' addresses (the buyer only appears if `buyer_reassigned` fires),
  and the token;
- the terms: amounts, basis points, windows, quantity, grade prices;
- `created_at` and the deadlines the contract computes.

[`contracts/escrow/tests/event_sourcing.rs`](../../contracts/escrow/tests/event_sourcing.rs)
catalogues the same gap. `verify` compares what *is* derivable (status, meta,
tranche claims, remainder funding, delivery, FX resolution, an open dispute)
and prints the rest under "not derivable" instead of skipping it quietly.
Filling the parties and terms would need the `initialize` transaction's
arguments (from `getTransaction`, which RPC also retains only briefly), or
emitting them in a future `commitment_created`.

## Scope

- **Factories and escrows.** Escrows are followed individually. A factory's
  `escrow_rolled_over` events add the successor escrow automatically.
  A factory's *first-season* deployments emit no event the indexer can follow,
  so those escrows are added with `add`.
- **The receipt registry** named in the issue is not in this repository (the
  contracts here are the escrow and the factory), so there is nothing to
  ingest for it yet. Adding a contract kind is a matter of its event reducer.

## Tests

```sh
npm test
npm run typecheck
```

The SQL runs on **real Postgres** in the tests: PGlite, Postgres compiled to
WebAssembly, so no Docker or server is needed. `test/pg-driver.test.ts` serves
it over the Postgres wire protocol and drives it through the same `pg` driver
production uses.

Be clear about what the event fixtures are. They are **not recorded from
testnet**: the repository's testnet commitments are past RPC's retention window,
and a new one cannot be initialised at today's testnet rent rates. They are
encoded exactly as [`docs/events.md`](../../docs/events.md) says the contract
emits them, then decoded with the **real contract spec**, extracted from the
built WASM into [`fixtures/escrow-events.spec.json`](fixtures/escrow-events.spec.json)
by `scripts/extract-spec.ts` (re-run it when the contract's events change). The
RPC side (`rpcSource`: event ids, base64 topics, cursor paging) was checked by
hand against live testnet.
