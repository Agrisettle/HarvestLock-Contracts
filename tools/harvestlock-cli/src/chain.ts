// Everything that talks to Soroban RPC. The rest of the CLI is pure
// formatting and argument handling, so this is the seam tests replace.

import {
  Account,
  BASE_FEE,
  Contract,
  StrKey,
  TransactionBuilder,
  contract,
  rpc,
  scValToNative,
  xdr,
} from "@stellar/stellar-sdk";

import { UsageError } from "./args.ts";
import type { Network } from "./network.ts";

/** The slice of `rpc.Server` the CLI uses, so tests can supply a fake. */
export type ServerLike = Pick<
  rpc.Server,
  | "getContractWasmByContractId"
  | "simulateTransaction"
  | "prepareTransaction"
  | "getAccount"
  | "sendTransaction"
  | "getTransaction"
  | "getEvents"
  | "getHealth"
  | "getLatestLedger"
>;

export interface Chain {
  server: ServerLike;
  network: Network;
}

/** A failure with a message fit to show an operator as-is. */
export class ChainError extends Error {}

/**
 * Read-only calls are simulated, which needs a source account but never
 * checks that it exists or signs anything. This is the all-zero account the
 * Stellar CLI uses for the same purpose.
 */
export const READ_SOURCE = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF";

export function requireContractId(raw: string | undefined): string {
  if (!raw) {
    throw new UsageError("a contract ID is required (positional, --contract-id, or HARVESTLOCK_CONTRACT_ID)");
  }
  if (!StrKey.isValidContract(raw)) {
    throw new UsageError(`not a valid contract ID: ${raw}`);
  }
  return raw;
}

/**
 * The contract spec embedded in the deployed WASM (SEP-48). Reading it from
 * the chain, rather than bundling one, means the CLI follows the deployed
 * contract: a new entry point or event needs no CLI release.
 */
export async function loadSpec(chain: Chain, contractId: string): Promise<contract.Spec> {
  try {
    const wasm = await chain.server.getContractWasmByContractId(contractId);
    return contract.Spec.fromWasm(wasm);
  } catch (error) {
    throw new ChainError(
      `could not load the contract spec for ${contractId} on ${chain.network.name}: ${message(error)}\n` +
        "Check the contract ID and --network. A Stellar Asset Contract has no spec, and an " +
        "archived contract has to be restored before it can be read.",
    );
  }
}

/** Names a contract error (`Error(Contract, #3)`) using the spec's error enum. */
export function explainFailure(spec: contract.Spec | undefined, text: string): string {
  const match = /Error\(Contract, #(\d+)\)/.exec(text);
  if (!match || !spec) return text;
  const code = Number(match[1]);
  const known = spec.errorCases().find((c) => c.value === code);
  return known ? `${text}\n  -> contract error ${known.name} (#${code})` : text;
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Simulates a read-only call and returns its decoded result. */
export async function readMethod(
  chain: Chain,
  spec: contract.Spec,
  contractId: string,
  method: string,
  args: Record<string, unknown> = {},
): Promise<unknown> {
  const tx = new TransactionBuilder(new Account(READ_SOURCE, "0"), {
    fee: BASE_FEE,
    networkPassphrase: chain.network.passphrase,
  })
    .addOperation(new Contract(contractId).call(method, ...spec.funcArgsToScVals(method, args)))
    .setTimeout(30)
    .build();

  const sim = await chain.server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) {
    throw new ChainError(`${method} failed: ${explainFailure(spec, sim.error)}`);
  }
  const retval = sim.result?.retval;
  if (!retval) throw new ChainError(`${method} returned no value`);

  const decoded: any = spec.funcResToNative(method, retval);
  // A `Result<T, Error>` output decodes to Ok/Err wrappers.
  if (decoded && typeof decoded.isErr === "function") {
    if (decoded.isErr()) throw new ChainError(`${method} returned a contract error`);
    return decoded.unwrap();
  }
  return decoded;
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

export interface TimelineEntry {
  id: string;
  ledger: number;
  closedAt: string;
  txHash: string;
  event: string;
  data: unknown;
}

export interface TimelineOptions {
  startLedger?: number;
  lookback: number;
  limit: number;
}

/**
 * The event's name as docs/events.md gives it. The spec's own name for an
 * event is its Rust type (`CommitmentCreated`); the documented name, and what
 * every filter and consumer uses, is topic 0: a Symbol (`commitment_created`).
 */
export function documentedName(topic0: xdr.ScVal | undefined, fallback: string): string {
  return topic0?.type === "scvSymbol" ? String(scValToNative(topic0)) : fallback;
}

/** Pages `getEvents` for one contract and decodes each event with the spec. */
export async function readTimeline(
  chain: Chain,
  spec: contract.Spec,
  contractId: string,
  options: TimelineOptions,
): Promise<{ entries: TimelineEntry[]; startLedger: number; latestLedger: number }> {
  const health = await chain.server.getHealth();
  const startLedger = options.startLedger ?? Math.max(health.oldestLedger, health.latestLedger - options.lookback);
  if (startLedger < health.oldestLedger) {
    throw new ChainError(
      `--start-ledger ${startLedger} predates the RPC's retained history (oldest retained: ${health.oldestLedger}). ` +
        "RPC keeps events for a limited window; run an indexer to keep history.",
    );
  }

  const filters: rpc.Api.EventFilter[] = [{ type: "contract", contractIds: [contractId] }];
  const entries: TimelineEntry[] = [];
  const seen = new Set<string>();
  let cursor: string | undefined;

  for (let pages = 0; pages < 10_000; pages += 1) {
    const page = cursor
      ? await chain.server.getEvents({ filters, cursor, limit: options.limit })
      : await chain.server.getEvents({ filters, startLedger, limit: options.limit });

    for (const event of page.events) {
      if (seen.has(event.id)) continue;
      seen.add(event.id);
      const parsed = spec.parseEvent(event.topic, event.value);
      entries.push({
        id: event.id,
        ledger: event.ledger,
        closedAt: event.ledgerClosedAt,
        txHash: event.txHash,
        event: parsed ? documentedName(event.topic[0], parsed.name) : "<unrecognised>",
        data:
          parsed?.data ??
          ({
            topics: event.topic.map((t: xdr.ScVal) => t.toXDR("base64")),
            value: event.value.toXDR("base64"),
          } as const),
      });
    }
    if (page.events.length === 0 || page.cursor === cursor) break;
    cursor = page.cursor;
  }
  return { entries, startLedger, latestLedger: health.latestLedger };
}
