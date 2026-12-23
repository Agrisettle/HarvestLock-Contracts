# Terminal outcomes — exactly what each party walks away with, on-chain and off-chain

Issue #119 asked for one reference table: for `Settled`, `Defaulted`,
`Forfeited`, and `Cancelled`, what do the buyer, the cooperative, and the
warehouse operator actually end up with, cross-referenced against the
off-chain reputation consequence that layers on top. This doc is that
table, plus worked scenarios, because "the cooperative gets the balance"
is not a useful sentence to a party deciding whether to sign.

Ground truth is `contracts/escrow/src/lib.rs` (the guards and payout math)
and the sibling `HarvestLock` repo's `api/src/reputation.ts` /
`api/src/db/reputation.ts` (fetched from `main` on 17 Oct 2026; that repo
is not vendored here). Where the two disagree, the contract decides who
gets paid and the API decides what is recorded about it — they cannot
disagree about an amount, only about whether anyone remembers it.

Companion docs from the same review pass:
[`griefing-and-inaction.md`](./griefing-and-inaction.md) (what each party
can do by doing nothing), [`dispute-stalling.md`](./dispute-stalling.md)
(whether a spurious flag pays), and
[`dispute-frontrunning.md`](./dispute-frontrunning.md) (which pending
calls are worth racing). The risk-register companion is
[`threat-model.md`](./threat-model.md); §7 below is the source for its
reputation-consequence entries, and it is where the two docs disagree about
whether an outcome can be changed by pausing (it cannot, with the
late-delivery exception in §5.4).

## TL;DR

- **The warehouse operator never receives a token from the contract in any
  terminal status, and never receives an off-chain reputation record
  either.** Its economics are entirely off-chain (its own fee from the
  buyer or cooperative) and are not modeled here.
- **`Settled` is the only status where the cooperative can receive more
  than it already claimed**, and the only one where the buyer can get a
  refund larger than an unclaimed deposit.
- **`Defaulted` always sweeps 100% of the contract balance to the
  cooperative**, including any advance tranche whose claim window has
  lapsed but which the buyer has not yet reclaimed. That is the buyer's
  most valuable right to lose, and it is lost by inaction, not by a
  judgment of fault.
- **`Forfeited` always sweeps 100% of the contract balance back to the
  buyer**, and never claws back an advance the cooperative already
  claimed. The cooperative's forfeiture cost is therefore capped at
  "unpaid remainder plus the strike", not "everything".
- **`Cancelled`, `Settled`, and `SettledBySplit` carry no automatic
  reputation penalty.** Only a fresh transition into `Defaulted` (buyer) or
  `Forfeited` (cooperative) triggers a bar or strike. `SettledBySplit` is
  logged as a neutral dispute-resolution audit event (see §6.4 and §7). A
  party that stalls forever in a non-terminal status has no reputation record,
  because there is no transition to observe.
- **The off-chain consequences are wildly asymmetric**: first buyer
  default is an immediate permanent bar; a cooperative forfeiture is one
  of three strikes before a bar. Neither is enforced against the
  warehouse operator.

## 1. Notation and the baseline deal

Every scenario below uses the same commitment, so the numbers are
comparable across statuses:

| Term | Value | Notes |
| --- | --- | --- |
| `total_amount` (`T`) | 1,000,000 | 7-decimal settlement token, e.g. 0.1 USDC at 7 dp |
| `advance1_bps` | 1,500 | 15% released at lock-in |
| `advance2_bps` | 2,000 | 20% released at the checkpoint |
| Deposit `D` | 350,000 | what `lock` escrows: `T * (a1 + a2) / 10_000` |
| Remainder `R` | 650,000 | what `fund_remainder` escrows: `T - D` |
| `grade_price_bps` | `[10_000, 9_000, 7_500]` | grade A / B / C multipliers |
| `delivery_window_secs` | 120 days | the app-level default |
| `claim_window_secs` | 7 days | |
| `remainder_window_secs` | 7 days | also the dispute and FX-shortfall window |
| `oracle_config` | none | unless the FX scenario says otherwise |

Two conventions matter when reading the tables:

- **Cash vs. value.** The contract only moves tokens. In a `Settled`
  scenario the buyer also holds physical goods; in a `Forfeited` or
  `Defaulted` scenario it usually does not (or holds goods it has no
  on-chain title to). The tables show cash; the prose names the goods.
- **"Already claimed" is not the same as "earned".** Once
  `claim_advance_*` pays the cooperative, no terminal status claws it
  back — `settle` explicitly floors `owed_from_remainder` at zero rather
  than recovering an over-advance, and `cancel`/`Forfeited` never touch
  paid advances. The contract's downside protection for the buyer is the
  *unpaid* remainder, never the paid advances.

## 2. The five terminal statuses at a glance

| Status | Reached by | Who can trigger it | Contract balance goes to | Already-claimed advances | Off-chain record |
| --- | --- | --- | --- | --- | --- |
| `Settled` | `Delivered` + both tranches resolved (+ FX resolved and funded if configured) | **Anyone** (`settle` is permissionless) | Split: cooperative gets `min(adjusted_total − claimed, balance)`, buyer gets the rest as a refund | Never clawed back | None |
| `Defaulted` | `ReadyForDelivery` past `remainder_deadline` unfunded, `Delivered` with an unfunded FX shortfall past `fx_shortfall_deadline`, **or** `Delivered` with an unfunded floor-price top-up past `floor_topup_deadline` | **Anyone** (`expire_remainder_window`, `expire_fx_shortfall_window`, `expire_floor_topup_window`, and their `*_with_bounty` variants) | **100% to the cooperative** (minus optional `caller_bounty_bps` <= 100 bps to the caller when a bounty variant is invoked) | Kept | Buyer: `buyer_default` → **immediate, permanent bar** |
| `Forfeited` | Any state from `Locked` through `ReadyForDelivery`, past `delivery_deadline`, without `confirm_delivery` (confirmation is rejected once `delivery_deadline + attestation_window_secs` has passed) | **Buyer** (`reclaim_on_nondelivery`), or **anyone** after the grace period (`expire_delivery_window` / `expire_delivery_with_bounty`) | **100% to the buyer** (minus optional `caller_bounty_bps` <= 100 bps on `expire_delivery_with_bounty`) | Kept | Cooperative: `cooperative_forfeiture` → strike; **bar on the 3rd** |
| `Cancelled` | Any state from `Draft` through `ReadyForDelivery` (mutual), **or** `Draft` strictly past `draft_deadline` (permissionless) | Buyer **and** cooperative together (`cancel` / `cancel_with_unwind`), or **anyone** (`expire_draft` after `draft_deadline`) | **100% to the buyer** (`0` for `expire_draft`, since no funds were locked) | Kept (or governed by recorded `UnwindTerms` in `cancel_with_unwind`) | **None (no penalty)** |
| `SettledBySplit` | `Disputed` via agreed split or arbiter ruling (#443, #446) | Buyer **and** cooperative (`resolve_dispute_split`) **or** configured arbiter within `ruling_deadline` (`arbiter_rule_split`) | Remaining escrow split: `coop = floor(escrow × cooperative_bps / 10_000)`, `buyer = escrow − coop` | Never clawed back | Neutral audit log (`dispute_split_settled`); **no automatic bar or strike** |

When `CommitmentTerms::attestation_window_secs > 0` (#416), `confirm_delivery`
remains legal through `delivery_deadline + attestation_window_secs`. During
that window both `confirm_delivery` and `reclaim_on_nondelivery` are legal
(`reclaim_on_nondelivery` still opens strictly after `delivery_deadline`);
after the window lapses, `confirm_delivery` returns
`DeliveryDeadlinePassed` and the non-delivery path is the only route left.
With the default `0`, the two calls are strict complements at
`delivery_deadline` itself.

`Settled`, `Defaulted`, `Forfeited`, `Cancelled`, and `SettledBySplit` are
absorbing: no function accepts them as an input status, so nothing moves
after one lands. `Disputed` is not terminal — it is a bounded pause, covered
in [`dispute-scope.md`](./dispute-scope.md) and
[`arbitration-design.md`](./arbitration-design.md).

## 3. `Settled`

Preconditions: `confirm_delivery` ran (so `settlement_bps` is fixed),
both tranches are resolved, and, for an oracle-configured deal,
`resolve_fx_shortfall` ran and any shortfall was funded.

Payout formula, verbatim from `settle`:

```
adjusted_total    = fx_adjusted_total            if oracle-configured
                  = T * settlement_bps / 10_000  otherwise
claimed_by_coop   = (a1 share if advance1_claimed) + (a2 share if advance2_claimed)
owed_from_remainder = max(adjusted_total - claimed_by_coop, 0)
coop_payment      = min(owed_from_remainder, contract token balance)
buyer_refund      = contract token balance - coop_payment
```

### 3.1 Full delivery, full grade

Both advances claimed (350,000 total), remainder funded (650,000),
`settlement_bps = 10_000`:

| Party | Receives | Net cash position |
| --- | --- | --- |
| Buyer | 0 refund | paid 1,000,000; holds the full crop |
| Cooperative | +650,000 now; 350,000 already claimed | **1,000,000 total** |
| Operator | 0 | unchanged |

### 3.2 Half delivery at grade B

`delivered_quantity = 500 / 1,000`, `grade_index = 1` (9,000 bps):
`settlement_bps = 5_000 * 9_000 / 10_000 = 4_500`, so
`adjusted_total = 450,000`. Both advances claimed (350,000):

| Party | Receives | Net |
| --- | --- | --- |
| Buyer | 550,000 refund | paid 450,000 for half the crop at grade B |
| Cooperative | 100,000 now + 350,000 claimed | **450,000 total** |
| Operator | 0 | unchanged |

The 550,000 refund is not "the buyer's deposit back" — it is the entire
unowed remainder, and it can only be that large because the buyer funded
the remainder first. An unfunded remainder has no `settle` path at all;
it is a `Defaulted` path.

### 3.3 Severe shortfall: the advance is not clawed back

`settlement_bps = 2_000` (a near-total write-off), both advances already
claimed (350,000), remainder funded:

`adjusted_total = 200,000`, `claimed_by_coop = 350,000`,
`owed_from_remainder = 0`. The cooperative keeps the 350,000 it already
claimed and receives nothing more; the buyer gets the whole 650,000
remainder back.

| Party | Receives | Net |
| --- | --- | --- |
| Buyer | 650,000 refund | paid 350,000 for goods the contract values at 200,000 |
| Cooperative | 0 now + 350,000 claimed | **350,000 total**, i.e. 150,000 more than the delivery earned |
| Operator | 0 | unchanged |

This is the documented PRD §7 "advance not clawed back" rule, and it is
the cooperative's single strongest protection: the worst a disputed grade
can do to money it has already received is nothing.

### 3.4 A lapsed, unreclaimed tranche makes the cooperative absorb the loss

The subtle case. Tranche 1's window lapses; the cooperative never claims
it and the buyer does not immediately reclaim. The buyer reclaims
150,000 (`reclaim_advance_1`), the cooperative claims tranche 2
(200,000), the buyer funds the remainder (650,000), and delivery is full
at full grade:

| Step | Contract balance | Cooperative | Buyer |
| --- | --- | --- | --- |
| after `lock` | 350,000 | 0 | −350,000 |
| `reclaim_advance_1` | 200,000 | 0 | −200,000 |
| `claim_advance_2` | 0 | 200,000 | −200,000 |
| `fund_remainder` | 650,000 | 200,000 | −850,000 |
| `settle`: adjusted 1,000,000 − claimed 200,000 = 800,000 owed, only 650,000 present | 0 | **850,000** | −850,000 net |

The buyer paid 850,000 for a crop the contract valued at 1,000,000, and
the cooperative received 850,000 instead of 1,000,000. The missing
150,000 is tranche 1, which the buyer reclaimed and the cooperative
forfeited by missing its own claim window. There is no clawback and no
recovery: `settle` cannot collect money that has already left the
contract. **A cooperative that misses a claim window permanently donates
that tranche to the buyer, even after perfect delivery.** This is the
mirror image of §3.3 and the reason both tranches must be resolved before
`settle`: the contract refuses to guess which side a lapsed tranche
belongs to, and the answer depends on whether a `reclaim` already
happened.

### 3.5 Oracle-configured settlement

With an oracle, `adjusted_total = fx_adjusted_total`, computed once by
`resolve_fx_shortfall` from a fresh Reflector quote. Example from the
contract's own doc comment: a 1,000,000 NGN obligation reprices to
667 USDC at ₦1,500/USD; if only 650 USDC was escrowed, the buyer must
fund a 17 USDC shortfall before `settle` runs. If the buyer funds it, the
cooperative receives the full fresh-rate value and the buyer's FX risk is
realized as a cash cost. If the buyer does not, see §4.2.

### 3.6 The member pool after `Settled`: departed members and unclaimed shares (#381, #382)

In Rungs 2 and 3 (`MemberClaims`, `DirectByDefault`;
[transparency-ladder.md](./transparency-ladder.md)) `settle` holds the
members' part of the cooperative's payment as a claimable pool. Two terms
fixed at `initialize` decide the branches that follow, so nobody can pick an
outcome after learning who left or who never claimed
([allocation-amendments.md](./allocation-amendments.md)).

**A departed or deceased member** (`mark_member_departed`: buyer and
cooperative auth, plus the member's own wallet when they leave voluntarily)
is resolved under `departed_member_policy`:

| Policy | The departed member's share goes to | The other members receive | Event |
| --- | --- | --- | --- |
| `ToCooperative` (default) | the cooperative, on top of its settlement payment | their own share | `member_share_redirected { recipient: cooperative }` |
| `ToEstate` | the estate wallet named at marking | their own share | `member_share_redirected { recipient: estate }` |
| `RedistributeProRata` | the remaining members | `floor(pool × share / remaining_bps)` | `member_share_redirected { recipient: this contract }` |

Worked numbers (`tests/member_lifecycle.rs`), Rung 2: a deal of 1,000,003
with two 15% advances and three members of 3,333 bps. Since #384 the
advances fund the pool too: floor(150,000 × 9,999 / 10,000) = 149,985 from
each advance plus floor(700,003 × 9,999 / 10,000) = 699,932 from `settle`,
so the pool holds 999,902, and the cooperative keeps the unallocated 71 of
the settlement. Each own share is floor(999,902 × 3,333 / 9,999) = 333,300.

- `ToCooperative`, member 2 departed: the cooperative is paid 71 + 333,300
  at settlement, members 1 and 3 claim 333,300 each, and the sweep pays the
  cooperative the 2-unit rounding remainder. Had member 2 claimed their
  49,995 share of the first advance before leaving, the cooperative would be
  paid 333,300 − 49,995 instead.
- `ToEstate`: the estate is paid 333,300 at settlement instead. An estate
  that cannot receive does not block `settle`; its share stays in the pool
  and is swept to the cooperative.
- `RedistributeProRata`, members of 2,000 / 3,333 / 4,666 bps, the second
  departed: the others receive floor(999,902 × 2,000 / 6,666) = 300,000 and
  floor(999,902 × 4,666 / 6,666) = 699,901; the 1-unit remainder is swept to
  the cooperative and disclosed by `allocation_remainder`. If every member
  departed there is nobody to redistribute to: `settle` pays the cooperative
  the whole settlement plus the 299,970 the advances put in the pool.

A departure can be marked from `Draft` until the member claims, never while
`Disputed`. Before `settle` it is resolved by `settle`; after it, an
unclaimed share is paid at once under `ToCooperative`/`ToEstate`, while
`RedistributeProRata` is refused (`RedistributionFixed`) because the others'
shares are already fixed. A commitment that ends without settling leaves
departures unresolved; their shares are swept to the cooperative. A bound Rung 3 wallet does not override the policy.

**A member who never claims.** Claims are accepted while `now <=
claim_deadline` (`settle` time plus `member_claim_window_secs`, or
`claim_window_secs` when that is `0`). Strictly after it anyone may call
`sweep_unclaimed_member_shares`, which pays every unclaimed share and the
rounding remainder to the cooperative (the Rung 1 fallback) and emits
`member_share_swept` once per unclaimed member, paged 20 at a time. A claim
after the deadline, or after the sweep, fails with `ClaimWindowClosed`.

**Conservation.** Whatever subset departs and claims, under every policy,
member wallets, estates and the cooperative together receive exactly the
whole deal — advances and settlement — and the escrow ends at zero (the `conservation` property
test in `tests/member_lifecycle.rs`).

## 4. `Defaulted`

`Defaulted` has two triggers, both deadline-based and both permissionless
to fire. They have the same balance destination and the same reputation
consequence, but very different economics because of *when* they happen.

### 4.1 Remainder default — `expire_remainder_window`

State: `ReadyForDelivery`, `remainder_deadline` passed, remainder never
funded. `reclaim_on_nondelivery` is *not* the trigger here; it needs the
later `delivery_deadline`.

Scenario: tranche 1 claimed (150,000), tranche 2's window lapsed and the
buyer never reclaimed (200,000), remainder never funded.

| Party | Receives | Net |
| --- | --- | --- |
| Buyer | 0 | paid 350,000, received no goods — **including the 200,000 it had a vested right to reclaim** |
| Cooperative | 200,000 swept + 150,000 already claimed | **350,000 total** |
| Operator | 0 | unchanged |

The 200,000 sweep is the sharp edge. `expire_remainder_window` transfers
the *whole contract balance*, not "the deposit minus what the cooperative
is owed", and it does not require the tranches to be resolved the way
`settle` does. If tranche 2's window had lapsed, the buyer already held
the right to `reclaim_advance_2` for 200,000. The sweep converts that
vested right into the cooperative's money. A buyer who reclaims before
the sweep keeps it; one who waits loses it. The race is documented in
[`dispute-frontrunning.md`](./dispute-frontrunning.md).

If the buyer had reclaimed the lapsed tranche first, the contract
balance at default would be 0 and the cooperative would keep only the
150,000 it had claimed. **The default penalty is therefore not a fixed
amount — it is whatever happens to be sitting in the contract when
someone calls `expire_remainder_window`.**

### 4.2 FX-shortfall default — `expire_fx_shortfall_window`

State: `Delivered`, goods already attested and in the buyer's hands,
`fx_shortfall_amount > 0`, `fx_shortfall_deadline` passed, top-up never
funded. Full funding at the old rate: cooperative claimed 350,000,
remainder 650,000 escrowed. Fresh rate makes the deal worth 1,350,000,
so the recorded shortfall is 350,000.

| Party | Receives | Net |
| --- | --- | --- |
| Buyer | keeps the 350,000 it refused to pay; holds goods the contract now values at 1,350,000 | paid 1,000,000 for 1,350,000 of value — **350,000 better off than performing** |
| Cooperative | 650,000 swept + 350,000 claimed | **1,000,000 total**, i.e. the stale-rate value, not the current-rate value |
| Operator | 0 | unchanged |

This is the one terminal outcome where **defaulting is profitable on the
cash line**. The buyer's only additional loss is the permanent bar. The
cooperative's remedy is complete in the sense that it gets everything
still escrowed, but incomplete in the sense that the shortfall it was
owed was never escrowed — it is a post-delivery obligation with no
collateral behind it. With a large enough FX move, a buyer who does not
expect to need another commitment on the same address is rationally
better off refusing the top-up. The product decision to reuse
`Defaulted` (and therefore the permanent bar) is the whole deterrent;
there is no on-chain penalty beyond the escrow the buyer already paid.

### 4.3 What the warehouse operator gets

Nothing, in both triggers. No token transfer ever names the operator in
`sweep` paths, and `api/src/db/reputation.ts` has no operator event type.
An operator that attested a grade the day before an FX default is
untouched by it.

## 5. `Forfeited`

Trigger: `reclaim_on_nondelivery`, called by the buyer, after
`delivery_deadline`, from any of `Locked`, `Advance1Released`,
`CheckpointPassed`, `Advance2Released`, or `ReadyForDelivery`. The whole
contract balance goes to the buyer; claimed advances stay with the
cooperative. If the commitment agreed a positive `attestation_window_secs`
(#416), the cooperative can still reach `Delivered` through
`confirm_delivery` until `delivery_deadline + attestation_window_secs`;
after that cutoff `confirm_delivery` returns `DeliveryDeadlinePassed`.

### 5.1 Full funding, then no delivery

Both advances claimed (350,000), remainder funded (650,000), delivery
deadline passes with no `confirm_delivery`:

| Party | Receives | Net |
| --- | --- | --- |
| Buyer | 650,000 | paid 1,000,000, received no goods, **lost 350,000** |
| Cooperative | 0 now + 350,000 claimed | **350,000** for a crop it never delivered, plus one strike |
| Operator | 0 | unchanged |

The cooperative's downside is bounded at the unpaid remainder plus the
strike. It keeps the advances because they were paid for early-season
work that may genuinely have happened; the contract has no way to
distinguish "grew the crop and sold it elsewhere" from "never planted",
and deliberately does not try.

### 5.2 Deposit only, one advance claimed

`lock` funded 350,000; tranche 1 claimed (150,000); remainder never
funded; delivery deadline passes:

| Party | Receives | Net |
| --- | --- | --- |
| Buyer | 200,000 | lost 150,000, no goods |
| Cooperative | 0 now + 150,000 claimed | **150,000**, one strike |
| Operator | 0 | unchanged |

### 5.3 Deposit only, nothing claimed

Contract balance 350,000, nothing claimed, deadline passes: the buyer
recovers the full 350,000, the cooperative receives 0 — and still records
a forfeiture strike when the buyer calls the function. **The status is a
fault record, not a damages award.**

### 5.4 The cooperative's window to confirm delivery is bounded

`confirm_delivery` checks `status == ReadyForDelivery`,
`remainder_funded`, a valid `grade_index`, and `now <=
delivery_deadline + attestation_window_secs` (#199, #416). Strictly after
that cutoff it returns `DeliveryDeadlinePassed`. `reclaim_on_nondelivery`
requires `now > delivery_deadline` and a pre-delivery status.

With the default `attestation_window_secs = 0`, the two calls are strict
complements: at `now == delivery_deadline` only `confirm_delivery` is legal,
and one second later only `reclaim_on_nondelivery` is legal. With a positive
window, both calls are legal during the agreed window
(`delivery_deadline < now <= delivery_deadline + attestation_window_secs`),
and whichever lands first decides the outcome: `Forfeited` (cooperative
keeps only claimed advances, strike) or `Delivered` → `Settled`
(cooperative gets the remainder per `settlement_bps`). Once the window has
lapsed, only the non-delivery path remains: an operator attestation is
rejected and the buyer's forfeiture is exclusive. `flag_dispute` can still
block `reclaim_on_nondelivery` for a full window while the operator's
attestation is arranged, but after the attestation deadline that
attestation will always be rejected.

## 6. `Cancelled`

Triggers:

- `cancel`, requiring both the buyer and the cooperative in the same call, from `Draft` through `ReadyForDelivery`. The entire balance goes back to the buyer; claimed advances stay with the cooperative; **no reputation penalty** exists for this status.
- `cancel_with_unwind(unwind: UnwindTerms)` (#452), requiring both the buyer and the cooperative in the same call, from `Draft` through `ReadyForDelivery`. Same balance return and `Cancelled` terminal status as `cancel`, while recording on-chain (and emitting in `CancelledWithUnwind`) the PRD §7 unwind schedule for already-claimed advances:
  - `UnwindTerms::Forgiven` — cooperative keeps claimed advances with no further obligation.
  - `UnwindTerms::OffsetAgainstSuccessor(Address)` — claimed advances are credited against a named successor commitment contract.
  - `UnwindTerms::RepaidByDate(u64)` — claimed advances are scheduled for off-chain repayment by a future Unix timestamp (`date > now`).
  - **Reputation consequence: no penalty** to either the buyer or the cooperative (identical to `cancel`; `Cancelled` is excluded from `TERMINAL_STATUSES_WITH_CONSEQUENCES`).
- `expire_draft()` (#454), permissionless, from `Draft` strictly after `draft_deadline` when `draft_expiry_secs > 0`. No funds were ever escrowed; any pre-lock allocation entry is removed from persistent storage; transitions `Draft -> Cancelled` with **no reputation penalty**.
- `exercise_break(breaker)` (#497), requiring the buyer's or cooperative's auth, from `Draft` through the agreed `break_clause.cutoff_status` (inclusive). The breaker pays the agreed `penalty_bps_*` of `total_amount` to the counterparty: the buyer's penalty comes out of remaining escrow (capped at escrow), while the cooperative's penalty is transferred in from its own balance. The rest of the escrow returns to the buyer. `BreakExercised` records a break, not a default, so reputation reports it as a break.

### 6.1 At `ReadyForDelivery`, both advances claimed, remainder funded

| Party | Receives | Net |
| --- | --- | --- |
| Buyer | 650,000 refund | paid 1,000,000, got 650,000 back, no goods — **lost 350,000** |
| Cooperative | 0 now + 350,000 claimed | **350,000**, no strike |
| Operator | 0 | unchanged |

Compare §5.1: the buyer's cash outcome is identical, but the buyer gets
it earlier (no need to wait for `delivery_deadline`), and the
cooperative avoids a forfeiture strike. **That is the deal `cancel`
offers: the buyer trades patience for speed, the cooperative trades a
forfeiture record for the same money.** It is also why a cooperative with
a forfeiture already pending has every reason to prefer `cancel` and a
buyer with leverage has every reason to refuse it and wait.

### 6.2 At `Locked`, nothing claimed

The buyer gets all 350,000 back and the cooperative gets nothing. No
strike. This is the cleanest unwind the contract offers, and it is
available only while both parties still agree.

### 6.3 At `Draft`

Nothing was ever escrowed. The status changes, no tokens move, no
reputation record. The only cost is gas.

### 6.4 `SettledBySplit` — agreed or arbitrated partial split (#443)

Triggers (both require `Status::Disputed` and `cooperative_bps <= 10_000`):

- **`resolve_dispute_split(cooperative_bps)`** — buyer and cooperative
  co-sign (`require_once_each`). If arbitration fees or an arbiter no-show
  bond were escrowed before this early agreement, fees are refunded to the
  payers and the bond is returned in full to the arbiter.
- **`arbiter_rule_split(cooperative_bps)`** — configured arbiter signs while
  `ArbitrationPhase::Accepted` and `now <= ruling_deadline`. The arbiter
  receives `fee_amount + bond_held`, and the remaining escrow balance is
  divided by `cooperative_bps`.

Exact payout and rounding formula (on remaining **escrow balance** `E`,
strictly excluding segregated arbitration fees and bonds):

```
escrow_balance     = max(contract_token_balance - arbitration_held, 0)
cooperative_amount = floor(escrow_balance * cooperative_bps / 10_000)
buyer_amount       = escrow_balance - cooperative_amount
```

- **Exact conservation:** `cooperative_amount + buyer_amount == escrow_balance`
  for every balance and every `cooperative_bps ∈ [0, 10_000]`.
- **Rounding dust:** any 1-stroop floor remainder goes deterministically to
  the **buyer**, matching `settle` (e.g. `100,003` stroops at `3,333` bps pays
  `33,330` to the cooperative and `66,673` to the buyer).
- **Extremes:** `0` bps sends 100% of `escrow_balance` to the buyer; `10,000`
  bps sends 100% to the cooperative. Already-claimed advances are never clawed
  back.

Example (baseline deal at `Delivered`, both advances claimed = `350,000`,
remainder escrowed = `650,000`, agreed split `cooperative_bps = 4,000`):

| Party | Receives | Net cash position |
| --- | --- | --- |
| Buyer | 390,000 split refund | paid 1,000,000, recovered 390,000 (net −610,000) |
| Cooperative | 260,000 now + 350,000 already claimed | **610,000 total** |
| Operator | 0 | unchanged |

**Registry and reputation reporting:** `SettledBySplit` is intentionally
**excluded** from `TERMINAL_STATUSES_WITH_CONSEQUENCES` (`Defaulted` /
`Forfeited`) and triggers **no automatic bar or strike**. Penalizing partial
splits would deter parties from reaching good-faith compromises after force
majeure or partial quality issues. Instead, off-chain registries/indexers
record `DisputeSplitSettled` (`outcome = Split | Arbitrated`,
`cooperative_bps`, `cooperative_amount`, `buyer_amount`) as a neutral audit
record for dispute-rate monitoring. Separately, if an arbiter fails to rule
and `ArbiterBondForfeited` fires, the off-chain arbiter registry records a
no-show incident against the arbiter's address.

## 7. Cross-reference: on-chain outcome vs. off-chain reputation

`api/src/reputation.ts` applies consequences from exactly two statuses:

```ts
const TERMINAL_STATUSES_WITH_CONSEQUENCES = new Set(["Defaulted", "Forfeited"]);
// ...
if (previousStatus === commitment.status) return;      // once per transition
if (commitment.status === "Defaulted")  await recordBuyerDefault(commitment.buyer, contractId);
if (commitment.status === "Forfeited") await recordCooperativeForfeiture(commitment.cooperative, contractId);
```

`api/src/db/reputation.ts` turns those into standing:

| On-chain status | Recorded event | Effect | Bar threshold |
| --- | --- | --- | --- |
| `Defaulted` | `buyer_default` | `barred = TRUE`, `barred_reason = 'buyer_default'` | **First occurrence** |
| `Forfeited` | `cooperative_forfeiture` | `strike_count += 1` | **3rd occurrence** (`cooperative_forfeiture_3x`) |
| `Settled` | none | — | — |
| `SettledBySplit` | neutral audit log (`dispute_split_settled`) | none (no automatic bar or strike) | — |
| `Cancelled` | none | — | — |
| `Disputed` | none | — | — |

The resulting matrix, per party:

| Status | Buyer | Cooperative | Warehouse operator |
| --- | --- | --- | --- |
| `Settled` | Refund of unowed escrow; holds the crop; no standing change | Balance of the earned amount + kept advances; no standing change | Nothing on-chain, nothing off-chain |
| `SettledBySplit` | Receives `escrow − floor(escrow × bps / 10_000)` (+ fee refund if early settlement); neutral audit log, no standing penalty | Receives `floor(escrow × bps / 10_000)` + kept advances (+ fee refund if early settlement); neutral audit log, no standing penalty | Nothing on-chain, nothing off-chain |
| `Defaulted` | Loses all escrow still in the contract; **permanently barred on first observation** | Receives all escrow still in the contract; no standing change | Nothing; not even an event type exists |
| `Forfeited` | Recovers all escrow still in the contract; no standing change | Keeps claimed advances; **+1 strike, barred at 3** | Nothing; not even an event type exists |
| `Cancelled` | Recovers all escrow still in the contract; no standing change | Keeps claimed advances; no standing change | Nothing |

Four properties of the off-chain layer are worth stating explicitly,
because they change how the on-chain table should be read:

1. **Observation-triggered, not event-driven.** Consequences are applied
   when the API reads the commitment (`GET /commitments/:id`) or after a
   submitted transaction asks for a refresh. A `Defaulted` that nobody
   reads is not recorded until someone does. The API's own comment calls
   this out; it is a best-effort cache side effect, wrapped in
   `.catch(...)`, so a Postgres failure silently drops the consequence.
2. **Enforced only at creation, only for two roles.** `requireNotBarred`
   is called for `buyer` and `cooperative` in
   `POST /commitments/:contractId/tx/initialize`, and nowhere else. A
   barred buyer can still be **reassigned into** a live commitment
   (`reassign_buyer` has no standing check in the API), and any party can
   bypass the API and sign directly against the contract. The bar is a
   product-level gate on the hosted flow, not an on-chain permission.
   The warehouse operator is deliberately never checked.
3. **There is no appeal mechanism in code.** `standing_events` exists as
   the audit trail a human reviewing an appeal would use (per
   `002_reputation.sql`), but no endpoint clears a bar, decrements a
   strike, or records a successful appeal. A buyer bar is permanent in the
   literal sense.
4. **Non-terminal stalling is invisible.** Because
   `TERMINAL_STATUSES_WITH_CONSEQUENCES` contains only the two failure
   statuses, a party that keeps a commitment in `Disputed` (or simply
   never triggers its own required action) never generates a reputation
   record. This is the link between this doc and
   [`dispute-stalling.md`](./dispute-stalling.md).

## 8. Conservation and the "nobody gets paid" checks

For every terminal status, ignoring gas and off-chain transfers:

- `cooperative_total_received = buyer_total_paid − buyer_total_refunded`,
  where the buyer's refunds include `reclaim_advance_*` and the `settle`
  refund. No stroop is created or destroyed; every path is a transfer
  from the contract's own balance or from the buyer's wallet.
- **No status pays the warehouse operator.** Not `Settled`, not any
  failure path. If the operator is to be paid, it is a separate transfer
  outside this contract, and it is not conditioned on anything the
  contract records.
- **Caller bounties are strictly bounded and opt-in (#453).** When `caller_bounty_bps == 0` (the default), no status pays any address other than `cooperative`, `buyer`, or (for arbitration fee/bond return when `ArbiterConfig` is set) `arbiter`. When a commitment opts into `caller_bounty_bps` (capped at `MAX_CALLER_BOUNTY_BPS = 100` bps = 1%), the `*_with_bounty` / `expire_floor_topup_window(Some(caller))` permissionless terminal expiry paths pay `floor(balance * caller_bounty_bps / 10_000)` to `caller` and `balance - bounty` to the beneficiary — preserving exact conservation (`bounty + beneficiary_payout == balance`, final contract balance `0`). Non-expiry paths (`settle`, `cancel`, `cancel_with_unwind`, `reclaim_on_nondelivery`) never pay a caller bounty. When arbitration is active, total balance conservation extends to `Δbuyer + Δcooperative + Δarbiter + Δcontract = 0` across every ruling, no-show forfeiture, and early-settlement combination (pinned in `contracts/escrow/tests/arbitration.rs`).
- **Yield and receivables (#429–#432)** change who receives a leg, never
  how big the principal legs are. With a yield strategy, conservation becomes
  `principal in + yield in == payouts out (+ any realized pool loss)`, and each
  terminal path additionally emits `yield_distributed`. A receivable
  assignment splits a cooperative leg into a lender part and a cooperative part
  of the same total. A pool that cannot pay leaves part of a leg queued as a
  `PendingWithdrawal`, owed but not lost. See `docs/yield-and-receivables.md`
  and `contracts/escrow/tests/yield_and_receivables.rs`.
- **A tranche that is neither claimed nor expired blocks `settle`
  forever** (`TrancheUnresolved`) but does **not** block either default
  sweep or `reclaim_on_nondelivery`. That asymmetry is the reason several
  scenarios above turn on timing rather than on the settlement formula.

## 9. What this doc deliberately does not model

- **The physical crop, its grade, and its price off-chain.** The contract
  sees a `settlement_bps` and a token balance. A buyer who receives
  nothing but pays a small `settlement_bps` has still lost the crop.
- **The operator's own fee and liability.** Not in the contract, not in
  the reputation schema.
- **Gas and time value of money.** Real, sometimes decisive (see the
  `Cancelled` vs. `Forfeited` comparison in §6.1), but not denominated
  in the settlement token.
- **Off-chain legal recourse.** The contract is the whole of the on-chain
  remedy; anything beyond it is contract law and the operator's appeals
  process, neither of which is represented in this repo.
