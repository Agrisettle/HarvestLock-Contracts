#!/usr/bin/env -S npx tsx
// harvestlock indexer: durable Postgres history for escrow and factory events.
//
//   DATABASE_URL=postgres://... npx tsx src/cli.ts migrate
//   npx tsx src/cli.ts add C... [--factory]
//   npx tsx src/cli.ts backfill [--contract C...] [--from-ledger N]
//   npx tsx src/cli.ts follow [--interval SECONDS]
//   npx tsx src/cli.ts verify C...
//   npx tsx src/cli.ts rewind C... --from-ledger N
//   npx tsx src/cli.ts status

import { pathToFileURL } from "node:url";

import { StrKey, rpc } from "@stellar/stellar-sdk";

import { migrate, pgDb, type Db } from "./db.ts";
import { ingestContract } from "./ingest.ts";
import { rpcSource, type EventSource } from "./source.ts";
import { addContract, listContracts, rebuildDerived, rewind } from "./store.ts";
import { compare, readView } from "./verify.ts";

const TESTNET_RPC = "https://soroban-testnet.stellar.org";
const TESTNET_PASSPHRASE = "Test SDF Network ; September 2015";

export const USAGE = `Usage: indexer <command> [options]

Commands:
  migrate                       Create or update the schema (safe to run every start)
  add CONTRACT_ID [--factory]   Follow a commitment, or a factory (rollovers add escrows)
  backfill                      Read every followed contract up to the latest ledger, once
  follow                        Do that forever, every --interval seconds (default 15)
  verify CONTRACT_ID            Rebuild a commitment from stored events and compare it
                                with get_commitment_view
  rewind CONTRACT_ID            Forget events from --from-ledger and read them again
  status                        What is followed, how far, and any gaps

Options:
  --contract ID                 Limit backfill/follow to one contract
  --from-ledger N               First ledger for a contract with no cursor (default: oldest retained)
  --limit N                     Events per RPC page (default 200)
  --interval SECONDS            Pause between rounds in follow (default 15)
  --factory                     With add: the contract is a factory
  --json                        Machine-readable output for verify and status

Environment:
  DATABASE_URL                  Postgres connection string (required)
  STELLAR_RPC_URL               Soroban RPC endpoint (default: testnet)
  STELLAR_NETWORK_PASSPHRASE    Network passphrase (default: testnet)

Soroban RPC keeps events for a limited window. backfill can only reach as far
back as that window; a gap is recorded, not hidden, if the indexer was away
for longer.
`;

interface Parsed {
  command?: string;
  positionals: string[];
  options: Map<string, string>;
  flags: Set<string>;
}

function parse(argv: string[]): Parsed {
  const out: Parsed = { positionals: [], options: new Map(), flags: new Set() };
  const withValue = new Set(["contract", "from-ledger", "limit", "interval"]);
  const flags = new Set(["factory", "json", "help"]);
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a.startsWith("--")) {
      const name = a.slice(2);
      if (flags.has(name)) out.flags.add(name);
      else if (withValue.has(name)) {
        const v = argv[i + 1];
        if (v === undefined) throw new Error(`--${name} requires a value`);
        out.options.set(name, v);
        i += 1;
      } else throw new Error(`unknown option: ${a}`);
    } else if (out.command === undefined) out.command = a;
    else out.positionals.push(a);
  }
  return out;
}

function integer(parsed: Parsed, name: string, fallback?: number): number | undefined {
  const raw = parsed.options.get(name);
  if (raw === undefined) return fallback;
  if (!/^\d+$/.test(raw)) throw new Error(`--${name} must be a non-negative integer`);
  return Number(raw);
}

function contractId(raw: string | undefined): string {
  if (!raw || !StrKey.isValidContract(raw)) throw new Error(`a valid contract ID is required, got ${raw ?? "nothing"}`);
  return raw;
}

async function round(db: Db, source: EventSource, parsed: Parsed): Promise<number> {
  const only = parsed.options.get("contract");
  let failures = 0;
  // A factory can add escrows while it is being read, so loop until none are new.
  const done = new Set<string>();
  for (;;) {
    const todo = (await listContracts(db)).filter((c) => !done.has(c.contract_id) && (!only || c.contract_id === only));
    if (todo.length === 0) return failures;
    for (const c of todo) {
      done.add(c.contract_id);
      try {
        const r = await ingestContract(db, source, { id: c.contract_id, kind: c.kind }, {
          fromLedger: integer(parsed, "from-ledger"),
          limit: integer(parsed, "limit", 200)!,
          log: (line) => console.log(`  ${line}`),
        });
        console.log(
          `${c.contract_id} (${c.kind}): ${r.inserted} new, ${r.replaced} replaced, ${r.unchanged} unchanged; ` +
            `read to ledger ${r.lastLedger}` +
            (r.discovered.length ? `; discovered ${r.discovered.join(", ")}` : "") +
            (r.gap ? `; GAP ${r.gap.from}..${r.gap.to}` : ""),
        );
      } catch (error) {
        failures += 1;
        console.error(`${c.contract_id}: ${error instanceof Error ? error.message : error}`);
      }
    }
  }
}

export async function main(argv: string[]): Promise<number> {
  const parsed = parse(argv);
  if (parsed.flags.has("help") || !parsed.command) {
    process.stdout.write(USAGE);
    return parsed.command || parsed.flags.has("help") ? 0 : 2;
  }
  const url = process.env.DATABASE_URL;
  if (!url) throw new Error("DATABASE_URL is required");
  const rpcUrl = process.env.STELLAR_RPC_URL ?? TESTNET_RPC;
  const passphrase = process.env.STELLAR_NETWORK_PASSPHRASE ?? TESTNET_PASSPHRASE;

  const db = await pgDb(url);
  try {
    await migrate(db);
    const source = rpcSource(rpcUrl);

    switch (parsed.command) {
      case "migrate":
        console.log("schema is up to date");
        return 0;
      case "add": {
        const id = contractId(parsed.positionals[0]);
        const kind = parsed.flags.has("factory") ? "factory" : "escrow";
        console.log((await addContract(db, id, kind)) ? `now following ${id} (${kind})` : `${id} was already followed`);
        return 0;
      }
      case "backfill":
        return (await round(db, source, parsed)) === 0 ? 0 : 1;
      case "follow": {
        const seconds = integer(parsed, "interval", 15)!;
        for (;;) {
          await round(db, source, parsed);
          await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
        }
      }
      case "rewind": {
        const id = contractId(parsed.positionals[0]);
        const from = integer(parsed, "from-ledger");
        if (from === undefined) throw new Error("rewind needs --from-ledger");
        console.log(`removed ${await rewind(db, id, from)} event(s) from ledger ${from}; run backfill to re-read them`);
        return 0;
      }
      case "verify": {
        const id = contractId(parsed.positionals[0]);
        const state = await rebuildDerived(db, id);
        if (state.eventCount === 0) throw new Error(`no stored events for ${id}; run backfill first`);
        const server = new rpc.Server(rpcUrl, { allowHttp: rpcUrl.startsWith("http://") });
        const view = await readView(server, passphrase, await source.spec(id), id);
        const result = compare(state, view);
        if (parsed.flags.has("json")) console.log(JSON.stringify({ contract_id: id, ...result }, null, 2));
        else {
          console.log(`${id}: rebuilt from ${state.eventCount} stored event(s)`);
          console.log(`  matched    ${result.matched.length} field(s): ${result.matched.join(", ")}`);
          for (const m of result.mismatched) {
            console.log(`  MISMATCH   ${m.field}: events say ${JSON.stringify(m.fromEvents)}, contract says ${JSON.stringify(m.fromContract)}`);
          }
          console.log("  not derivable from events:");
          for (const line of result.notDerivable) console.log(`    - ${line}`);
        }
        return result.mismatched.length === 0 ? 0 : 1;
      }
      case "status": {
        const contracts = await listContracts(db);
        const rows = await db.query(
          `SELECT c.contract_id, c.kind, k.last_ledger, k.cursor IS NOT NULL AS has_cursor,
                  (SELECT count(*) FROM events e WHERE e.contract_id = c.contract_id) AS events,
                  (SELECT count(*) FROM indexer_gaps g WHERE g.contract_id = c.contract_id) AS gaps
           FROM indexer_contracts c LEFT JOIN indexer_cursors k USING (contract_id) ORDER BY c.added_at, c.contract_id`,
        );
        if (parsed.flags.has("json")) console.log(JSON.stringify(rows.rows, null, 2));
        else if (contracts.length === 0) console.log("no contracts are followed; add one with `add CONTRACT_ID`");
        else {
          for (const r of rows.rows) {
            console.log(`${r.contract_id}  ${r.kind}  events=${r.events}  read to ledger ${r.last_ledger ?? "(never)"}  gaps=${r.gaps}`);
          }
        }
        return 0;
      }
      default:
        process.stderr.write(`unknown command: ${parsed.command}\n${USAGE}`);
        return 2;
    }
  } finally {
    await db.close();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).then(
    (code) => {
      process.exitCode = code;
    },
    (error) => {
      console.error(`error: ${error instanceof Error ? error.message : error}`);
      process.exitCode = 1;
    },
  );
}
