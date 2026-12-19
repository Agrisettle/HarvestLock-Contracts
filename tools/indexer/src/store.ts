import type { Db } from "./db.ts";
import type { DecodedEvent } from "./events.ts";
import { fold, type CommitmentState, type EventRow } from "./project.ts";

export type Kind = "escrow" | "factory";

export interface ContractRow {
  contract_id: string;
  kind: Kind;
  discovered_from: string | null;
}

export async function addContract(db: Db, id: string, kind: Kind, discoveredFrom?: string): Promise<boolean> {
  const result = await db.query(
    `INSERT INTO indexer_contracts (contract_id, kind, discovered_from)
     VALUES ($1, $2, $3) ON CONFLICT (contract_id) DO NOTHING RETURNING contract_id`,
    [id, kind, discoveredFrom ?? null],
  );
  return result.rows.length > 0;
}

export async function listContracts(db: Db): Promise<ContractRow[]> {
  return (await db.query<ContractRow>("SELECT contract_id, kind, discovered_from FROM indexer_contracts ORDER BY added_at, contract_id")).rows;
}

export interface Cursor {
  lastLedger: number;
  cursor: string | null;
}

export async function getCursor(db: Db, id: string): Promise<Cursor | null> {
  const { rows } = await db.query<{ last_ledger: string; cursor: string | null }>(
    "SELECT last_ledger, cursor FROM indexer_cursors WHERE contract_id = $1",
    [id],
  );
  return rows[0] ? { lastLedger: Number(rows[0].last_ledger), cursor: rows[0].cursor } : null;
}

export interface PageResult {
  inserted: number;
  /** Events already stored whose content differed, so they were overwritten. */
  replaced: number;
  unchanged: number;
}

/**
 * Stores one page of events and moves the cursor past them, in one
 * transaction: the checkpoint never gets ahead of the events it covers, and a
 * crash in between leaves both where they were.
 *
 * The upsert is keyed on the RPC's event id. An event seen again is left
 * alone if it is identical, so re-reading a page is a no-op; if the RPC now
 * serves different content for the same id, the stored copy is replaced
 * rather than silently kept, so the log follows the chain.
 */
export async function storePage(
  db: Db,
  id: string,
  events: DecodedEvent[],
  position: { cursor: string | null; lastLedger: number },
): Promise<PageResult> {
  return db.transaction(async (tx) => {
    const result: PageResult = { inserted: 0, replaced: 0, unchanged: 0 };
    for (const e of events) {
      const { rows } = await tx.query<{ inserted: boolean }>(
        `INSERT INTO events (contract_id, event_id, ledger, closed_at, tx_hash, name, fields, raw_topics, raw_data)
         VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb, $8, $9)
         ON CONFLICT (contract_id, event_id) DO UPDATE SET
           ledger = EXCLUDED.ledger, closed_at = EXCLUDED.closed_at, tx_hash = EXCLUDED.tx_hash,
           name = EXCLUDED.name, fields = EXCLUDED.fields,
           raw_topics = EXCLUDED.raw_topics, raw_data = EXCLUDED.raw_data
         WHERE events.raw_data IS DISTINCT FROM EXCLUDED.raw_data
            OR events.raw_topics IS DISTINCT FROM EXCLUDED.raw_topics
            OR events.tx_hash IS DISTINCT FROM EXCLUDED.tx_hash
            OR events.ledger IS DISTINCT FROM EXCLUDED.ledger
         RETURNING (xmax = 0) AS inserted`,
        [id, e.eventId, e.ledger, e.closedAt, e.txHash, e.name, JSON.stringify(e.fields), e.rawTopics, e.rawData],
      );
      if (rows.length === 0) result.unchanged += 1;
      else if (rows[0].inserted) result.inserted += 1;
      else result.replaced += 1;
    }
    await tx.query(
      `INSERT INTO indexer_cursors (contract_id, last_ledger, cursor, updated_at)
       VALUES ($1, $2, $3, now())
       ON CONFLICT (contract_id) DO UPDATE SET
         last_ledger = GREATEST(indexer_cursors.last_ledger, EXCLUDED.last_ledger),
         cursor = EXCLUDED.cursor, updated_at = now()`,
      [id, position.lastLedger, position.cursor],
    );
    return result;
  });
}

export async function recordGap(db: Db, id: string, from: number, to: number): Promise<void> {
  await db.query(
    `INSERT INTO indexer_gaps (contract_id, from_ledger, to_ledger) VALUES ($1, $2, $3)
     ON CONFLICT (contract_id, from_ledger) DO UPDATE SET to_ledger = EXCLUDED.to_ledger`,
    [id, from, to],
  );
}

export async function loadEvents(db: Db, id: string): Promise<EventRow[]> {
  const { rows } = await db.query<any>(
    `SELECT event_id, ledger, closed_at, tx_hash, name, fields FROM events
     WHERE contract_id = $1 ORDER BY ledger, event_id`,
    [id],
  );
  return rows.map((r) => ({
    eventId: r.event_id,
    ledger: Number(r.ledger),
    closedAt: new Date(r.closed_at).toISOString(),
    txHash: r.tx_hash,
    name: r.name,
    fields: typeof r.fields === "string" ? JSON.parse(r.fields) : r.fields,
  }));
}

/**
 * Forgets everything at or after `fromLedger` for a contract and points the
 * cursor at it, so the next ingest re-reads those ledgers from the RPC. This
 * is the recovery for a range that was read wrongly: it needs no manual SQL,
 * and the derived tables are rebuilt from what remains.
 */
export async function rewind(db: Db, id: string, fromLedger: number): Promise<number> {
  const removed = await db.transaction(async (tx) => {
    const { rows } = await tx.query(`DELETE FROM events WHERE contract_id = $1 AND ledger >= $2 RETURNING event_id`, [id, fromLedger]);
    await tx.query(
      `INSERT INTO indexer_cursors (contract_id, last_ledger, cursor, updated_at) VALUES ($1, $2, NULL, now())
       ON CONFLICT (contract_id) DO UPDATE SET last_ledger = $2, cursor = NULL, updated_at = now()`,
      [id, Math.max(fromLedger - 1, 0)],
    );
    return rows.length;
  });
  await rebuildDerived(db, id);
  return removed;
}

/**
 * Rebuilds every table derived from `events` for one contract, from scratch,
 * in one transaction. The derived tables are a pure function of the log, so
 * there is no incremental state to drift.
 */
export async function rebuildDerived(db: Db, id: string): Promise<CommitmentState> {
  const events = await loadEvents(db, id);
  const state = fold(events);

  await db.transaction(async (tx) => {
    for (const table of ["status_changes", "payouts", "evidence", "commitments"]) {
      await tx.query(`DELETE FROM ${table} WHERE contract_id = $1`, [id]);
    }
    for (const e of events) {
      if (e.name === "status_changed") {
        await tx.query(
          `INSERT INTO status_changes (contract_id, event_id, ledger, closed_at, from_status, to_status)
           VALUES ($1, $2, $3, $4, $5, $6)`,
          [id, e.eventId, e.ledger, e.closedAt, String(e.fields.from), String(e.fields.to)],
        );
      } else if (e.name === "payout") {
        await tx.query(
          `INSERT INTO payouts (contract_id, event_id, ledger, closed_at, reason, recipient, amount)
           VALUES ($1, $2, $3, $4, $5, $6, $7)`,
          [id, e.eventId, e.ledger, e.closedAt, String(e.fields.reason), String(e.fields.to), String(e.fields.amount)],
        );
      } else if (e.name === "evidence_added") {
        await tx.query(
          `INSERT INTO evidence (contract_id, event_id, ledger, closed_at, submitter, evidence_hash, index)
           VALUES ($1, $2, $3, $4, $5, $6, $7)`,
          [id, e.eventId, e.ledger, e.closedAt, String(e.fields.submitter), String(e.fields.evidence_hash), Number(e.fields.index)],
        );
      }
    }
    if (state.eventCount > 0) {
      await tx.query(
        `INSERT INTO commitments (
           contract_id, created_ledger, created_at, created_tx_hash, crop, region, season, agreement_hash,
           status, buyer_reassigned_to, advance1_claimed, advance2_claimed, remainder_funded,
           delivered_quantity, grade_index, settlement_bps, fx_resolved, disputed, total_paid,
           event_count, last_event_ledger, state)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22::jsonb)`,
        [
          id,
          state.created?.ledger ?? null,
          state.created?.closedAt ?? null,
          state.created?.txHash ?? null,
          state.meta?.crop ?? null,
          state.meta?.region ?? null,
          state.meta?.season ?? null,
          state.meta?.agreement_hash ?? null,
          state.status,
          state.buyerReassignedTo,
          state.tranches["1"].claimed,
          state.tranches["2"].claimed,
          state.remainderFunded,
          state.delivery?.deliveredQuantity ?? null,
          state.delivery?.gradeIndex ?? null,
          state.delivery?.settlementBps ?? null,
          state.fx.resolved,
          state.dispute.open,
          state.payouts.total,
          state.eventCount,
          state.lastLedger,
          JSON.stringify(state),
        ],
      );
    }
  });
  return state;
}
