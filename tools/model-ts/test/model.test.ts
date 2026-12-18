import { test } from "node:test";
import assert from "node:assert/strict";
import {
  initialize,
  step,
  conserved,
  isTerminal,
  deposit,
  advance1,
  advance2,
  remainder,
  type State,
  type Terms,
  type Action,
  type Status,
  type Signer,
} from "../src/model.ts";

const T0 = 1_000_000;

function baseTerms(over: Partial<Terms> = {}): Terms {
  return {
    total_amount: 1_000_000,
    advance1_bps: 1500,
    advance2_bps: 2000,
    claim_window_secs: 7 * 86_400,
    remainder_window_secs: 14 * 86_400,
    delivery_window_secs: 120 * 86_400,
    ...over,
  };
}

/** Apply a scripted sequence, asserting each step succeeds and conservation
 * holds throughout; returns the final state. */
function drive(
  terms: Terms,
  script: Array<[Action, number, Signer[]]>,
  start = T0,
): State {
  let s = initialize(terms, start);
  assert.ok(conserved(s), "conserved at init");
  for (const [action, now, signers] of script) {
    const r = step(s, action, now, signers);
    assert.ok(r.ok, `expected ${action} to succeed, got ${r.ok ? "" : r.error}`);
    s = r.state;
    assert.ok(conserved(s), `conserved after ${action}`);
  }
  return s;
}

const HAPPY: Array<[Action, number, Signer[]]> = [
  ["lock", T0, ["buyer"]],
  ["release_advance_1", T0 + 10, []],
  ["claim_advance_1", T0 + 20, ["cooperative"]],
  ["mark_checkpoint", T0 + 30, ["warehouse_operator"]],
  ["release_advance_2", T0 + 40, []],
  ["claim_advance_2", T0 + 50, ["cooperative"]],
  ["ready_for_delivery", T0 + 60, ["cooperative"]],
  ["fund_remainder", T0 + 70, ["buyer"]],
  ["confirm_delivery", T0 + 80, ["warehouse_operator"]],
  ["settle", T0 + 90, []],
];

test("happy path reaches Settled and conserves funds", () => {
  const s = drive(baseTerms(), HAPPY);
  assert.equal(s.status, "Settled");
  assert.ok(isTerminal(s.status));
  // Everything the buyer put in ended up with the cooperative; buyer got nothing back.
  assert.equal(s.escrow, 0);
  assert.equal(s.paidBuyer, 0);
  assert.equal(s.paidCooperative, s.terms.total_amount);
});

test("deposit / tranche arithmetic matches bps", () => {
  const t = baseTerms();
  assert.equal(advance1(t), 150_000); // 15%
  assert.equal(advance2(t), 200_000); // 20%
  assert.equal(deposit(t), 350_000); // 35%
  assert.equal(remainder(t), 650_000);
});

test("lock is rejected after the delivery deadline", () => {
  const s = initialize(baseTerms(), T0);
  const late = s.deliveryDeadline + 1;
  const r = step(s, "lock", late, ["buyer"]);
  assert.equal(r.ok, false);
  assert.equal(r.ok ? "" : r.error, "LockAfterDeliveryDeadline");
});

test("lock requires the buyer's authorization", () => {
  const s = initialize(baseTerms(), T0);
  assert.equal(step(s, "lock", T0, ["cooperative"]).ok, false);
  assert.equal(step(s, "lock", T0, []).ok, false);
  assert.equal(step(s, "lock", T0, ["buyer"]).ok, true);
});

test("wrong-state actions are rejected with InvalidState", () => {
  const s = initialize(baseTerms(), T0);
  for (const a of ["claim_advance_1", "mark_checkpoint", "settle", "fund_remainder"] as Action[]) {
    const r = step(s, a, T0, ["buyer", "cooperative", "warehouse_operator"]);
    assert.equal(r.ok, false, `${a} should be invalid from Draft`);
    assert.equal(r.ok ? "" : r.error, "InvalidState");
  }
});

test("advance-1 claim deadline is inclusive; reclaim complements it", () => {
  const t = baseTerms();
  let s = drive(t, [
    ["lock", T0, ["buyer"]],
    ["release_advance_1", T0, []],
  ]);
  const dl = s.claim1Deadline!;
  // exactly on the deadline: claim still allowed
  const onTime = step(s, "claim_advance_1", dl, ["cooperative"]);
  assert.ok(onTime.ok);
  // one second past: claim refused, reclaim allowed
  const late = step(s, "claim_advance_1", dl + 1, ["cooperative"]);
  assert.equal(late.ok ? "" : late.error, "ClaimWindowPassed");
  const reclaimEarly = step(s, "reclaim_advance_1", dl, ["buyer"]);
  assert.equal(reclaimEarly.ok ? "" : reclaimEarly.error, "ClaimWindowNotPassed");
  const reclaimLate = step(s, "reclaim_advance_1", dl + 1, ["buyer"]);
  assert.ok(reclaimLate.ok);
  assert.ok(reclaimLate.ok && reclaimLate.state.paidBuyer === advance1(t));
});

test("unfunded remainder window expiry defaults to the cooperative", () => {
  const t = baseTerms();
  let s = drive(t, [
    ["lock", T0, ["buyer"]],
    ["release_advance_1", T0, []],
    ["claim_advance_1", T0 + 1, ["cooperative"]],
    ["mark_checkpoint", T0 + 2, ["warehouse_operator"]],
    ["release_advance_2", T0 + 3, []],
    ["claim_advance_2", T0 + 4, ["cooperative"]],
    ["ready_for_delivery", T0 + 5, ["cooperative"]],
  ]);
  const past = s.remainderDeadline! + 1;
  // cannot expire before the window passes
  assert.equal(
    step(s, "expire_remainder_window", s.remainderDeadline!, []).ok ? "" : "RemainderWindowNotPassed",
    "RemainderWindowNotPassed",
  );
  const r = step(s, "expire_remainder_window", past, []);
  assert.ok(r.ok);
  assert.equal(r.ok && r.state.status, "Defaulted");
  assert.ok(r.ok && isTerminal(r.state.status));
  assert.ok(r.ok && conserved(r.state));
});

test("buyer reclaim on non-delivery forfeits escrow back to the buyer", () => {
  const t = baseTerms();
  let s = drive(t, [["lock", T0, ["buyer"]]]);
  const past = s.deliveryDeadline + 1;
  const tooEarly = step(s, "reclaim_on_nondelivery", T0 + 5, ["buyer"]);
  assert.equal(tooEarly.ok ? "" : tooEarly.error, "DeliveryDeadlineNotPassed");
  const r = step(s, "reclaim_on_nondelivery", past, ["buyer"]);
  assert.ok(r.ok);
  assert.equal(r.ok && r.state.status, "Forfeited");
  assert.equal(r.ok && r.state.paidBuyer, deposit(t));
  assert.ok(r.ok && conserved(r.state));
});

test("cancel needs both buyer and cooperative and unwinds to the buyer", () => {
  const t = baseTerms();
  let s = drive(t, [["lock", T0, ["buyer"]]]);
  assert.equal(step(s, "cancel", T0 + 1, ["buyer"]).ok, false);
  const r = step(s, "cancel", T0 + 1, ["buyer", "cooperative"]);
  assert.ok(r.ok);
  assert.equal(r.ok && r.state.status, "Cancelled");
  assert.equal(r.ok && r.state.paidBuyer, deposit(t));
});

test("dispute saves and restores the pre-dispute status", () => {
  const t = baseTerms();
  let s = drive(t, [
    ["lock", T0, ["buyer"]],
    ["release_advance_1", T0, []],
  ]);
  const flagged = step(s, "flag_dispute", T0 + 1, ["buyer"]);
  assert.ok(flagged.ok);
  assert.equal(flagged.ok && flagged.state.status, "Disputed");
  const resolved = step(flagged.ok ? flagged.state : s, "resolve_dispute", T0 + 2, [
    "buyer",
    "cooperative",
    "warehouse_operator",
  ]);
  assert.ok(resolved.ok);
  assert.equal(resolved.ok && resolved.state.status, "Advance1Released");
});

test("zero remainder deal is auto-funded at ready_for_delivery", () => {
  // advance bps sum to 10 000 → remainder is zero, buyer need not fund.
  const t = baseTerms({ advance1_bps: 4000, advance2_bps: 6000 });
  assert.equal(remainder(t), 0);
  const s = drive(t, [
    ["lock", T0, ["buyer"]],
    ["release_advance_1", T0, []],
    ["claim_advance_1", T0 + 1, ["cooperative"]],
    ["mark_checkpoint", T0 + 2, ["warehouse_operator"]],
    ["release_advance_2", T0 + 3, []],
    ["claim_advance_2", T0 + 4, ["cooperative"]],
    ["ready_for_delivery", T0 + 5, ["cooperative"]],
  ]);
  assert.equal(s.remainderFunded, true);
  const r = step(s, "confirm_delivery", T0 + 6, ["warehouse_operator"]);
  assert.ok(r.ok, "confirm_delivery should succeed without an explicit fund_remainder");
});

test("randomized walks never break conservation or leave escrow negative", () => {
  const actions: Action[] = [
    "lock", "release_advance_1", "claim_advance_1", "reclaim_advance_1",
    "mark_checkpoint", "release_advance_2", "claim_advance_2", "reclaim_advance_2",
    "ready_for_delivery", "fund_remainder", "expire_remainder_window",
    "reclaim_on_nondelivery", "expire_delivery_window", "confirm_delivery",
    "settle", "cancel", "flag_dispute", "resolve_dispute", "expire_dispute_window",
  ];
  const parties: Signer[][] = [
    ["buyer"], ["cooperative"], ["warehouse_operator"],
    ["buyer", "cooperative"], ["buyer", "cooperative", "warehouse_operator"], [],
  ];
  // deterministic LCG so a failure reproduces
  let seed = 0x2545f4914f6cdd1d >>> 0;
  const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 0x1_0000_0000);
  for (let walk = 0; walk < 400; walk++) {
    let s = initialize(baseTerms(), T0);
    let now = T0;
    for (let i = 0; i < 40; i++) {
      now += Math.floor(rnd() * 20 * 86_400);
      const a = actions[Math.floor(rnd() * actions.length)];
      const by = parties[Math.floor(rnd() * parties.length)];
      const r = step(s, a, now, by);
      if (r.ok) s = r.state;
      assert.ok(conserved(s), `walk ${walk} step ${i}: conservation broken after ${a}`);
      assert.ok(s.escrow >= 0, `walk ${walk} step ${i}: negative escrow after ${a}`);
      assert.ok(s.paidBuyer >= 0 && s.paidCooperative >= 0, `walk ${walk}: negative payout`);
      if (isTerminal(s.status)) {
        // once terminal, no action may change money or status
        const before = { ...s };
        const r2 = step(s, a, now + 1, by);
        if (r2.ok) s = r2.state;
        assert.equal(s.status, before.status, `terminal ${before.status} changed via ${a}`);
        assert.equal(s.escrow, before.escrow, "terminal escrow changed");
        break;
      }
    }
  }
});
