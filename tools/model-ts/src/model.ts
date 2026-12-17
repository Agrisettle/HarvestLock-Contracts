// An independent TypeScript model of the HarvestLock escrow state machine,
// derived from docs/0002-interface-spec.md (the machine-readable interface
// spec) and NOT from the Rust implementation (issue #475). The point is
// independence: tests/state_machine_model.rs is written by the same people in
// the same language as the contract, so a shared misunderstanding passes both.
// This model re-derives the transitions, guards, auth and money movement from
// the spec, so running it against the real contract via bindings (see
// harness.ts) catches drift on either side.
//
// Monetary values are plain numbers in the deal's settlement-token units.

export type Status =
  | "Draft"
  | "Locked"
  | "Advance1Released"
  | "CheckpointPassed"
  | "Advance2Released"
  | "ReadyForDelivery"
  | "Delivered"
  | "Settled"
  | "Defaulted"
  | "Forfeited"
  | "Cancelled"
  | "Disputed";

export const TERMINAL: readonly Status[] = ["Settled", "Defaulted", "Forfeited", "Cancelled"];

export function isTerminal(s: Status): boolean {
  return TERMINAL.includes(s);
}

export type Party = "buyer" | "cooperative" | "warehouse_operator" | "new_buyer" | "new_operator";

export type Signer = Party;

export interface Terms {
  total_amount: number;
  advance1_bps: number;
  advance2_bps: number;
  claim_window_secs: number;
  remainder_window_secs: number;
  delivery_window_secs: number;
}

export type ErrorName =
  | "InvalidState"
  | "Unauthorized"
  | "LockAfterDeliveryDeadline"
  | "NotYetOpened"
  | "AlreadyClaimed"
  | "AlreadyExpired"
  | "ClaimWindowPassed"
  | "ClaimWindowNotPassed"
  | "RemainderAlreadyFunded"
  | "RemainderWindowPassed"
  | "RemainderWindowNotPassed"
  | "RemainderNotFunded"
  | "DeliveryDeadlineNotPassed"
  | "DeliveryGraceWindowNotPassed"
  | "NotAParty";

export interface State {
  status: Status;
  prevStatus: Status | null; // restored on dispute resolution
  createdAt: number;
  terms: Terms;
  // deadlines (absolute unix seconds); null until the relevant window opens
  deliveryDeadline: number;
  claim1Deadline: number | null;
  claim2Deadline: number | null;
  remainderDeadline: number | null;
  // tranche/funding flags
  advance1Claimed: boolean;
  advance1Expired: boolean;
  advance2Claimed: boolean;
  advance2Expired: boolean;
  remainderFunded: boolean;
  // money
  escrow: number; // tokens currently held by the contract
  paidBuyer: number; // cumulative tokens returned to the buyer
  paidCooperative: number; // cumulative tokens paid to the cooperative
  fundedIn: number; // cumulative tokens the buyer has escrowed
}

export type Action =
  | "lock"
  | "release_advance_1"
  | "claim_advance_1"
  | "reclaim_advance_1"
  | "mark_checkpoint"
  | "release_advance_2"
  | "claim_advance_2"
  | "reclaim_advance_2"
  | "ready_for_delivery"
  | "fund_remainder"
  | "expire_remainder_window"
  | "reclaim_on_nondelivery"
  | "expire_delivery_window"
  | "confirm_delivery"
  | "settle"
  | "cancel"
  | "flag_dispute"
  | "resolve_dispute"
  | "expire_dispute_window";

export type StepResult = { ok: true; state: State } | { ok: false; error: ErrorName };

const PRE_DELIVERY: readonly Status[] = [
  "Locked",
  "Advance1Released",
  "CheckpointPassed",
  "Advance2Released",
  "ReadyForDelivery",
];

export function deposit(t: Terms): number {
  return Math.floor((t.total_amount * (t.advance1_bps + t.advance2_bps)) / 10_000);
}
export function advance1(t: Terms): number {
  return Math.floor((t.total_amount * t.advance1_bps) / 10_000);
}
export function advance2(t: Terms): number {
  return Math.floor((t.total_amount * t.advance2_bps) / 10_000);
}
export function remainder(t: Terms): number {
  return t.total_amount - deposit(t);
}

export function initialize(terms: Terms, createdAt: number): State {
  return {
    status: "Draft",
    prevStatus: null,
    createdAt,
    terms,
    deliveryDeadline: createdAt + terms.delivery_window_secs,
    claim1Deadline: null,
    claim2Deadline: null,
    remainderDeadline: null,
    advance1Claimed: false,
    advance1Expired: false,
    advance2Claimed: false,
    advance2Expired: false,
    remainderFunded: false,
    escrow: 0,
    paidBuyer: 0,
    paidCooperative: 0,
    fundedIn: 0,
  };
}

function has(signers: Signer[], ...required: Party[]): boolean {
  return required.every((r) => signers.includes(r));
}

function err(error: ErrorName): StepResult {
  return { ok: false, error };
}

/** Apply one action at time `now`, authorised by `signers`. Pure: returns a new
 * state on success or a typed error, mirroring the contract's `Result`. */
export function step(prev: State, action: Action, now: number, signers: Signer[] = []): StepResult {
  const s: State = structuredClone(prev);
  const t = s.terms;

  switch (action) {
    case "lock": {
      if (s.status !== "Draft") return err("InvalidState");
      if (!has(signers, "buyer")) return err("Unauthorized");
      if (now > s.deliveryDeadline) return err("LockAfterDeliveryDeadline");
      const d = deposit(t);
      s.escrow += d;
      s.fundedIn += d;
      s.status = "Locked";
      return { ok: true, state: s };
    }
    case "release_advance_1": {
      if (s.status !== "Locked") return err("InvalidState");
      s.claim1Deadline = now + t.claim_window_secs;
      s.status = "Advance1Released";
      return { ok: true, state: s };
    }
    case "claim_advance_1":
      return claimTranche(s, now, signers, 1);
    case "reclaim_advance_1":
      return reclaimTranche(s, now, signers, 1);
    case "mark_checkpoint": {
      if (s.status !== "Advance1Released") return err("InvalidState");
      if (!has(signers, "warehouse_operator")) return err("Unauthorized");
      s.status = "CheckpointPassed";
      return { ok: true, state: s };
    }
    case "release_advance_2": {
      if (s.status !== "CheckpointPassed") return err("InvalidState");
      s.claim2Deadline = now + t.claim_window_secs;
      s.status = "Advance2Released";
      return { ok: true, state: s };
    }
    case "claim_advance_2":
      return claimTranche(s, now, signers, 2);
    case "reclaim_advance_2":
      return reclaimTranche(s, now, signers, 2);
    case "ready_for_delivery": {
      if (s.status !== "Advance2Released") return err("InvalidState");
      if (!has(signers, "cooperative")) return err("Unauthorized");
      s.remainderDeadline = now + t.remainder_window_secs;
      // A zero remainder (advance bps sum to 10 000) is funded by this call (#275).
      if (remainder(t) === 0) s.remainderFunded = true;
      s.status = "ReadyForDelivery";
      return { ok: true, state: s };
    }
    case "fund_remainder": {
      if (s.status !== "ReadyForDelivery") return err("InvalidState");
      if (!has(signers, "buyer")) return err("Unauthorized");
      if (s.remainderFunded) return err("RemainderAlreadyFunded");
      if (now > (s.remainderDeadline ?? Infinity)) return err("RemainderWindowPassed");
      const r = remainder(t);
      s.escrow += r;
      s.fundedIn += r;
      s.remainderFunded = true;
      return { ok: true, state: s };
    }
    case "expire_remainder_window": {
      if (s.status !== "ReadyForDelivery") return err("InvalidState");
      if (s.remainderFunded) return err("RemainderAlreadyFunded");
      if (now <= (s.remainderDeadline ?? Infinity)) return err("RemainderWindowNotPassed");
      sweepTo(s, "cooperative");
      s.status = "Defaulted";
      return { ok: true, state: s };
    }
    case "reclaim_on_nondelivery": {
      if (!PRE_DELIVERY.includes(s.status)) return err("InvalidState");
      if (!has(signers, "buyer")) return err("Unauthorized");
      if (now <= s.deliveryDeadline) return err("DeliveryDeadlineNotPassed");
      sweepTo(s, "buyer");
      s.status = "Forfeited";
      return { ok: true, state: s };
    }
    case "expire_delivery_window": {
      if (!PRE_DELIVERY.includes(s.status)) return err("InvalidState");
      const grace = s.deliveryDeadline + t.remainder_window_secs;
      if (now <= grace) return err("DeliveryGraceWindowNotPassed");
      sweepTo(s, "buyer");
      s.status = "Forfeited";
      return { ok: true, state: s };
    }
    case "confirm_delivery": {
      if (s.status !== "ReadyForDelivery") return err("InvalidState");
      if (!has(signers, "warehouse_operator")) return err("Unauthorized");
      if (!s.remainderFunded) return err("RemainderNotFunded");
      s.status = "Delivered";
      return { ok: true, state: s };
    }
    case "settle": {
      if (s.status !== "Delivered") return err("InvalidState");
      // Both tranches must be resolved (claimed or expired).
      // The whole remaining balance settles to the cooperative in this model's
      // no-oracle, full-grade baseline; a shortfall refund to the buyer is zero.
      sweepTo(s, "cooperative");
      s.status = "Settled";
      return { ok: true, state: s };
    }
    case "cancel": {
      if (s.status !== "Draft" && !PRE_DELIVERY.includes(s.status)) return err("InvalidState");
      if (!has(signers, "buyer", "cooperative")) return err("Unauthorized");
      sweepTo(s, "buyer");
      s.status = "Cancelled";
      return { ok: true, state: s };
    }
    case "flag_dispute": {
      const flaggable: Status[] = [...PRE_DELIVERY, "Delivered"];
      if (!flaggable.includes(s.status)) return err("InvalidState");
      if (!signers.some((x) => x === "buyer" || x === "cooperative" || x === "warehouse_operator"))
        return err("NotAParty");
      s.prevStatus = s.status;
      s.status = "Disputed";
      return { ok: true, state: s };
    }
    case "resolve_dispute": {
      if (s.status !== "Disputed") return err("InvalidState");
      if (!has(signers, "buyer", "cooperative", "warehouse_operator")) return err("Unauthorized");
      s.status = s.prevStatus as Status;
      s.prevStatus = null;
      return { ok: true, state: s };
    }
    case "expire_dispute_window": {
      if (s.status !== "Disputed") return err("InvalidState");
      s.status = s.prevStatus as Status;
      s.prevStatus = null;
      return { ok: true, state: s };
    }
  }
}

function claimTranche(s: State, now: number, signers: Signer[], which: 1 | 2): StepResult {
  const openStatus: Status = which === 1 ? "Advance1Released" : "CheckpointPassed";
  const activeStatus: Status = which === 1 ? "Advance1Released" : "Advance2Released";
  if (s.status !== activeStatus) {
    // Not yet opened if we have not even released this tranche.
    if (which === 2 && (s.status === "Advance1Released" || s.status === openStatus))
      return err("NotYetOpened");
    return err("InvalidState");
  }
  if (!has(signers, "cooperative")) return err("Unauthorized");
  const claimed = which === 1 ? s.advance1Claimed : s.advance2Claimed;
  const expired = which === 1 ? s.advance1Expired : s.advance2Expired;
  const deadline = which === 1 ? s.claim1Deadline : s.claim2Deadline;
  if (claimed) return err("AlreadyClaimed");
  if (expired) return err("AlreadyExpired");
  if (now > (deadline ?? Infinity)) return err("ClaimWindowPassed"); // inclusive deadline (#111)
  const amount = which === 1 ? advance1(s.terms) : advance2(s.terms);
  s.escrow -= amount;
  s.paidCooperative += amount;
  if (which === 1) s.advance1Claimed = true;
  else s.advance2Claimed = true;
  return { ok: true, state: s };
}

function reclaimTranche(s: State, now: number, signers: Signer[], which: 1 | 2): StepResult {
  const activeStatus: Status = which === 1 ? "Advance1Released" : "Advance2Released";
  if (s.status !== activeStatus) return err("InvalidState");
  if (!has(signers, "buyer")) return err("Unauthorized");
  const claimed = which === 1 ? s.advance1Claimed : s.advance2Claimed;
  const expired = which === 1 ? s.advance1Expired : s.advance2Expired;
  const deadline = which === 1 ? s.claim1Deadline : s.claim2Deadline;
  if (claimed) return err("AlreadyClaimed");
  if (expired) return err("AlreadyExpired");
  if (now <= (deadline ?? Infinity)) return err("ClaimWindowNotPassed"); // exclusive complement (#111)
  const amount = which === 1 ? advance1(s.terms) : advance2(s.terms);
  s.escrow -= amount;
  s.paidBuyer += amount;
  if (which === 1) s.advance1Expired = true;
  else s.advance2Expired = true;
  return { ok: true, state: s };
}

/** Pay the entire remaining escrow to one party (the terminal sweep). */
function sweepTo(s: State, who: "buyer" | "cooperative"): void {
  const amount = s.escrow;
  s.escrow = 0;
  if (who === "buyer") s.paidBuyer += amount;
  else s.paidCooperative += amount;
}

/** Conservation invariant: everything escrowed is either still held or paid out
 * to exactly one party. Must hold after every step. */
export function conserved(s: State): boolean {
  return s.escrow + s.paidBuyer + s.paidCooperative === s.fundedIn;
}
