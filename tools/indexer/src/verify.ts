// "Rebuild a commitment from events alone, then compare to get_commitment_view."
//
// Compares every field of the contract's own read model that events can
// reproduce. What they cannot (the parties, the terms, the deadlines) is listed
// in `notDerivable`, not skipped silently: it is the same catalogue as
// contracts/escrow/tests/event_sourcing.rs.

import {
  Account,
  BASE_FEE,
  Contract,
  TransactionBuilder,
  rpc,
  type contract,
} from "@stellar/stellar-sdk";

import { toPlain } from "./events.ts";
import type { CommitmentState } from "./project.ts";

export interface Mismatch {
  field: string;
  fromEvents: unknown;
  fromContract: unknown;
}

export interface Comparison {
  /** Fields compared, and equal. */
  matched: string[];
  mismatched: Mismatch[];
  /** What the view holds that events cannot give. */
  notDerivable: string[];
}

export const NOT_DERIVABLE = [
  "parties.buyer (until reassigned), parties.cooperative, parties.warehouse_operator, parties.token",
  "terms.* (set at initialize, never emitted)",
  "created_at, terms.delivery_deadline, tranches.*.deadline, funding.remainder_deadline",
];

const READ_SOURCE = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF";

/** Reads `get_commitment_view` by simulation, as plain JSON. */
export async function readView(
  server: Pick<rpc.Server, "simulateTransaction">,
  passphrase: string,
  spec: contract.Spec,
  contractId: string,
): Promise<Record<string, any>> {
  const tx = new TransactionBuilder(new Account(READ_SOURCE, "0"), { fee: BASE_FEE, networkPassphrase: passphrase })
    .addOperation(new Contract(contractId).call("get_commitment_view"))
    .setTimeout(30)
    .build();
  const sim = await server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) throw new Error(`get_commitment_view failed: ${sim.error}`);
  const value: any = spec.funcResToNative("get_commitment_view", sim.result!.retval);
  return toPlain(value && typeof value.unwrap === "function" ? value.unwrap() : value) as Record<string, any>;
}

const same = (a: unknown, b: unknown) => String(a) === String(b);

/** Compares the event-derived state with the contract's own view. */
export function compare(state: CommitmentState, view: Record<string, any>): Comparison {
  const matched: string[] = [];
  const mismatched: Mismatch[] = [];
  const check = (field: string, fromEvents: unknown, fromContract: unknown) => {
    if (same(fromEvents, fromContract)) matched.push(field);
    else mismatched.push({ field, fromEvents, fromContract });
  };

  check("status", state.status, view.status);
  if (state.meta) {
    for (const key of ["crop", "region", "season", "agreement_hash"] as const) {
      check(`meta.${key}`, state.meta[key], view.meta?.[key]);
    }
  }
  if (state.buyerReassignedTo) check("parties.buyer", state.buyerReassignedTo, view.parties?.buyer);

  check("tranches.advance1.claimed", state.tranches["1"].claimed, view.tranches?.advance1?.claimed);
  check("tranches.advance2.claimed", state.tranches["2"].claimed, view.tranches?.advance2?.claimed);
  check("funding.remainder_funded", state.remainderFunded, view.funding?.remainder_funded);
  if (view.funding && "floor_topup_funded" in view.funding) {
    check("funding.floor_topup_funded", state.floorTopup.funded, view.funding.floor_topup_funded);
  }

  const delivery = state.delivery ?? { deliveredQuantity: "0", gradeIndex: "0", settlementBps: "0" };
  check("delivery.delivered_quantity", delivery.deliveredQuantity, view.delivery?.delivered_quantity);
  check("delivery.grade_index", delivery.gradeIndex, view.delivery?.grade_index);
  check("delivery.settlement_bps", delivery.settlementBps, view.delivery?.settlement_bps);

  check("fx.resolved", state.fx.resolved, view.fx?.resolved);
  check("fx.adjusted_total", state.fx.adjustedTotal, view.fx?.adjusted_total);
  check("fx.shortfall_amount", state.fx.shortfall, view.fx?.shortfall_amount);
  check("fx.shortfall_funded", state.fx.shortfallFunded, view.fx?.shortfall_funded);
  check("fx.shortfall_deadline", state.fx.shortfallDeadline, view.fx?.shortfall_deadline);
  check("fx.quote_stale", state.fx.quoteStale, view.fx?.quote_stale);

  // The dispute freeze fields only mean something while a dispute is open.
  if (state.status === "Disputed") {
    check("dispute.pre_status", state.dispute.preStatus, view.dispute?.pre_status);
    check("dispute.deadline", state.dispute.deadline, view.dispute?.deadline);
  }
  return { matched, mismatched, notDerivable: NOT_DERIVABLE };
}
