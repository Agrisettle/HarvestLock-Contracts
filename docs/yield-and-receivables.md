# Yield-bearing escrow and receivable financing (#429–#432)

Status: implemented in `contracts/escrow/src/lib.rs`, tested in
`contracts/escrow/tests/yield_and_receivables.rs`. Both features are **off by
default**: a commitment that never calls `configure_yield` or
`assign_receivable` moves exactly the amounts it moved before, through the
same `Payout` events, in the same order.

| Issue | What it adds |
| --- | --- |
| #429 | Idle deposit supplied to a lending pool at `lock`; just-in-time withdrawal for tranche payouts and terminal paths; principal accounted for apart from yield. |
| #430 | `YieldRecipient` policy (`Buyer`, `Cooperative`, `Split(bps)`) applied on every terminal path, with a `YieldDistributed` event. |
| #431 | A pool that cannot pay: `PendingWithdrawal` queue, permissionless `retry_withdrawal`, and a `LossBearer` rule for insolvency. |
| #432 | `assign_receivable` / `revoke_receivable`: the cooperative's terminal payouts go to a lender first, up to a cap. |

## 1. Configuration — agreed before the money moves

`configure_yield(config: YieldConfig)` — `Draft` only, once, buyer **and**
cooperative auth (the same shape as `configure_arbitration`). The issue asked
for "an optional `yield_strategy` in terms"; it is a separate Draft-only call
rather than a new `CommitmentTerms` field so that `initialize`'s signature, the
`CommitmentView` read model and every existing deployment script stay
unchanged. It is still agreed before `lock` — before the deposit exists.

```text
YieldConfig {
  pool:                Address,        // lending-pool adapter (see §2)
  max_utilisation_bps: u32,            // 1..=10_000 of the deposit
  recipient:           YieldRecipient, // Buyer | Cooperative | Split(coop_bps)
  loss_bearer:         LossBearer,     // Buyer | Cooperative | ProRata
}
```

Rejected with `InvalidYieldConfig`: `max_utilisation_bps` of 0 or above
10 000, a `Split` share above 10 000, or a `pool` equal to the settlement token
or to the escrow itself.

## 2. The pool interface

The escrow talks to a lending-pool **adapter** through three calls:

| Call | Semantics the escrow relies on |
| --- | --- |
| `supply(from, amount)` | Pulls `amount` of the settlement token from `from`. The escrow authorizes exactly one `token.transfer(escrow, pool, amount)` for this call (`authorize_as_current_contract`), nothing more. |
| `withdraw(from, to, amount)` | Sends **up to** `amount` back to `to`. May send less (utilisation spike) or fail (frozen pool). |
| `balance(id) -> i128` | The underlying value of `id`'s position, yield included. |

A Blend pool sits behind the adapter: `supply`/`withdraw` map onto Blend's
`submit` with `Supply`/`Withdraw` requests, and `balance` onto the position's
bToken balance times the reserve's `b_rate`. Keeping that translation in an
adapter keeps Blend ABI churn out of an escrow WASM that can never be upgraded
(threat-model entry 26). That adapter is `contracts/blend-adapter` (#438); what
a live pool does differently from the test mock is recorded in
[`blend-testnet-integration.md`](./blend-testnet-integration.md). The escrow does not trust the adapter:

- **Every amount is measured, never taken from a return value.** A supply
  counts what actually left the escrow's token balance (clamped to the amount
  it authorized). A withdrawal counts what actually arrived.
- **Every call is a `try_invoke`.** A pool that panics, traps, or is missing
  makes the call return nothing, and the escrow carries on: `lock` still locks,
  a claim still succeeds (with the unpaid part queued), and a terminal path
  still reaches its terminal status.

## 3. When funds go in and come out

- **`lock`** supplies `min(deposit − tranche 1, deposit × max_utilisation_bps)`.
  Tranche 1 stays liquid because `release_advance_1` is permissionless and can
  open its claim window the moment `lock` returns. The deposit minus tranche 1
  is exactly tranche 2, the next payout that needs it.
- **`claim_advance_*` / `reclaim_advance_*`** pay older pending payouts first,
  then withdraw from the pool whatever this payout lacks. Only principal is
  withdrawn here, so accrued yield stays supplied.
- **Every terminal path** (`settle`, `cancel`, `expire_remainder_window`,
  `expire_fx_shortfall_window`, `reclaim_on_nondelivery`,
  `expire_delivery_window`, `resolve_dispute_split`, `arbiter_rule_split`, and
  a terminal `arbiter_rule` or `tally_panel`)
  unwinds the whole position, pays principal by that path's existing formula,
  and then distributes the yield.

`fund_remainder` money is not supplied. It is needed at settlement, which
follows within the remainder window.

## 4. Principal and yield accounting

`YieldState` (read with `get_yield_state`) keeps principal and yield apart:

| Field | Meaning |
| --- | --- |
| `principal_supplied` | Cost basis in the pool. Reduced by withdrawals and by an insolvency write-off. |
| `yield_held` | Yield withdrawn but not yet distributed. |
| `pending` | Payouts owed but unpaid, oldest first. |
| `yield_distributed`, `loss_realized` | Running totals. |

Attribution is **principal first**: a withdrawal reduces `principal_supplied`
before anything counts as yield. Yield therefore only exists once every
supplied unit of principal is back.

Every payout formula that used to read `token.balance(escrow)` now reads
`escrow_principal`. That is the balance plus `principal_supplied`, minus
`yield_held` and minus pending payouts. With no yield strategy it *is* the
token balance, so the old arithmetic is untouched. Arbitration fees and bond
are never supplied, and they are excluded from the liquid principal a pending
payout may draw on. The test
`arbitration_money_is_never_used_for_a_pending_tranche_payout` pins this.

## 5. Distribution policy (#430)

Distribution runs once a terminal path has unwound the pool and nothing is left
pending:

```text
cooperative_yield = Buyer → 0 | Cooperative → yield | Split(bps) → yield × bps / 10_000
buyer_yield       = yield − cooperative_yield
```

`YieldDistributed { recipient, buyer_amount, cooperative_amount, total }` is
emitted on **every** terminal path of a yield-configured commitment, with
zeros if there is nothing to distribute. `retry_withdrawal` emits it again if
yield comes back late. Yield goes to the cooperative itself, never to a
receivable lender: the receivable covers the settlement payout, not the
interest on the buyer's deposit. The policy is applied the same way whoever is
at fault; a defaulting buyer under `Buyer` policy still receives the yield.
Parties who want otherwise pick `Cooperative` or a `Split`.

**Conservation** is checked on every terminal path for every policy: principal
held + yield accrued = payouts out, the escrow and pool positions are drained
to zero, and the token supply sums across all parties
(`assert_conserved` / `assert_drained` in the test suite).

## 6. A pool that cannot pay (#431)

### 6.1 Pending withdrawals

A payout that liquid funds plus a just-in-time withdrawal cannot cover is
**recorded, not failed**. The paid part goes out with its normal `Payout`. The
rest is appended to `YieldState::pending` as
`PendingWithdrawal { party, to, amount, reason }`, and a
`WithdrawalPending { reason, to, amount }` event is emitted. The state
transition still happens: a tranche is marked claimed, and a deal reaches
`Settled` / `Cancelled` / ….

Pending payouts are retried:

- **by every later call that moves escrow money**: tranche claims and reclaims
  pay the queue first, and terminal paths queue their legs behind it;
- **by `retry_withdrawal`**: permissionless and not status-gated, because
  after a terminal status no other call runs. It withdraws what the queue
  needs (on a terminal commitment, the whole remaining position), pays the
  queue oldest first, and then distributes any late yield. On a terminal
  commitment it also runs when the queue is empty but the pool still holds
  part of the position: yield that accrued after the supply is in neither
  `principal_supplied` nor `yield_held`, so a pool that paid back only the
  principal at the unwind would otherwise strand it (#437). It refuses with
  `NoPendingWithdrawal` when nothing is owed or left, and `YieldNotConfigured`
  without a strategy.

### 6.2 Insolvency and the loss bearer

Illiquid is not insolvent. A loss is realized only when the pool *reports* a
position worth less than `principal_supplied`. That check runs on terminal
paths and on `retry_withdrawal` of a terminal commitment. A pool that cannot
answer at all realizes nothing; its payouts simply stay pending.

The loss (`principal_supplied − reported value`) is written off the owed
principal legs — new terminal legs plus anything already pending — per the
agreed `LossBearer`:

| `loss_bearer` | Write-down order |
| --- | --- |
| `Buyer` | buyer legs → cooperative legs → lender legs |
| `Cooperative` | cooperative legs → lender legs → buyer legs |
| `ProRata` | every leg in proportion to its size (dust: buyer → cooperative → lender) |

A party can only lose what is still owed to it, because the escrow cannot claw
back a payout it already made. A loss beyond the bearer's owed legs therefore
spills onto the other side (`a_loss_beyond_the_bearers_legs_spills_onto_the_other_side`).
Accrued yield cushions a loss before principal does: a 154 000 position with
150 000 principal that loses 10 000 realizes a 6 000 loss, not 10 000. A
`YieldLossRealized { loss, bearer, unabsorbed }` event records it;
`unabsorbed` is non-zero only if every owed leg is already at zero.

The lender is the cooperative's assignee, so under `Cooperative` its leg is
written down after the cooperative's own residual. This matches the lender's
priority on the way in.

## 7. Receivable financing (#432)

`assign_receivable(lender, amount_cap)` is legal from `Draft` through
`Delivered`, and not while `Disputed`. It requires **cooperative and lender**
auth. The buyer is not a signer: its payouts are untouched, and it gets notice
through `ReceivableAssigned { cooperative, lender, amount_cap }`. Only one
assignment can exist at a time. `amount_cap` must be in `1..=MAX_TOTAL_AMOUNT`,
and the lender cannot be the cooperative.

`revoke_receivable()` also needs cooperative **and** lender auth (revocation
only with the lender's consent), in the same status range. It emits
`ReceivableRevoked`.

**Which payouts are assigned.** Every *terminal* payout leg to the
cooperative:

| Path | Cooperative leg |
| --- | --- |
| `settle` | `coop_pay` |
| `resolve_dispute_split`, `arbiter_rule_split` | `spl_coop` |
| `expire_remainder_window` (buyer default) | `exp_rem` |
| `expire_fx_shortfall_window` (buyer default) | `exp_fx` |

For each such leg the lender is paid first, up to what is left of the cap
(`ReceivableAssignment::paid` tracks the cumulative amount). The cooperative
gets the rest. Both legs keep the original `Payout` reason, so an indexer
still sees *why* the money moved, and `to` tells the two apart.

**Which are not.** Advance tranches are the cooperative's pre-harvest working
capital, and assigning them would defeat their purpose. Paths that pay the
cooperative nothing (`cancel`, `reclaim_on_nondelivery`,
`expire_delivery_window`) pay the lender nothing; the financing risk of a
failed deal is the lender's, as with any receivable.

**Allocation rungs.** The contract implements Rung 1: settlement is a lump sum
to the cooperative wallet, and the member allocation ledger is record-only.
The lender's carve-out comes off the top, and the ledger is untouched. A future
Rung 2/3 pro-rata payout would pro-rate the cooperative's residual *after* the
lender. That is a one-line ordering decision already made here.

**With yield.** The receivable split is applied *after* any loss write-down,
so the lender's priority holds on the net amount. If the pool cannot pay, the
lender's leg is queued like any other `PendingWithdrawal` (`party: Lender`).

## 8. Cost and size

- **Storage**: three new instance-storage keys (`YieldConfig`, `YieldState`,
  `Receivable`), present only when used. `Commitment` is unchanged, so its
  snapshots, `CommitmentView` and the dispute round-trip property are
  untouched.
- **CPU on existing paths**: one or two extra instance-storage reads (is a
  yield strategy or receivable configured?) — +0.5 % to +3 % in
  `budget.snapshot`, no new ledger entries or bytes.
- **WASM size**: the release WASM grows from 125,892 to 149,302 bytes. Main
  was already within 4 % of the network's 131,072-byte contract-size cap, so
  this change puts the artifact **over** it. The new items keep their `///`
  docs short, because every `///` line on a contract type, event or entry point
  is embedded in `contractspecv0`, which is 86 KB of main's 126 KB. Before a
  deploy, either the existing long rustdoc on the contract surface has to move
  to `//` comments or these docs, or the contract has to be split. See the PR
  description.

## 9. Tests

`contracts/escrow/tests/yield_and_receivables.rs`, against a mock pool with
accrual, liquidity-limit, freeze, failing-read and haircut (insolvency) hooks:

- **#429**: off-by-default flow unchanged, supply at `lock`, the
  `max_utilisation_bps` cap, a fully-tranche-1 deposit supplies nothing, a
  failing pool at `lock`, just-in-time withdrawal for claim and reclaim, and
  configuration validation, auth and immutability.
- **#430**: all eight terminal paths × three policies with yield present,
  checking `YieldDistributed`, exact per-party principal + yield, a drained
  escrow and pool, and token conservation.
- **#431**: utilisation spike (partial liquidity) with retries, a frozen pool
  at a tranche claim paid later by `settle`, a frozen pool at a terminal path
  completed by `retry_withdrawal`, partial liquidity across several retries,
  insolvency under each `LossBearer`, a loss spilling past the bearer,
  insolvency discovered after termination, `retry_withdrawal` refusals, and
  arbitration money isolation.
- **#432**: auth and buyer notice, input validation, lender-first-up-to-cap,
  a cap above the payout, tranches not assigned, cancellation, buyer default,
  dispute split, revocation with and without the lender's signature, the
  status window, the allocation ledger, and receivable + yield + pending +
  loss combined with full conservation.

`contracts/escrow/tests/yield_principal_model.rs` (#437) is a property test.
It runs random lifecycles twice, once without yield and once with a random
policy, loss bearer and utilisation, while the pool accrues, freezes and
limits liquidity between steps. It drives both to a terminal path, lets the
pool recover and drains the queue with `retry_withdrawal`, then checks that
each party's principal matches the no-yield run exactly and that the yield
went where the policy says. `Split` is checked to within one unit per
distribution, because rounding applies to each distribution separately. A
second property adds haircuts and checks that the parties lose exactly the
realized loss and never gain from it. Tokens are conserved after every step.
PR CI runs 128 cases; `just yield-principal-nightly` runs 10 000.
