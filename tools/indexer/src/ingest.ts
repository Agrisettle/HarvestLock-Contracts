import type { Db } from "./db.ts";
import { decodeEvent } from "./events.ts";
import type { EventSource } from "./source.ts";
import {
  addContract,
  getCursor,
  rebuildDerived,
  recordGap,
  storePage,
  type Kind,
  type PageResult,
} from "./store.ts";

export interface IngestOptions {
  /** Where to start a contract that has no cursor yet. Defaults to the oldest retained ledger. */
  fromLedger?: number;
  /** Events per RPC page. */
  limit: number;
  log?: (line: string) => void;
}

export interface IngestResult extends PageResult {
  pages: number;
  /** The latest ledger this contract is known to be fully read to. */
  lastLedger: number;
  /** Ledgers the RPC no longer held when the indexer came back for them. */
  gap: { from: number; to: number } | null;
  /** Escrows found through a factory's rollover events and added to the index. */
  discovered: string[];
}

/**
 * Reads one contract's events from where the cursor left off, stores them, and
 * rebuilds what is derived from them.
 *
 * Safe to run again at any point, from anywhere: pages are stored with the
 * cursor in one transaction, so a crash loses at most the page in flight, and
 * re-reading a page changes nothing.
 */
export async function ingestContract(
  db: Db,
  source: EventSource,
  contract: { id: string; kind: Kind },
  options: IngestOptions,
): Promise<IngestResult> {
  const log = options.log ?? (() => {});
  const health = await source.health();
  const spec = await source.spec(contract.id);
  const saved = await getCursor(db, contract.id);

  let cursor: string | undefined = saved?.cursor ?? undefined;
  let startLedger: number;
  let gap: IngestResult["gap"] = null;

  if (saved) {
    startLedger = saved.lastLedger + 1;
    if (startLedger < health.oldestLedger) {
      // The RPC has moved on while the indexer was away. What is between is
      // unrecoverable from here; say so instead of letting history look whole.
      gap = { from: startLedger, to: health.oldestLedger - 1 };
      await recordGap(db, contract.id, gap.from, gap.to);
      log(`gap: ledgers ${gap.from}..${gap.to} are no longer retained by the RPC`);
      startLedger = health.oldestLedger;
      cursor = undefined;
    }
  } else {
    startLedger = options.fromLedger ?? health.oldestLedger;
    if (startLedger < health.oldestLedger) {
      throw new Error(
        `ledger ${startLedger} is older than the RPC retains (oldest: ${health.oldestLedger}). ` +
          "Soroban RPC keeps events for a limited window; history before it can only come from an " +
          "indexer that was already running.",
      );
    }
  }

  const total: PageResult = { inserted: 0, replaced: 0, unchanged: 0 };
  const discovered: string[] = [];
  let pages = 0;
  let lastLedger = saved?.lastLedger ?? startLedger - 1;

  for (;;) {
    const page = await source.page({
      contractId: contract.id,
      cursor,
      startLedger: cursor ? undefined : startLedger,
      limit: options.limit,
    });
    pages += 1;

    const decoded = page.events.map((raw) => decodeEvent(spec, raw));
    // A full page may be followed by more; a short one means we have caught up
    // to the RPC's latest ledger.
    const caughtUp = page.events.length < options.limit;
    lastLedger = caughtUp
      ? Math.max(lastLedger, page.latestLedger)
      : Math.max(lastLedger, ...decoded.map((e) => e.ledger));

    const stored = await storePage(db, contract.id, decoded, { cursor: page.cursor ?? cursor ?? null, lastLedger });
    total.inserted += stored.inserted;
    total.replaced += stored.replaced;
    total.unchanged += stored.unchanged;

    if (contract.kind === "factory") {
      for (const e of decoded) {
        const next = e.fields.new_escrow;
        if (e.name === "escrow_rolled_over" && typeof next === "string") {
          if (await addContract(db, next, "escrow", contract.id)) discovered.push(next);
        }
      }
    }

    log(`page ${pages}: ${decoded.length} event(s), ${stored.inserted} new`);
    if (caughtUp || !page.cursor || page.cursor === cursor) break;
    cursor = page.cursor;
  }

  if (contract.kind === "escrow") await rebuildDerived(db, contract.id);
  return { ...total, pages, lastLedger, gap, discovered };
}
