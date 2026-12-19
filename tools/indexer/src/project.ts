// The state of a commitment, folded from its events.
//
// This is a pure function of the event log (docs/events.md), which is what
// makes the derived tables safe to rebuild: the same log always gives the
// same state. It carries only what events carry. The parties, the terms and
// the deadlines are set at `initialize` and never emitted, so they are not
// here (contracts/escrow/tests/event_sourcing.rs catalogues the same gap);
// `verify` compares everything that *is* derivable against the contract.

export interface EventRow {
  eventId: string;
  ledger: number;
  closedAt: string;
  txHash: string;
  name: string;
  fields: Record<string, any>;
}

export interface CommitmentState {
  created: { ledger: number; closedAt: string; txHash: string } | null;
  meta: { crop: string; region: string; season: string; agreement_hash: string } | null;
  status: string | null;
  buyerReassignedTo: string | null;
  buyerReassignments: number;
  tranches: Record<"1" | "2", { claimed: boolean; reclaimed: boolean }>;
  remainderFunded: boolean;
  floorTopup: { required: { amount: string; deadline: string } | null; funded: boolean };
  delivery: { deliveredQuantity: string; gradeIndex: string; settlementBps: string } | null;
  fx: {
    resolved: boolean;
    adjustedTotal: string;
    shortfall: string;
    shortfallFunded: boolean;
    shortfallDeadline: string;
    quoteStale: boolean;
  };
  dispute: {
    open: boolean;
    preStatus: string | null;
    deadline: string | null;
    flaggedBy: string | null;
    evidence: Array<{ submitter: string; hash: string; index: number }>;
    outcome: string | null;
    escalated: boolean;
  };
  allocation: { memberCount: string; totalShareBps: string } | null;
  arbitration: {
    arbiter: string | null;
    configured: boolean;
    accepted: boolean;
    bondForfeited: boolean;
    ruling: string | null;
  };
  receivable: { lender: string; amountCap: string; revoked: boolean } | null;
  rolledOverFrom: string | null;
  draftExpired: boolean;
  cancelledWithUnwind: boolean;
  payouts: { total: string; byReason: Record<string, string> };
  /** How many of each event name were seen. */
  counts: Record<string, number>;
  unrecognised: number;
  eventCount: number;
  lastLedger: number | null;
}

export function emptyState(): CommitmentState {
  return {
    created: null,
    meta: null,
    status: null,
    buyerReassignedTo: null,
    buyerReassignments: 0,
    tranches: { "1": { claimed: false, reclaimed: false }, "2": { claimed: false, reclaimed: false } },
    remainderFunded: false,
    floorTopup: { required: null, funded: false },
    delivery: null,
    fx: { resolved: false, adjustedTotal: "0", shortfall: "0", shortfallFunded: false, shortfallDeadline: "0", quoteStale: false },
    dispute: { open: false, preStatus: null, deadline: null, flaggedBy: null, evidence: [], outcome: null, escalated: false },
    allocation: null,
    arbitration: { arbiter: null, configured: false, accepted: false, bondForfeited: false, ruling: null },
    receivable: null,
    rolledOverFrom: null,
    draftExpired: false,
    cancelledWithUnwind: false,
    payouts: { total: "0", byReason: {} },
    counts: {},
    unrecognised: 0,
    eventCount: 0,
    lastLedger: null,
  };
}

const text = (v: unknown): string => String(v ?? "");

function addAmount(sum: string, amount: unknown): string {
  return (BigInt(sum) + BigInt(text(amount) || "0")).toString();
}

/** Applies one event. Mutates `state`. */
export function applyEvent(state: CommitmentState, event: EventRow): void {
  const f = event.fields;
  state.eventCount += 1;
  state.lastLedger = event.ledger;
  state.counts[event.name] = (state.counts[event.name] ?? 0) + 1;

  switch (event.name) {
    case "commitment_created":
      state.created = { ledger: event.ledger, closedAt: event.closedAt, txHash: event.txHash };
      state.meta = f.meta
        ? {
            crop: text(f.meta.crop),
            region: text(f.meta.region),
            season: text(f.meta.season),
            agreement_hash: text(f.meta.agreement_hash),
          }
        : null;
      // `initialize` emits no status_changed: Draft is where a commitment begins.
      state.status ??= "Draft";
      break;
    case "status_changed":
      state.status = text(f.to);
      break;
    case "payout": {
      const reason = text(f.reason);
      state.payouts.total = addAmount(state.payouts.total, f.amount);
      state.payouts.byReason[reason] = addAmount(state.payouts.byReason[reason] ?? "0", f.amount);
      break;
    }
    case "tranche_claimed":
      state.tranches[text(f.tranche) as "1" | "2"].claimed = true;
      break;
    case "tranche_reclaimed":
      state.tranches[text(f.tranche) as "1" | "2"].reclaimed = true;
      break;
    case "remainder_funded":
      state.remainderFunded = true;
      break;
    case "fx_shortfall_funded":
      state.fx.shortfallFunded = true;
      break;
    case "buyer_reassigned":
      state.buyerReassignedTo = text(f.new_buyer);
      state.buyerReassignments += 1;
      break;
    case "dispute_flagged":
      state.dispute.open = true;
      state.dispute.preStatus = text(f.pre_status);
      state.dispute.deadline = text(f.deadline);
      state.dispute.flaggedBy = text(f.flagger);
      break;
    case "dispute_ended":
      state.dispute.open = false;
      state.dispute.outcome = text(f.outcome);
      break;
    case "evidence_added":
      state.dispute.evidence.push({ submitter: text(f.submitter), hash: text(f.evidence_hash), index: Number(f.index) });
      break;
    case "dispute_escalated":
      state.dispute.escalated = true;
      break;
    case "dispute_ruled":
      state.arbitration.ruling = text(f.outcome);
      break;
    case "arbiter_configured":
      state.arbitration.arbiter = text(f.arbiter);
      state.arbitration.configured = true;
      break;
    case "arbiter_accepted":
      state.arbitration.accepted = true;
      break;
    case "arbiter_bond_forfeited":
      state.arbitration.bondForfeited = true;
      break;
    case "fx_resolved":
      state.fx.resolved = true;
      state.fx.adjustedTotal = text(f.fx_adjusted_total);
      state.fx.shortfall = text(f.shortfall);
      state.fx.shortfallDeadline = text(f.deadline);
      break;
    case "fx_quote_stale_changed":
      state.fx.quoteStale = Boolean(f.stale);
      break;
    case "delivery_confirmed":
      state.delivery = {
        deliveredQuantity: text(f.delivered_quantity),
        gradeIndex: text(f.grade_index),
        settlementBps: text(f.settlement_bps),
      };
      break;
    case "allocation_recorded":
      state.allocation = { memberCount: text(f.member_count), totalShareBps: text(f.total_share_bps) };
      break;
    case "floor_topup_required":
      state.floorTopup.required = { amount: text(f.amount), deadline: text(f.deadline) };
      break;
    case "floor_topup_funded":
      state.floorTopup.funded = true;
      break;
    case "receivable_assigned":
      state.receivable = { lender: text(f.lender), amountCap: text(f.amount_cap), revoked: false };
      break;
    case "receivable_revoked":
      if (state.receivable) state.receivable.revoked = true;
      break;
    case "escrow_rolled_over":
      state.rolledOverFrom = text(f.previous_escrow);
      break;
    case "draft_expired":
      state.draftExpired = true;
      break;
    case "cancelled_with_unwind":
      state.cancelledWithUnwind = true;
      break;
    case "<unrecognised>":
      state.unrecognised += 1;
      break;
    default:
      // A known event this projection does not need (oracle_config_replaced,
      // yield_*, caller_bounty_paid, ...): counted above, and still in `events`.
      break;
  }
}

/** Folds an event log, in order, into a commitment's state. */
export function fold(events: EventRow[]): CommitmentState {
  const state = emptyState();
  for (const event of events) applyEvent(state, event);
  return state;
}
