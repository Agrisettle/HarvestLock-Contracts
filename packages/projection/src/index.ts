/**
 * Rebuilds a HarvestLock commitment's event-derivable state from its event
 * stream alone, with no chain reads (#487).
 *
 * The result has the shape of the matching part of the contract's
 * `get_commitment_view()`, so an API can replace chain-read caches with a
 * projection, and any client can check state independently. It is validated
 * against shared golden fixtures that the Rust test
 * `contracts/escrow/tests/projection_fixtures.rs` generates from the real
 * contract: for every lifecycle fixture the projection equals the view.
 *
 * What events cannot carry is not guessed. Terms, deadlines and the other
 * parties are set at `initialize` and never emitted (see the catalogue at the
 * bottom of `tests/event_sourcing.rs`), so they are absent here; the buyer's
 * initial address is the one value a caller supplies (`genesis`), because
 * `buyer_reassigned` only reports changes.
 *
 * Versioned by contract schema: `CONTRACT_SCHEMA_VERSION` is the
 * `COMMITMENT_VIEW_SCHEMA_VERSION` this reducer was written against. Pass the
 * schema version of the deployment being read as `options.schemaVersion` and a
 * mismatch throws instead of silently mis-folding a changed event shape.
 */

/** `COMMITMENT_VIEW_SCHEMA_VERSION` in `contracts/escrow/src/lib.rs`. */
export const CONTRACT_SCHEMA_VERSION = 8;

export type Status =
  | "Draft"
  | "Locked"
  | "Advance1Released"
  | "CheckpointPassed"
  | "Advance2Released"
  | "ReadyForDelivery"
  | "Delivered"
  | "Settled"
  | "Cancelled"
  | "Defaulted"
  | "Forfeited"
  | "Disputed"
  | "SettledBySplit";

/**
 * One contract event, decoded: `name` is the first topic, `topics` the rest,
 * `data` the event's data map. Enum values are their variant name, `u64` and
 * `i128` are decimal strings, `u32` is a number, addresses are strkeys. This
 * is what `tools/event-timeline --json` and the fixtures produce.
 */
export interface DecodedEvent {
  name: string;
  topics: unknown[];
  data: Record<string, unknown> | null;
}

export interface Genesis {
  /** The buyer passed to `initialize`. */
  buyer: string;
}

export interface Projection {
  schema_version: number;
  status: Status;
  parties: { buyer: string };
  tranches: {
    advance1: { claimed: boolean; expired: boolean };
    advance2: { claimed: boolean; expired: boolean };
  };
  funding: { remainder_funded: boolean };
  delivery: { delivered_quantity: number; grade_index: number; settlement_bps: number };
  fx: {
    resolved: boolean;
    adjusted_total: string;
    shortfall_amount: string;
    shortfall_funded: boolean;
    shortfall_deadline: string;
  };
}

export interface Options {
  /** The deployment's `get_commitment_view().schema_version`, if known. */
  schemaVersion?: number;
}

export function initial(genesis: Genesis): Projection {
  return {
    schema_version: CONTRACT_SCHEMA_VERSION,
    status: "Draft",
    parties: { buyer: genesis.buyer },
    tranches: {
      advance1: { claimed: false, expired: false },
      advance2: { claimed: false, expired: false },
    },
    funding: { remainder_funded: false },
    delivery: { delivered_quantity: 0, grade_index: 0, settlement_bps: 0 },
    fx: {
      resolved: false,
      adjusted_total: "0",
      shortfall_amount: "0",
      shortfall_funded: false,
      shortfall_deadline: "0",
    },
  };
}

function str(v: unknown, what: string): string {
  if (typeof v !== "string") throw new TypeError(`${what}: expected a string, got ${typeof v}`);
  return v;
}

function num(v: unknown, what: string): number {
  if (typeof v !== "number") throw new TypeError(`${what}: expected a number, got ${typeof v}`);
  return v;
}

function field(e: DecodedEvent, key: string): unknown {
  if (e.data === null || !(key in e.data)) {
    throw new TypeError(`${e.name}: missing data field ${key}`);
  }
  return e.data[key];
}

/** Fold one event into the projection. Unknown events are ignored. */
export function apply(state: Projection, e: DecodedEvent): Projection {
  const next: Projection = structuredClone(state);
  switch (e.name) {
    case "status_changed":
      next.status = str(e.topics[1], "status_changed.to") as Status;
      break;
    case "tranche_claimed":
    case "tranche_reclaimed": {
      const tranche = num(e.topics[0], `${e.name}.tranche`);
      const key = e.name === "tranche_claimed" ? "claimed" : "expired";
      if (tranche === 1) next.tranches.advance1[key] = true;
      else if (tranche === 2) next.tranches.advance2[key] = true;
      // Extra tranches (#440) are not part of the projected fields.
      break;
    }
    case "remainder_funded":
      next.funding.remainder_funded = true;
      break;
    case "delivery_confirmed":
      next.delivery = {
        grade_index: num(e.topics[0], "delivery_confirmed.grade_index"),
        delivered_quantity: num(field(e, "delivered_quantity"), "delivered_quantity"),
        settlement_bps: num(field(e, "settlement_bps"), "settlement_bps"),
      };
      break;
    case "buyer_reassigned":
      next.parties.buyer = str(e.topics[1], "buyer_reassigned.new_buyer");
      break;
    case "fx_resolved": {
      const shortfall = str(field(e, "shortfall"), "fx_resolved.shortfall");
      next.fx.resolved = true;
      next.fx.adjusted_total = str(field(e, "fx_adjusted_total"), "fx_adjusted_total");
      next.fx.shortfall_amount = shortfall;
      next.fx.shortfall_deadline = str(field(e, "deadline"), "fx_resolved.deadline");
      // The contract treats "nothing owed" as trivially funded (`resolve_fx_shortfall`).
      next.fx.shortfall_funded = BigInt(shortfall) === 0n;
      break;
    }
    case "fx_shortfall_funded":
      next.fx.shortfall_funded = true;
      break;
    default:
      break;
  }
  return next;
}

/** Rebuild a commitment's projected state from its events, oldest first. */
export function project(
  events: readonly DecodedEvent[],
  genesis: Genesis,
  options: Options = {},
): Projection {
  if (options.schemaVersion !== undefined && options.schemaVersion !== CONTRACT_SCHEMA_VERSION) {
    throw new RangeError(
      `projection is written for contract schema ${CONTRACT_SCHEMA_VERSION}, deployment reports ${options.schemaVersion}`,
    );
  }
  return events.reduce(apply, initial(genesis));
}
