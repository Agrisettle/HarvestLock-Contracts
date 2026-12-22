# Griefing by inaction — what happens when a party simply does nothing

Issue #116 asked, for each required action, what economic recourse the
other parties have today, and whether any scenario leaves funds genuinely
stuck with no path forward for anyone. This doc walks every required
action, then the four scenarios where inaction is not merely annoying but
value-destroying or profit-maximizing.

Ground truth is `contracts/escrow/src/lib.rs` and, for the off-chain
layer, `api/src/reputation.ts` in the sibling `HarvestLock` repo.
Companion docs: [`terminal-outcomes.md`](./terminal-outcomes.md) (what
each status pays), [`dispute-stalling.md`](./dispute-stalling.md)
(weaponized delay), [`dispute-frontrunning.md`](./dispute-frontrunning.md)
(races created by the missing guards).

## TL;DR

- **Most inaction has a recourse, but the recourse is usually "the harmed
  party calls a function later", not "the contract protects them".**
  There is no keeper, no bounty, and no permissionless rescue for the two
  paths that matter most (`reclaim_on_nondelivery` is buyer-gated;
  `confirm_delivery` has no substitute).
- **The previously-stuck scenario (cooperative never delivers, buyer
  absent) now has a permissionless escape hatch**: `expire_delivery_window`
  is callable by anyone after `delivery_deadline + remainder_window_secs`.
  It sets `Forfeited` and returns the balance to the buyer's address,
  so a lost key no longer locks funds forever. See §2.
- **Late operator attestation is bounded by an agreed window (#416).**
  `CommitmentTerms::attestation_window_secs`, measured from
  `delivery_deadline`, extends `confirm_delivery`'s cutoff to
  `delivery_deadline + attestation_window_secs`. After that window lapses,
  `confirm_delivery` returns `DeliveryDeadlinePassed` and only the
  non-delivery path (`reclaim_on_nondelivery` / `expire_delivery_window`)
  remains. The default `0` keeps the pre-#416 boundary at
  `delivery_deadline` itself.
- **The settlement asset's issuer sits above every one of these paths**
  (§4.5). For an issued stablecoin, the issuer can deauthorize the escrow
  address — freezing every transfer, including every deadline rescue — or
  deauthorize the cooperative, which makes `settle` revert forever once
  the commitment reaches `Delivered`. Only the issuer can undo either.
- **Two near-stuck scenarios are worse than they look because the
  griefer pays nothing:** a cooperative that never signals
  `ready_for_delivery`, and an operator that never marks the checkpoint
  or confirms delivery. Both can lock the buyer's deposit for the whole
  `delivery_window_secs` — up to 365 days through the API — and neither
  generates a strike, a bar, or any other record while it happens.
- **The warehouse operator is the only party with no on-chain payout and
  no off-chain consequence.** It can never take funds, but it can stop
  the deal indefinitely, attest late, attest a zero quantity, or never
  attest, and nothing in this repo records or prices any of it.
- **Doing nothing is sometimes the profit-maximizing move**, not just
  spite: a buyer facing an FX shortfall keeps the goods and the top-up
  and only loses a reputation record it may not need (§4.1).
- **The off-chain bar is not a safety net for liveness.** It is applied
  only when someone reads a *terminal* status through the API, only at
  new-commitment creation, and only to the buyer or cooperative. It
  cannot get funds out of a stuck contract.

## 1. Every required action, and who can unstick it

`T = 1,000,000`; advances 15% + 20% (`D = 350,000`); remainder
`R = 650,000`; delivery window 120 days. "Griefer cost" means what the
party doing nothing loses by doing nothing.

Clients no longer need to reproduce this table: the contract's
`available_actions()` view returns the currently callable functions, each
with its required `AuthParty` and bounding `ActionDeadline`, derived from
the same private predicates the real guards use. This table remains the
human-readable explanation of *why* each row is legal or not.

| Required action | Who must act | What inaction blocks | Who can unstick, and how | Griefer cost | Verdict |
| --- | --- | --- | --- | --- | --- |
| `lock` (fund the deposit) | Buyer | Everything; the deal never starts | **Anyone** via `expire_draft` after `draft_deadline` if `draft_expiry_secs > 0` (moves `Draft -> Cancelled` and releases pre-lock allocation); otherwise nobody (no funds at risk) | 0 | Safe — no funds at risk; bounded when `draft_expiry_secs > 0` |
| `set_allocation` | Cooperative | Nothing fund-moving; ledger is optional and record-only in v1 | Cooperative only; `lock` is not gated on it | 0 | Not a griefing surface |
| `release_advance_1/2` | **Anyone** | The tranche clock never starts | Anyone, immediately | — | Not a griefing surface |
| `claim_advance_1/2` | Cooperative | It forgoes its own money; after the window lapses the buyer can reclaim | Buyer via `reclaim_advance_*`; no third party needed | Forfeits the tranche (15–20% of `T`) | Buyer-protective; also the cooperative's own loss |
| `reclaim_advance_1/2` | Buyer | Its own vested refund sits in the contract | Buyer only; if it never acts, the money is swept to the cooperative on default or returned on forfeit/cancel | Forfeits the tranche on a default sweep | Buyer's own loss; see the race in `dispute-frontrunning.md` §3.2 |
| `mark_checkpoint` | Operator | Tranche 2 never opens; `ReadyForDelivery` unreachable | ***Nobody.*** The buyer's only exit is `reclaim_on_nondelivery` after `delivery_deadline` | 0; no record | **Griefing hole** (§4.3) |
| `ready_for_delivery` | Cooperative | Remainder is never requested; the deal stalls at `Advance2Released` | Nobody early. Buyer waits out `delivery_deadline`, then `reclaim_on_nondelivery`; or both sign `cancel` | 0; no record | **Griefing hole** (§4.2) |
| `fund_remainder` | Buyer | Delivery cannot be confirmed or settled | **Anyone** via `expire_remainder_window` (or `expire_remainder_with_bounty`) after the window; balance to the cooperative (minus optional `<= 100` bps caller bounty), buyer permanently barred | Loses the whole remaining escrow + bar | Complete remedy (§3.1) |
| `confirm_delivery` | Operator | `settle` never runs; the remainder is locked | Buyer after `delivery_deadline` via `reclaim_on_nondelivery`; or both sign `cancel`/`cancel_with_unwind` | 0; no record. The operator can attest late only inside the agreed `attestation_window_secs`; after it lapses `confirm_delivery` returns `DeliveryDeadlinePassed` and only the non-delivery path remains | Bounded by the agreed window; `0` keeps the historical boundary. See §4.3 and `dispute-frontrunning.md` §3.1 |
| `fund_floor_topup` | Buyer | `settle` blocked when floor price exceeds available escrow | **Anyone** via `expire_floor_topup_window` after `floor_topup_deadline`; balance to the cooperative (minus optional `<= 100` bps caller bounty), buyer barred | Loses remaining escrow + bar | Same deadline-gated remedy as `fund_fx_shortfall` |
| `fund_fx_shortfall` | Buyer | `settle` never runs; escrow sits in `Delivered` | **Anyone** via `expire_fx_shortfall_window` (or `expire_fx_shortfall_with_bounty`); cooperative gets the escrow (minus optional `<= 100` bps caller bounty), buyer barred | Keeps the shortfall; loses the bar only | **Remedy is incomplete** (§3.2) |
| `resolve_dispute` | All three | The freeze continues | **Anyone** via `expire_dispute_window` after the window; status restored exactly | 0; re-flag possible | Bounded per flag, unbounded in aggregate (`dispute-stalling.md`) |
| `settle` | **Anyone** | Funds stay in `Delivered` | Anyone; normally the cooperative (it gets paid) or the buyer (it gets the refund) | — | Self-interested caller exists |
| `reclaim_on_nondelivery` | **Buyer only** | The escrow never returns without the buyer's key; `Forfeited` is never recorded | **Anyone** via `expire_delivery_window` after `delivery_deadline + remainder_window_secs` | 0; no record unless the buyer or the fallback acts | Formerly stuck; see §2 |
| `extend_delivery_deadline` | **Buyer + cooperative** | A mutually agreed harvest delay keeps the deal alive without a cancellation/restart or a cooperative strike | Either party can still reclaim after the extended deadline; permissionless expiry follows its grace window | 0; the deadline only moves later and never backwards | Consent is unavailable once the original deadline has passed or while disputed |
| `cancel` / `cancel_with_unwind` | Buyer + cooperative | No early unwind; a terminal path may still exist | Nobody unilaterally — by design (`cancel_with_unwind` also records the PRD §7 advance unwind schedule with no penalty) | 0; no record | Mutual by definition; the rescue path for a dead operator (§4.4) |
| `reassign_buyer` | Current buyer + cooperative + incoming buyer | Irrelevant to funds | — | — | Not a griefing surface |

Two rows are narrower than they look, and both were tightened/loosened
recently:

- **`fund_remainder` does not apply to a fully-prepaid deal (#275).** When
  `advance1_bps + advance2_bps == 10_000` the deposit `lock` escrowed *is*
  `total_amount`, so there is no remainder: `ready_for_delivery` marks it
  funded, `expire_remainder_window` refuses with `RemainderAlreadyFunded`,
  and the buyer cannot be defaulted for skipping a call that would transfer
  zero tokens.
- **`lock` is only possible inside the delivery window (#277).** The window
  runs from `initialize` (`created_at + delivery_window_secs`), so a buyer
  cannot wait it out and then lock; `lock` refuses with
  `LockAfterDeliveryDeadline`. That removes the sequence where a late lock
  was immediately followed by `reclaim_on_nondelivery` — a `Forfeited`
  strike against a cooperative that never had a window to perform in.

Two structural notes from the table:

- **Every permissionless function is unpriced.** There is no caller fee.
  For each one, either a party benefits directly (`settle`,
  `expire_remainder_window`, `expire_fx_shortfall_window` all pay the
  cooperative; `release_advance_*` starts the cooperative's clock) or
  the harmed party calls it (`expire_dispute_window`). A third party
  never profits, so a third party never acts. Liveness is therefore
  assumed, not incentivized.
- **The two paths without a fallback are the two that protect the buyer
  and the buyer's exit, respectively**: `confirm_delivery` has no
  substitute (only the operator can attest), and
  `reclaim_on_nondelivery` is buyer-gated (only the buyer can reclaim).
  The asymmetry is deliberate — each is a judgment or a benefit owed to
  a specific party — but it means the contract's liveness depends on the
  operator and the buyer being present.

## 2. The previously stuck state: cooperative silent, buyer absent

Concrete: the buyer locks 350,000, the cooperative claims tranche 1
(150,000), then never delivers, never signals ready-for-delivery, and
never responds. The buyer's remainder is never funded, so the only
balance is 200,000.

After `delivery_deadline`:

- `reclaim_on_nondelivery` would return the 200,000 to the buyer — but
  **only the buyer can call it.** It requires `c.buyer.require_auth()`.
- `cancel` would return the 200,000 — but it requires the cooperative's
  signature too, which will not come.
- `expire_remainder_window` is not available: it needs
  `ReadyForDelivery`, which the cooperative never triggered.
- `settle`, `reclaim_advance_*` as a rescue, `expire_dispute_window`,
  `reassign_buyer` — none apply.
- The operator has no function that can move the balance.

**After `delivery_deadline + remainder_window_secs`** (the grace period):

- **Anyone** can call `expire_delivery_window`. It is permissionless,
  requires no auth, sets the status to `Forfeited`, and transfers the
  200,000 to `c.buyer`'s address. If the buyer's key is merely lost, the
  funds reach the address and the buyer can recover them off-chain or via
  key recovery. The cooperative's non-delivery is now recorded as
  `Forfeited` on-chain.

The grace period — `remainder_window_secs`, the same window re-used by
`fx_shortfall_deadline` and `dispute_deadline` — gives the buyer a full
window to act unilaterally before the permissionless path opens. A buyer
who is merely slow still has that window; only a genuinely absent or key-
lost buyer falls through to the fallback.

The cooperative cannot even clear the commitment prior to this: it keeps
the 150,000 it already claimed and the deal does not reach a terminal
status until `expire_delivery_window` (or `reclaim_on_nondelivery`) is
called. `api/src/reputation.ts` does not record the non-delivery until
one of those transitions happens.

The mirror case — cooperative delivers, buyer disappears — is **not**
stuck. `expire_remainder_window` and `expire_fx_shortfall_window` are
permissionless, and even if the cooperative has to call them itself, it
gets paid. The asymmetry exists because the buyer's failure is
deadline-detectable while the seller's is not (the module doc's own
explanation for two-phase funding).

## 3. Buyer-default paths: complete for the remainder, incomplete for FX

### 3.1 Remainder default — the cooperative has a real remedy

Buyer funds the deposit (350,000), the cooperative advances the deal to
`ReadyForDelivery`, the buyer never funds the 650,000 remainder.

- Anyone calls `expire_remainder_window` after the window.
- The cooperative receives the whole 200,000 still in the contract (the
  two unclaimed advances), or 0 if it already claimed both.
- The buyer is permanently barred on observation.
- The cooperative's loss is the expected sale, not the escrow. It may
  even be whole if its early-season costs are below the 350,000 deposit.

This is the best-designed griefing remedy in the contract: deadline-
triggered, permissionless, destination fixed, and the penalty funds the
harmed party. Its only flaw is the sweep's interaction with lapsed but
unreclaimed tranches ([`dispute-frontrunning.md`](./dispute-frontrunning.md)
§3.2).

### 3.2 FX-shortfall default — the buyer can rationally refuse

State: `Delivered`, full delivery at full grade, escrow 1,000,000, fresh
rate makes the obligation 1,350,000, recorded shortfall 350,000,
deadline passes with no top-up.

- Anyone calls `expire_fx_shortfall_window`; the cooperative receives the
  650,000 remainder (plus its 350,000 claimed advances) = 1,000,000.
- The buyer keeps the 350,000 it did not pay and the goods the contract
  values at 1,350,000. Its cash position is **350,000 better than if it
  had performed**.
- Its only additional loss is the permanent bar.

The cooperative's remedy is "everything still escrowed", which is the
stale-rate value, not the obligation. The shortfall was never collateral.
The cooperative must also be the one to call the expiry, because no third
party is paid to and the buyer has no reason to. It will, since it gets
the escrow — but if the cooperative is the one that is also gone, the
funds sit. Again, liveness depends on an interested party, not on the
contract.

This is the clearest case where **inaction is profitable**: the buyer's
marginal decision after delivery is "pay 350,000 for no additional goods,
or keep it and accept a bar". The bar is the only deterrent, and it is
address-scoped and not enforced on-chain.

## 4. The griefing holes: operator and cooperative silence

### 4.1 The operator can never be replaced

There is no `reassign_operator`, no admin, no upgrade, and no fallback
attestation. `mark_checkpoint` and `confirm_delivery` are the operator's
alone. If the operator's key is lost, the deal can only end in:

- `Forfeited` (buyer calls `reclaim_on_nondelivery` after the deadline),
  or
- `Cancelled` (both remaining parties agree to unwind), or
- `Defaulted` (only if the remainder was never funded and the
  cooperative reaches `ReadyForDelivery` — which needs
  `mark_checkpoint`, so this is usually unreachable too).

The cooperative's early advances stay with it in every case, but the
remainder is lost. The operator suffers nothing: no fee is withheld, no
strike, no bar, no event type. Even a *present* operator can do this
without consequence by simply not calling the function, because there is
no deadline on `mark_checkpoint` or `confirm_delivery` and no service
level recorded on-chain.

### 4.2 The cooperative can hold the buyer's deposit hostage

Before `ready_for_delivery`, the buyer's only exits are:

- `cancel` — needs the cooperative's signature;
- `reclaim_on_nondelivery` — needs `delivery_deadline` to pass.

A cooperative that wants leverage (a price renegotiation, a side deal, or
simply to deny a competitor liquidity) can refuse to signal
`ready_for_delivery` and let the delivery clock run. The buyer's 350,000
is locked for up to `delivery_window_secs` — 120 days in the app default,
up to 365 days through the API — while the cooperative earns nothing but
pays nothing either. There is no penalty for the delay, no strike, and
no status that records it. The buyer's "remedy" is to wait and then take
its own deposit back via a forfeiture that also strikes the cooperative.

Compare the reverse: a buyer who stalls at `ReadyForDelivery` hands the
cooperative the entire balance. The contract punishes buyer delay and
not seller delay, because only the buyer's obligation has a deadline
that triggers a transfer to the counterparty.

### 4.3 The operator can under-attest, not just abstain

`confirm_delivery(delivered_quantity, grade_index)` is authoritative and
trusted as-is. An operator can attest `delivered_quantity = 0` (or
`grade_index` = the lowest entry) and drive `settlement_bps` to 0, after
which `settle` refunds the entire remainder to the buyer and the
cooperative gets only its claimed advances. It can also attest a full
quantity at the lowest grade. There is no receipt hash, no second
signature, and no on-chain appeal; the PRD assigns grade appeals to the
operator's own process, which is not implemented here. The operator's
incentive to do this is whatever the buyer is willing to pay off-chain —
and again, no consequence attaches to the operator itself.

The late-attestation part is now bounded (#416). `confirm_delivery` is
accepted only while `now <= delivery_deadline + attestation_window_secs`;
strictly after that it returns `DeliveryDeadlinePassed` and the buyer's
non-delivery path is exclusive. `attestation_window_secs = 0`, the default,
makes the cutoff `delivery_deadline` itself, so a commitment that does not
opt in behaves exactly as before. A positive window preserves the
operator's ability to attest late for at most the agreed period; it does not
remove the operator's power to attest a low quantity inside that period.

### 4.4 Mutual cancellation is the only rescue from a dead counterparty key

`cancel` requires buyer and cooperative, so it cannot rescue a deal from
an absent cooperative. But it is the only path that unwinds a deal when
the **operator** is dead while the buyer and cooperative are both
present: it is legal from `ReadyForDelivery`, returns the entire balance
to the buyer, leaves claimed advances with the cooperative, and records
no forfeiture. Both sides are at least as well off as the `Forfeited`
outcome, and the cooperative avoids a strike. This is a real, useful
property — and it is also why the cooperative's hostage strategy in
§4.2 has a negotiated ending: the buyer can offer to cancel, and the
cooperative can accept without a penalty.

### 4.5 The settlement-asset issuer can freeze a deal from outside

This is not griefing by a named party, but it produces the same outcome and
so belongs in this document. If the commitment settles in a classic asset
whose issuer has `AUTH_REVOCABLE` / `AUTH_CLAWBACK_ENABLED` set:

- **Deauthorizing the escrow contract address** freezes every transfer into
  or out of escrow: claims, reclaims, `cancel`, `fund_remainder`, `settle`,
  both expiry sweeps, and `reclaim_on_nondelivery`. Tokenless transitions
  still run, so the commitment can reach `ReadyForDelivery` (or sit in
  `Delivered`), but **no terminal status is reachable** and the balance
  cannot move. The funds are frozen, not stolen — they are released by the
  normal path after the issuer re-authorizes — but nothing in the contract
  can force that, and every deadline rescue is dead until it happens.
- **Deauthorizing the cooperative** blocks its claims but not the buyer's
  reclaims. If delivery is confirmed anyway, `settle` reverts on its payout
  to the cooperative, and `cancel` is unavailable from `Delivered`: the
  commitment is **permanently stuck in `Delivered`** until the issuer
  re-authorizes. This is the state to watch for operationally.
- **Clawing back part of the balance** does not block `settle`. The split
  is balance-based, so the cooperative — the residual claimant — absorbs
  the loss at full delivery, the buyer's refund stays as computed (zero in
  the pinned case), and the clawed-back tokens are simply burned. That is
  an economic loss, not a stuck state.

The escrow now checks SAC authorization before moving value and fails early
with `Error::EscrowTokenUnauthorized` when its own address is frozen, or
`Error::RecipientTokenUnauthorized` when a payout recipient is frozen (#494).
The permissionless `get_token_authorization` view reports `token`, whether the
token exposes SAC `authorized` (`available`), and the escrow address's
`escrow_authorized` state, so operators can tell a freeze from other failures.
These checks turn the token-layer failure into a clear contract error and
prevent partial state changes; they cannot lift the freeze.

No contract change can prevent any of this; the issuer's powers are a
property of the chosen settlement asset. A pilot should treat them as a
counterparty-selection and monitoring item, not a code guarantee. See
[`threat-model.md`](./threat-model.md) entry 31; the behavior is pinned in
`contracts/escrow/tests/asset_issuer_controls.rs`.

## 5. What "recourse" actually means here

| Scenario | Is there a path? | Who must act | Is the harmed party made whole? |
| --- | --- | --- | --- |
| Buyer never funds remainder | Yes | Anyone (`expire_remainder_window`) | Cooperative gets all escrow; sale is lost |
| Buyer never funds FX shortfall | Yes | Anyone (`expire_fx_shortfall_window`) | Cooperative gets stale-rate value; shortfall lost |
| Cooperative never claims advances | Yes | Buyer (`reclaim_advance_*`) | Buyer recovers the tranche after the window |
| Cooperative never delivers, buyer present | Yes | Buyer (`reclaim_on_nondelivery`) | Buyer recovers the balance; strike recorded |
| Cooperative never delivers, buyer absent | Yes (after grace) | Anyone (`expire_delivery_window` after `delivery_deadline + remainder_window_secs`) | Buyer's address receives balance; Forfeited recorded |
| Cooperative never signals ready-for-delivery | Yes, but late | Buyer after `delivery_deadline`, or both via `cancel` | Deposit locked for the whole delivery window; no penalty |
| Operator never marks checkpoint | Yes, but late | Buyer after `delivery_deadline` | Deposit locked; no penalty for the operator |
| Operator never confirms delivery | Yes, but late | Buyer after `delivery_deadline`; or both via `cancel` | Remainder locked; no penalty for the operator |
| Operator attests zero quantity | **No** | Nobody | Cooperative loses the remainder; no appeal on-chain |
| Dispute never resolved | Yes | Anyone (`expire_dispute_window`) | Status restored; delay not compensated |
| Issuer deauthorizes the escrow address | **No** | Issuer only | Funds frozen (not lost); every value-moving call, including the deadline rescues, is blocked |
| Issuer deauthorizes the cooperative before `settle` | **No** | Issuer only | Commitment stuck non-terminal in `Delivered`; remainder frozen |
| Issuer claws back part of the escrow balance | Yes (`settle`) | Anyone | Cooperative absorbs it at full delivery; no on-chain recourse |
| Nobody calls `settle` | Yes, if there is money to move | Cooperative or buyer (self-interest) | Fine; no bounty needed |

The pattern is consistent: **the contract's liveness is provided by the
party who benefits, not by the protocol.** Where the beneficiary is
absent, or where the only actor is the party who caused the problem,
there is no rescue. Of the parties' own actions, only one combination
leaves funds with no path at all (the issuer rows add two more that no
party can undo), but several leave a harmed party waiting out a window
with no compensation.

## 6. Off-chain reputation does not close the gap

`api/src/reputation.ts` records consequences only for a fresh transition
into `Defaulted` or `Forfeited`, when the API observes it:

- the cooperative's §2 walk-away records **nothing**, because no terminal
  status is ever reached;
- the operator's §4.1/§4.3 behaviour records **nothing**, because there
  is no operator event type;
- a party that stalls in `Disputed` or simply leaves a commitment in
  `Locked` records **nothing**, because there is no transition;
- a `Defaulted` the API never reads (no `GET`, no submission with
  `refreshContractId`) records **nothing** — the recording is a
  best-effort cache side effect, not an event listener;
- the bar is enforced only when creating a new commitment through the
  API, only for the buyer and cooperative, and not for a buyer arriving
  via `reassign_buyer`.

So the reputation layer is a deterrent for the narrow, observable cases
(buyer remainder default, cooperative non-delivery that the buyer
actually reports) and a non-factor for precisely the inaction cases this
issue is about. See [`terminal-outcomes.md`](./terminal-outcomes.md) §7
for the full matrix.

## 7. What would close the holes (product decisions, not implemented here)

Listed so the gaps are explicit rather than implied, roughly in
value-for-complexity order:

1. ~~**A permissionless forfeiture fallback**~~ **Implemented** as
   `expire_delivery_window` (callable after `delivery_deadline +
   remainder_window_secs`, permissionless, transfers to the buyer,
   status `Forfeited`). The genuinely-stuck scenario in §2 is closed.
2. ~~**A `delivery_deadline` guard on `confirm_delivery`**~~ **Implemented
   (#199, extended by #416)**: `confirm_delivery` is rejected with
   `DeliveryDeadlinePassed` after `delivery_deadline +
   attestation_window_secs` (`0` = the original `delivery_deadline`). With a
   positive window the operator and the buyer can both act during that
   window; after it lapses only the non-delivery path remains. See
   [`dispute-frontrunning.md`](./dispute-frontrunning.md) §3.1.
3. **Require resolved tranches before either expiry sweep**, mirroring
   `settle`'s `TrancheUnresolved` guard, so a sweep cannot eat a vested
   reclaim right.
4. **An operator replacement path.** The bounded attestation window
   (#416) now caps how long a late attestation can race forfeiture, but a
   lost operator key still has no recovery path: the contract has no
   three-party-consented `reassign_operator` alternative.
5. ~~**A caller bounty on permissionless terminal calls**~~ **Implemented (#453)**
   via `CommitmentTerms::caller_bounty_bps` (default `0`, capped at
   `MAX_CALLER_BOUNTY_BPS = 100` bps = 1% of swept balance) and the
   permissionless bounty entry points `expire_remainder_with_bounty`,
   `expire_fx_shortfall_with_bounty`,
   `expire_delivery_with_bounty`, and `expire_floor_topup_window`.
   **Why the early-trigger incentive is contained:**
   - Every buyer cure/reclaim window is **inclusive** (`now <= deadline`),
     while every permissionless expiry call is **strictly exclusive**
     (`now > deadline`). At `now == deadline`, every bounty call rejects with
     `*WindowNotPassed` / `DeliveryGraceWindowNotPassed` while the buyer's
     funding or reclaim still succeeds — a keeper cannot trigger a sweep a
     single second early.
   - `expire_delivery_with_bounty` sits behind the full
     `delivery_deadline + remainder_window_secs` grace period, so an active
     buyer can always call `reclaim_on_nondelivery` for zero bounty before
     any keeper becomes eligible.
   - Default `caller_bounty_bps = 0` leaves zero-bounty commitments completely
     unchanged, and the 100 bps cap bounds keeper extraction to at most 1%.
   - **Residual consideration:** on `expire_remainder_with_bounty`, a
     lapsed-but-unreclaimed advance tranche is still part of the swept
     balance, and a positive bounty gives keepers a financial incentive to
     fire promptly at `remainder_deadline + 1`. Buyers who intend to reclaim
     a lapsed tranche should do so before `remainder_deadline` closes (see
     item 3 above and [`dispute-frontrunning.md`](./dispute-frontrunning.md)
     §3.2).
6. **Record the non-terminal failure modes off-chain** (operator
   silence, repeated flags, abandoned commitments) if the product wants
   reputation to cover them. That is an API/product change, not a
   contract one, and `standing_events` already has the shape for it.
7. **Choose the settlement asset deliberately** (§4.5). Issuer
   deauthorization and clawback cannot be defended contract-side; agree
   the issuer's freeze policy up front, monitor the escrow address's
   authorization state, and treat a freeze as an off-chain incident. This
   is counterparty due diligence, not code.

None of these are implemented in this PR — this issue asked for the
analysis, and the analysis is that the contract is safe against theft by
inaction but not against **value being locked or delayed** by it.

This extends [`threat-model.md`](./threat-model.md)'s trust assumption 2
("the warehouse operator is honest") with what happens when it is simply
*absent* rather than dishonest, and its stalling verdict 16 with the
griefing paths that need no dispute at all.
