# Arbitration design and incentive analysis

Issue #447 asked for an economic and adversarial analysis of on-chain
arbitration in HarvestLock: how parties and arbiters behave under frivolous
flags, collusion, bribery, and no-shows; how bonds, fees, and panels shift
those incentives; and an explicit recommendation for the pilot (no arbiter,
single arbiter, or panel).

Ground truth is `contracts/escrow/src/lib.rs` (issues #443, #445, #446) and
the PRD ([`docs/PRD.md`](https://github.com/Agrisettle/HarvestLock/blob/main/docs/PRD.md)
in the sibling `HarvestLock` repo). Companion docs:
[`dispute-scope.md`](./dispute-scope.md) (original non-arbitration scope),
[`dispute-stalling.md`](./dispute-stalling.md) (stalling incentives before
arbitration), [`dispute-frontrunning.md`](./dispute-frontrunning.md) (race
exposure), [`terminal-outcomes.md`](./terminal-outcomes.md) (terminal payouts
and reputation including `SettledBySplit`),
[`fees-by-party.md`](./fees-by-party.md) (transaction and arbitration fee
budgets), and [`threat-model.md`](./threat-model.md) (contract risk register).

## TL;DR

- **Every attack below has either an on-chain defence or an explicit
  accepted-risk verdict (§5).** No attack is left unaddressed.
- **No-show bonds solve liveness, not bribery.** Posting a bond `B` at
  `accept_arbitration` and forfeiting it 50/50 on `forfeit_arbiter_bond` turns
  arbiter abandonment from a free griefing vector into a strictly negative
  payoff (`-B`). It does **not** deter a bribed arbiter, because a bribed
  arbiter still submits a ruling within `ruling_deadline` and collects both
  `B` and `F`.
- **Single-arbiter bribery breaks down whenever the value at stake `L` exceeds
  the arbiter's discounted future fee stream `N_future × F`.** For a small
  pilot with few repeat deals, a single unknown arbiter is economically
  bribable; only an institutional arbiter with external reputational capital
  (`R_ext >> L`) makes single-arbiter mode credible.
- **A commit-reveal panel now exists in the contract (#442).** The
  recommendation below is about the pilot and is unchanged: having the
  mechanism does not solve recruiting and paying the arbiters.
- **Multi-arbiter panels (`k`-of-`n`) raise the bribery cost `k`-fold**, but
  multiply fee overhead, signing latency, and off-chain recruitment complexity
  beyond what a v1 agricultural pilot can absorb.
- **Explicit pilot recommendation (§4): default to `None` (no arbiter
  configured)** — use `flag_dispute` + on-chain evidence anchoring (#445) +
  mutual `resolve_dispute_split` (#443) alongside the warehouse operator's
  appeals process (PRD §4.1). Enable the **single-arbiter** opt-in (#446)
  only for high-value pilot deals where both buyer and cooperative consent in
  `Draft` to an independent institutional arbiter (never HarvestLock itself,
  per PRD §4.5) with `B >= 2 × F`. Defer **panels** until post-pilot volume
  justifies them.

---

## 1. Baseline deal and implemented primitives

Numerical examples reuse the baseline commitment from
[`terminal-outcomes.md`](./terminal-outcomes.md) and
[`dispute-stalling.md`](./dispute-stalling.md) so payoffs compare directly:

| Symbol | Baseline value | Meaning |
| --- | ---: | --- |
| `T` | 1,000,000 | `total_amount` (7-decimal token units) |
| `D` | 350,000 | Deposit locked at `lock` (`15% + 20%`) |
| `R` | 650,000 | Remainder funded at `fund_remainder` |
| `E` | up to 1,000,000 | Remaining escrow balance when a dispute is flagged |
| `F` | 10,000 (1% of `T`) | `ArbiterConfig::fee_amount`, split by `buyer_fee_bps` |
| `F_b`, `F_c` | 5,000 / 5,000 | Buyer and cooperative shares (`F_b + F_c == F` exactly) |
| `B` | 20,000 (`2 × F`) | `ArbiterConfig::bond_amount`, posted at `accept_arbitration` |
| `W_d` | 7 days | `remainder_window_secs` (dispute freeze bound) |
| `W_r` | 7 days | `ArbiterConfig::ruling_window_secs` |
| `g` | ~5,000 stroops | Gas/inclusion cost per authenticated call ([`fees-by-party.md`](./fees-by-party.md)) |

The contract implements three composable layers in `contracts/escrow/src/lib.rs`:

1. **Evidence anchoring (#445):** `flag_dispute(flagger, reason_code, evidence_hash)`
   and `add_evidence(caller, evidence_hash)` record 32-byte digests (`BytesN<32>`)
   from any named party while `Disputed`, capped at `MAX_DISPUTE_EVIDENCE = 16`
   per commitment.
2. **Partial-split settlement (#443):** `resolve_dispute_split(cooperative_bps)`
   (buyer + cooperative auth) or `arbiter_rule_split(cooperative_bps)` (arbiter
   auth) divides the remaining escrow balance `E`:
   `coop_amount = floor(E × cooperative_bps / 10_000)`,
   `buyer_amount = E - coop_amount`, transitioning to terminal
   `Status::SettledBySplit`.
3. **Optional single-arbiter fee & bond lifecycle (#446):**
   - `configure_arbitration(config)` in `Draft` (buyer + cooperative consent;
     one-time, immutable; `arbiter != buyer && arbiter != cooperative`).
   - `fund_arbiter_fee(payer)` while `Disputed` (each party pays its agreed
     share; transitions `None -> Funding -> FeeFunded`).
   - `accept_arbitration()` by `arbiter` once `FeeFunded` (posts `B`, opens
     `ruling_deadline = now + W_r`, extends `dispute_deadline` to at least
     `ruling_deadline`, blocks `expire_dispute_window` with
     `Error::ArbitrationActive`).
   - Three mutually exclusive exits from `Accepted`, each conserving 100% of
     `E + F + B`:
     - **Ruling (`now <= ruling_deadline`):** `arbiter_rule_split` pays
       `F + B` to the arbiter and splits `E` into `Status::SettledBySplit`.
     - **No-show (`now > ruling_deadline`):** permissionless
       `forfeit_arbiter_bond` refunds `F_b` to buyer and `F_c` to cooperative,
       splits `B` 50/50 (`coop_bond = B / 2`, `buyer_bond = B - coop_bond`),
       clears arbitration state, and leaves `Status::Disputed` open.
     - **Early party settlement:** `resolve_dispute` (3-party) or
       `resolve_dispute_split` (buyer + cooperative) refunds `F_b` and `F_c`
       and returns `B` in full to the arbiter.

---

## 2. Adversarial and incentive analysis

### 2.1 Frivolous dispute flags (stalling and griefing)

**Attack:** A losing party flags a spurious dispute to freeze settlement,
delay a default bar, or impose illiquidity on a cash-constrained counterparty
([`dispute-stalling.md`](./dispute-stalling.md) §3).

**Payoff model:** Flagging costs only gas `g` (no flagging bond). A single
lapsed flag freezes the deal for `W_d`. Re-flagging after expiry is capped at
`MAX_DISPUTE_FLAGS = 3` lapsed windows (`Error::DisputeCapReached`), bounding
total stalling to `3 × W_d`. Escalating a frivolous flag into arbitration
requires the flagger to post its fee share `F_i` (e.g. 5,000), and if the
dispute is patently meritless an honest arbiter rules `0` or `10_000` bps
against the flagger, making escalation negative-EV (`-F_i - g`).

**How mechanism choices change incentives:**
- **Evidence anchoring (#445):** Forces the flagger to either leave
  `reason_code`/`evidence_hash` empty (an immediate off-chain red flag to the
  arbiter and counterparties) or commit to a falsifiable digest at flag time.
- **Arbiter fee split (`buyer_fee_bps`):** Requiring both parties to fund a
  share prevents unilateral fee-griefing, while a loser-pays model is
  intentionally avoided on-chain because the contract does not distinguish
  "winner" from "loser" on partial splits (e.g., a 60/40 compromise).
- **Flagging bond (not implemented):** Adding a separate slashing bond on
  `flag_dispute` would further deter stalling, but risks chilling legitimate
  smallholder cooperatives from flagging real delivery or payment anomalies
  when they are liquidity-constrained at harvest.

**Verdict: Partially defended (bounded) + accepted residual risk.** Serial
stalling is bounded at `3 × W_d` by `MAX_DISPUTE_FLAGS`; post-deadline
delivery-confirmation races are closed (#199,
[`dispute-frontrunning.md`](./dispute-frontrunning.md) §3.1); evidence hashes
make frivolous flags auditable off-chain. The remaining cost of up to three
free freeze windows without a flagging bond is an explicit accepted risk to
preserve accessibility for cash-constrained cooperatives.

---

### 2.2 Collusion between one party and the arbiter

**Attack:** Before or during the deal, one economic party (buyer or
cooperative) secretly controls or coordinates with `arbiter` so that whenever
a dispute is flagged, `arbiter_rule_split` awards `10_000` bps (if colluding
with cooperative) or `0` bps (if colluding with buyer) regardless of evidence.

**Payoff model:** Suppose buyer and arbiter collude after delivery (`E = R =
650,000`, `F = 10,000`, `B = 20,000`). The buyer flags a dispute from
`Delivered`, both parties fund `F` (`F_b = 5,000`, `F_c = 5,000`), the
colluding arbiter accepts (`-B`), and immediately rules `cooperative_bps = 0`.
Net gain to the buyer+arbiter coalition:

```
Coalition gain = R + F_c - 2g = 650,000 + 5,000 - 2g = 655,000 - 2g
```

The bond `B` provides **zero** deterrent against collusion: the arbiter rules
inside `ruling_deadline`, recovers `B` in full, and even pockets the
victim's fee share `F_c`.

**Defences in code:**
1. **Mutual selection in `Draft`:** `configure_arbitration` requires **both**
   `buyer` and `cooperative` authorization (`require_once_each`), so neither
   party can unilaterally install a friendly arbiter.
2. **Direct identity check:** `configure_arbitration` rejects
   `config.arbiter == c.buyer || config.arbiter == c.cooperative` with
   `Error::InvalidArbiterConfig`.
3. **Immutable once configured:** Neither party can swap the arbiter mid-deal
   (`Error::ArbiterAlreadyConfigured`).
4. **Opt-out at `Draft`:** Because `configure_arbitration` runs before `lock`,
   a party that does not trust the proposed arbiter never locks funds.
5. **Public evidence trail (#445):** On-chain `DisputeEvidence` digests and
   `DisputeSplitSettled` events make a blatantly biased ruling publicly
   verifiable off-chain for institutional sanctions or legal recourse.

**Residual exposure:** The contract cannot detect a **Sybil arbiter** (a
separate keypair secretly owned by the buyer or cooperative) or a warehouse
operator colluding with one side. If a cooperative blindly co-signs an
arbiter address chosen by the buyer without off-chain KYB verification, the
contract cannot save them.

**Verdict: Partially defended on-chain; Sybil/off-chain collusion is an
accepted risk mitigated by counterparty vetting and panel/institutional
selection.**

---

### 2.3 Bribery and ex-post side-payments to the arbiter

**Attack:** Even when `arbiter` was genuinely independent at `Draft`, once a
high-value dispute arises (`E = 650,000`), the losing party offers an
off-chain side-payment `P` (cash, mobile money, or a separate Stellar
transfer) in exchange for a favourable `cooperative_bps`.

**Payoff inequality (single arbiter):** Let `V_rep` be the arbiter's expected
present value of future arbitration fees plus external institutional
reputation (`V_rep = N_future × F + R_ext`). The losing party is willing to
pay up to `P_max = L - ε` (where `L <= E` is the value swung by the ruling).
The arbiter accepts the bribe whenever:

```
P > V_rep   ⟺   L > N_future × F + R_ext
```

Notice two crucial consequences:
1. **Raising the no-show bond `B` does NOT appear in this inequality.** The
   bribed arbiter submits a timely ruling and recovers `B` completely.
2. **Raising the fee `F` helps only linearly via `N_future × F`,** and high
   `F` prices out small deals (at `F = 1%` of `T`, an unrenowned arbiter with
   no external reputation `R_ext ≈ 0` needs `N_future > 65` future deals just
   to resist a bribe on a single `R = 650,000` dispute!).

**How panels change the inequality:** With a `k`-of-`n` panel (e.g., 2-of-3
or 3-of-5) where arbiters are drawn from an independent pool:
- The briber must corrupt at least `k` arbiters, raising minimum bribe cost
  from `V_rep` to `k × V_rep` (plus coordination risk: an honest arbiter who
  is approached can expose the bribery attempt).
- However, naive open-ballot panels still suffer from **Schelling-point /
  lazy voting** and **last-voter bribery** (the briber only buys the pivotal
  tie-breaking vote), which requires commit-reveal voting and slashing for
  incoherent votes — major smart-contract and UX complexity.

**What #442 implements:** commit-reveal voting with a threshold and a strict
plurality, so nobody can see a pivotal vote to buy before the commit phase
closes, and a copied commitment can never be opened. It does **not** implement
fees, bonds or slashing: an arbiter that stays silent loses nothing, and one
that shares its salt with a briber can prove its vote. `k × V_rep` is therefore
the bound only when the arbiters have reputations of their own to lose.

**Verdict: Accepted risk for single-arbiter mode, bounded by deal size and
institutional selection.** On-chain code cannot observe off-chain side
payments. Single-arbiter mode is economically safe *only* when the chosen
arbiter carries external reputational/legal capital `R_ext >> E` (e.g., an
established commodity exchange, agricultural cooperative federation, or
licensed arbitrator) — never an anonymous keypair.

---

### 2.4 Arbiter no-show and liveness griefing

**Attack:** An arbiter accepts a funded dispute (extending `dispute_deadline`
to `ruling_deadline` and blocking `expire_dispute_window` with
`ArbitrationActive`), then disappears without ruling — either from negligence
or because a stalling party paid them a tiny bribe to delay settlement.

**Payoff model:**
- **Without a no-show bond (`B = 0`):** Accepting and vanishing costs the
  arbiter only one transaction fee `g`. A party wanting an extra `W_r` delay
  only needs to pay the arbiter `> g` to accept and ghost.
- **With a no-show bond (`B > 0`, #446):**
  - Accepting locks `B` in the contract until `ruling_deadline`.
  - If the arbiter fails to rule by `ruling_deadline`, **anyone**
    (permissionlessly) calls `forfeit_arbiter_bond` at `now > ruling_deadline`.
  - Arbiter payoff = `-B - g` (loses the entire bond, receives `0` fee).
  - Buyer receives `F_b + (B - floor(B / 2))`; cooperative receives
    `F_c + floor(B / 2)` — both parties are compensated for the delay and
    recover 100% of their fee.
  - Because `arbiter_rule_split` (`now <= ruling_deadline`) and
    `forfeit_arbiter_bond` (`now > ruling_deadline`) are strict timestamp
    complements, there is no race window where an arbiter can rule late to
    escape forfeiture.
  - Even if a party tries to bribe the arbiter to no-show, the bribe must now
    exceed `B + F + V_rep` (at least `3 × F` when `B = 2 × F`), which is far
    more expensive than simply bribing for a biased ruling — so paid no-shows
    are strictly dominated.

**Edge case:** What if the arbiter never calls `accept_arbitration` at all
after `FeeFunded`?
- No bond was posted yet, so `forfeit_arbiter_bond` does not apply.
- Because `phase == FeeFunded` (not `Accepted`), `expire_dispute_window` is
  **not** blocked once `dispute_deadline` passes, and automatically refunds
  `F_b` and `F_c` in full. The deal suffers zero extra delay beyond `W_d`.

**Verdict: Defended economically for `B > 0`.** Setting `B >= 2 × F` makes
no-show strictly negative-EV and compensates both parties on forfeiture. The
residual liveness delay of a single `W_r` window if an arbiter truly loses
their key or goes offline is an accepted, bounded risk.

---

### 2.5 Asymmetric fee-funding refusal (escalation stalling)

**Attack:** A commitment has `buyer_fee_bps = 5_000` (`F_b = 5,000`,
`F_c = 5,000`). Buyer flags a dispute and calls `fund_arbiter_fee(buyer)`
(`phase = Funding`), while the cooperative refuses to fund `F_c`. Because
`accept_arbitration` requires `FeeFunded`, the arbiter can never accept.

**Payoff & safety analysis:**
- The cooperative cannot trap the buyer's `5,000`: when `expire_dispute_window`,
  `resolve_dispute`, or `resolve_dispute_split` executes, `buyer_fee_paid` is
  refunded in full (`Payout("fee_ref")`).
- However, a 50/50 split does mean **neither party can unilaterally compel
  arbitration** without the other's fee contribution.
- **Configuration knob:** If a deal wants unilateral escalation by one side
  (e.g., whoever wants arbitration pays), `configure_arbitration` supports
  `buyer_fee_bps = 10_000` (buyer funds 100% alone) or `buyer_fee_bps = 0`
  (cooperative funds 100% alone), in which case one call moves directly to
  `FeeFunded`.

**Verdict: Fund safety defended; unilateral-escalation deadlock under split
fees is an accepted trade-off.** Split fees require mutual buy-in to invoke
the arbiter, preventing one party from forcing arbitration fees onto the
other without consent; deals needing unilateral escalation can set
`buyer_fee_bps` to `0` or `10_000` (or `fee_amount = 0` with an off-chain
retainer).

---

### 2.6 Early-settlement fee dodging ("free-riding on arbiter work")

**Attack:** Both parties fund `F`, the arbiter accepts (posting `B`), spends
days reviewing evidence, and signals an expected ruling (e.g., 60/40). Before
the arbiter submits `arbiter_rule_split`, the buyer and cooperative co-sign
`resolve_dispute_split(6_000)`. Per #446's early-settlement rule, both parties
get `F_b` and `F_c` refunded and the arbiter gets only `B` back — receiving
`0` compensation for their work.

**Payoff model:** Both parties jointly save `F` (`5,000` each) while
achieving the identical 60/40 split. Rational parties always prefer settling
before the arbiter's transaction lands if they learn the ruling beforehand.

**Operational defence:** An arbiter should **never disclose a draft ruling**
before submitting `arbiter_rule_split` on chain. If parties settle genuinely
on their own without knowing the arbiter's decision, returning `B` and
refunding `F` is the intended incentive to encourage amicable settlement!
(A future v2 refinement could introduce a non-refundable acceptance stipend
`F_accept < F` paid to the arbiter on early settlement once `Accepted`, at
the cost of an extra configuration parameter.)

**Verdict: Accepted risk in v1, mitigated operationally by arbiter
confidentiality prior to on-chain submission.**

---

### 2.7 Evidence flooding, storage exhaustion, and PII leakage

**Attack:** A party spams `add_evidence` to bloat contract instance storage
and drive up Soroban rent/CPU costs for all subsequent calls, or posts raw
farmer personal data (phone numbers, names) permanently on chain.

**Defences in code:**
1. **Hard cap:** `MAX_DISPUTE_EVIDENCE = 16` enforced in both `add_evidence`
   and `flag_dispute` (`Error::EvidenceCapReached`), cumulative across the
   commitment's lifetime so expiring and re-flagging cannot bypass the cap.
2. **Party gate:** Strangers (and even the arbiter) are rejected with
   `Error::NotAParty` before storage is touched.
3. **Fixed 32-byte digests only (`BytesN<32>`):** The contract accepts only
   fixed-size hashes (matching [`hash-type-consistency.md`](./hash-type-consistency.md));
   raw documents live off-chain so PII can be erased per NDPA s.34 without
   modifying the ledger.

**Verdict: Defended.**

---

### 2.8 Fund commingling between escrow, arbiter fees, and arbiter bond

**Attack:** Arbitration fees or the arbiter's bond sit in the same contract
token account as the deal's escrow balance. If a split settlement or sweep
reads `token.balance(contract)` naively, it could distribute the arbiter's
bond to buyer/cooperative or fold fees into `cooperative_bps`.

**Defences in code:**
1. `ArbitrationState` tracks exact `buyer_fee_paid`, `cooperative_fee_paid`,
   and `bond_held` in `DataKey::Arbitration`.
2. `execute_split_settlement` computes
   `escrow_balance = (total_balance - arb.total_held()).max(0)` and applies
   `cooperative_bps` strictly to `escrow_balance`.
3. Every exit from `Disputed` (`resolve_dispute`, `resolve_dispute_split`,
   `arbiter_rule_split`, `expire_dispute_window`) zeroes `ArbitrationState`
   and disburses every arbitration stroop to its exact entitled recipient;
   `expire_dispute_window` refuses (`Error::ArbitrationActive`) while an
   accepted bond is still active.
4. Conservation across all combinations (ruling, no-show, early split,
   early unanimous resolution, unaccepted expiry) is test-pinned in
   `contracts/escrow/tests/arbitration.rs`.

**Verdict: Defended.**

---

## 3. Mechanism comparison: None vs. Single Arbiter vs. Panel

| Dimension | Option A: None (freeze + mutual split) | Option B: Single Arbiter (#446) | Option C: Multi-Arbiter Panel (`k`-of-`n`) |
| --- | --- | --- | --- |
| **On-chain deadlock breaker** | None (timeout restores pre-status; parties must agree to `resolve_dispute_split` or `cancel`) | Yes — binding `arbiter_rule_split` within `W_r` | Yes — threshold ruling via `k` votes |
| **Bribery threshold** | N/A (no third-party decider) | `N_future × F + R_ext` (requires institutional `R_ext >> E`) | `k × (N_future × F + R_ext)` (higher, needs commit-reveal to stop pivotal-vote bribery) |
| **Collusion risk** | Warehouse operator only (PRD §4.1, threat-model entry 28) | Adds arbiter Sybil/capture risk if parties don't vet `arbiter` | Lower if panel drawn from independent roster, still vulnerable to correlated industry capture |
| **No-show risk** | None | Defended economically via `B` + `forfeit_arbiter_bond` | Resilient to `< n - k + 1` no-shows, plus per-arbiter bonds |
| **Direct fee burden on deal** | `0` (gas only) | `F` (e.g. 0.5–2% of `T`), refunded if settled early | `n × F` (3–5× higher fee or diluted per-arbiter pay) |
| **Settlement latency** | Immediate on mutual consent; bounded by `W_d` | Up to `W_d + W_r` | Longer (panel formation, commit phase, reveal phase) |
| **Contract & UX complexity** | Minimal (already built: #443 + #445) | Moderate (already built: #446, opt-in) | Moderate on chain (built: #442, commit-reveal with timeout fallback; no fees, bonds or slashing), high off chain (multi-signer ops) |
| **PRD §4.5 custody separation** | Fully preserved (no third-party key) | Preserved **iff** HarvestLock does not hold the arbiter key | Preserved if independent pool; hard to staff credibly in v1 pilot |

---

## 4. Explicit recommendation for the pilot

### Recommendation: **None by default; opt-in Single Arbiter for high-value deals; defer Panels**

1. **Pilot default — Option A (None / no arbiter configured):**
   - Do **not** call `configure_arbitration` on standard pilot commitments.
   - Grade and quantity disputes remain with the warehouse operator's existing
     appeals process (PRD §4.1; [`dispute-scope.md`](./dispute-scope.md) §1).
   - When a genuine non-grade dispute arises (e.g., partial force majeure,
     logistics breakdown), any party calls `flag_dispute` with a `reason_code`
     and `evidence_hash`, both sides anchor supporting hashes via
     `add_evidence`, and buyer + cooperative close the deal cleanly via
     `resolve_dispute_split(cooperative_bps)` into `Status::SettledBySplit`
     with zero arbitration fee overhead and zero new trust assumptions.

2. **Opt-in for high-value or cross-border pilot deals — Option B (Single Arbiter):**
   - Enable `configure_arbitration` only when both buyer and cooperative
     explicitly want a binding on-chain deadlock breaker and mutually agree on
     an **external institutional arbiter** (e.g., a regional commodity
     exchange, agricultural chamber of commerce, or licensed trade arbitrator)
     whose off-chain reputation `R_ext` dwarfs the deal value `T`.
   - **Hard operational rules for Option B:**
     - **HarvestLock MUST NOT hold the arbiter key** (PRD §4.5 — holding a
       key that can redirect escrow funds compromises the non-custodial
       regulatory posture).
     - Set `bond_amount >= 2 × fee_amount` so no-show is strictly negative-EV
       and compensates both parties.
     - Set `ruling_window_secs` to 3–7 days (long enough for evidence review,
       short enough to bound capital lockup).
     - Record any `ArbiterBondForfeited` event in the off-chain arbiter
       registry and remove repeat no-show arbiters from future recommendations.

3. **Do not use Option C (Panels) for the pilot,** although #442 built it:
   - Recruiting 3–5 independent, KYB'd, funded, Soroban-signing agricultural
     arbiters per dispute is operationally infeasible in a v1 pilot, and
     multiplying `F` by `3–5×` would erase cooperative margins on typical
     pilot commitments.
   - **Trigger to revisit panels:** Re-evaluate `2`-of-`3` commit-reveal
     panels only after post-pilot commitments reach values where `E` approaches
     or exceeds a single institutional arbiter's credible `R_ext`, or where
     cross-jurisdictional buyers and cooperatives cannot agree on any single
     neutral institution.

---

## 5. Attack and verdict summary

| # | Attack / failure mode | Primary defence | Residual / condition | Verdict |
| --- | --- | --- | --- | --- |
| 1 | Frivolous dispute flagging & stalling | `MAX_DISPUTE_FLAGS = 3`; #199 delivery-deadline guard; evidence anchoring (#445) | Up to `3 × W_d` delay without a flagging bond | **Partially defended (bounded); residual accepted** |
| 2 | Party–arbiter collusion | Mutual `configure_arbitration` in `Draft`; `arbiter != buyer && != cooperative`; immutable; public evidence | Off-chain Sybil keypair controlled by one party | **Partially defended; Sybil risk accepted (mitigated by KYB vetting)** |
| 3 | Ex-post bribery of arbiter | None on-chain for single arbiter (bond `B` does not deter bribery) | Safe iff institutional `R_ext + N_future × F > E` | **Accepted risk (mitigated by institutional arbiter / pilot default = None)** |
| 4 | Arbiter no-show after acceptance | Bond `B` posted at `accept_arbitration`; permissionless `forfeit_arbiter_bond` splits `B` 50/50 and refunds `F` | One bounded `W_r` delay if arbiter vanishes | **Defended economically (`B >= 2 × F`)** |
| 5 | Asymmetric fee-funding refusal | Paid fees refunded on `expire_dispute_window`, `resolve_dispute`, and `resolve_dispute_split` | Split fees require both sides to fund before acceptance | **Fund safety defended; escalation deadlock accepted** |
| 6 | Early-settlement fee dodging | Operational: arbiter does not reveal draft ruling before submitting `arbiter_rule_split` | Parties who infer the ruling can settle early and reclaim `F` | **Accepted risk in v1** |
| 7 | Evidence flooding & on-chain PII | `MAX_DISPUTE_EVIDENCE = 16`; `NotAParty` gate; fixed `BytesN<32>` digests only | Off-chain evidence host availability | **Defended** |
| 8 | Escrow / fee / bond commingling | `ArbitrationState` segregation (`escrow = balance - arb_held`); `ArbitrationActive` expiry guard; test-pinned conservation | SEP-41 standard token assumption ([`threat-model.md`](./threat-model.md) entry 30) | **Defended** |
