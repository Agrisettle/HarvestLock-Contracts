/**
 * packages/projection — reusable TypeScript library
 *
 * Reduces contract events into CommitmentView-shaped state, versioned by
 * contract schema. Lets the API replace chain-read caches with projections
 * and lets any client verify state independently.
 *
 * The reducer mirrors the Rust `event_sourcing.rs` test logic: it folds
 * accumulated contract events into an `IndexerView` and asserts that
 * event-derivable fields match `get_commitment()`.
 */

export interface ProjectionState {
  schemaVersion: number;
  status: string | null;
  advance1Claimed: boolean;
  advance1Expired: boolean;
  advance2Claimed: boolean;
  advance2Expired: boolean;
  remainderFunded: boolean;
  deliveredQuantity: number | null;
  gradeIndex: number | null;
  settlementBps: number | null;
  fxResolved: boolean;
  fxShortfallFunded: boolean;
  buyerReassigned: boolean;
  memberCount: number | null;
  totalShareBps: number | null;
  allocationHistory: Array<[number, number, number]>;
}

export const SCHEMA_VERSION = 1;

/**
 * Minimal event shape as emitted by the contract.
 */
export interface ContractEvent {
  topics: string[];
  data?: Record<string, unknown>;
}

/**
 * Reducer: fold a list of contract events into a ProjectionState.
 */
export function reduceEvents(events: ContractEvent[]): ProjectionState {
  const view: ProjectionState = {
    schemaVersion: SCHEMA_VERSION,
    status: null,
    advance1Claimed: false,
    advance1Expired: false,
    advance2Claimed: false,
    advance2Expired: false,
    remainderFunded: false,
    deliveredQuantity: null,
    gradeIndex: null,
    settlementBps: null,
    fxResolved: false,
    fxShortfallFunded: false,
    buyerReassigned: false,
    memberCount: null,
    totalShareBps: null,
    allocationHistory: [],
  };

  for (const ev of events) {
    const topic = ev.topics[0];
    switch (topic) {
      case "status_changed":
        if (ev.topics.length >= 3) {
          view.status = ev.topics[2];
        }
        break;
      case "tranche_claimed": {
        const tranche = ev.topics[1];
        if (tranche === "1") view.advance1Claimed = true;
        else view.advance2Claimed = true;
        break;
      }
      case "tranche_reclaimed": {
        const tranche = ev.topics[1];
        if (tranche === "1") view.advance1Expired = true;
        else view.advance2Expired = true;
        break;
      }
      case "remainder_funded":
        view.remainderFunded = true;
        break;
      case "delivery_confirmed":
        if (ev.topics.length >= 2) {
          view.gradeIndex = Number(ev.topics[1]);
        }
        if (ev.data) {
          if (ev.data.delivered_quantity !== undefined) {
            view.deliveredQuantity = Number(ev.data.delivered_quantity);
          }
          if (ev.data.settlement_bps !== undefined) {
            view.settlementBps = Number(ev.data.settlement_bps);
          }
        }
        break;
      case "fx_resolved":
        view.fxResolved = true;
        if (ev.data && ev.data.funded === true) {
          view.fxShortfallFunded = true;
        }
        break;
      case "allocation_recorded":
        if (ev.data) {
          const count = Number(ev.data.member_count ?? 0);
          const share = Number(ev.data.total_share_bps ?? 0);
          view.memberCount = count;
          view.totalShareBps = share;
          const version = Number(ev.data.version ?? 1);
          view.allocationHistory.push([version, count, share]);
        }
        break;
      case "buyer_reassigned":
        view.buyerReassigned = true;
        break;
      default:
        break;
    }
  }

  return view;
}

/**
 * Verify that a projection matches a given on-chain view.
 * Returns true if all event-derivable fields match.
 */
export function verifyProjection(
  projected: ProjectionState,
  onChain: Partial<ProjectionState>
): boolean {
  for (const key of Object.keys(onChain) as Array<keyof ProjectionState>) {
    if (onChain[key] !== undefined && projected[key] !== onChain[key]) {
      return false;
    }
  }
  return true;
}
