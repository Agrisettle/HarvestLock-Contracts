# Glossary — HarvestLock escrow contract

A quick-reference translation of every `Status` and `Error` variant into
plain English. If a failed transaction gives you an error code, find it
below. If you want to know what state a commitment is in, find the status
word below. Source of truth is always `contracts/escrow/src/lib.rs`; this
file explains what the code means, not what it does.

---

## Status variants

| Variant | What it means |
|---|---|
| `Draft` | The commitment has been initialized but no money has been moved yet — the buyer has agreed to terms but not yet locked in. |
| `Locked` | The buyer's deposit (advance-tranche portion of the total) is held in escrow and the first advance tranche window has opened, or will open soon. |
| `Advance1Released` | The first advance tranche window is open; the cooperative can claim it, or the buyer can reclaim it once the window passes. |
| `CheckpointPassed` | The warehouse operator has attested a mid-season checkpoint, confirming the crop is on track; the second advance tranche window is now open. |
| `Advance2Released` | The second advance tranche window is open; same claim / reclaim mechanics as `Advance1Released`. |
| `ReadyForDelivery` | The cooperative has signaled it is ready to deliver; the buyer's remainder-payment window is now open and ticking. |
| `Delivered` | The warehouse operator has attested delivery and recorded a quantity and grade; the settlement path is now open. |
| `Settled` | Settlement has completed; all escrow funds have been distributed to the cooperative and/or refunded to the buyer. The commitment is finished. |
| `Cancelled` | Both the buyer and the cooperative agreed to unwind the deal; any escrowed funds were returned to the buyer. |
| `Defaulted` | The buyer failed to fund the remainder before its deadline, **or** failed to pay an FX shortfall before its deadline; escrowed funds were swept to the cooperative. |
| `Forfeited` | The cooperative never reached `Delivered` before the delivery deadline (or the agreed attestation window); escrowed funds were returned to the buyer. |
| `Disputed` | One of the three named parties froze the commitment; every other state-changing call is blocked until the freeze is lifted by unanimous consent or its deadline passes. |

---

## Error variants

| Code | Variant | What it means in plain English |
|---|---|---|
| 1 | `AlreadyInitialized` | `initialize` has already been called on this contract instance; it can only run once. |
| 2 | `NotInitialized` | `initialize` has not run yet; nothing else can happen until it does. |
| 3 | `InvalidState` | The commitment is not in the status this call requires — for example, calling `lock` when the status is already `Locked`. |
| 4 | `InvalidBps` | The advance-tranche percentages (`advance1_bps + advance2_bps`) add up to more than 100 %; a deposit cannot exceed the full contract value. |
| 5 | `ZeroAmount` | `total_amount` was zero or negative; a commitment must have a positive value. |
| 6 | `InvalidWindow` | One of the time-window parameters (`claim_window_secs`, `remainder_window_secs`, or `delivery_window_secs`) was zero; every window must be at least one second. |
| 7 | `NotYetOpened` | The advance tranche has not been opened yet (the corresponding `release_advance_*` call has not run). |
| 8 | `AlreadyClaimed` | The advance tranche was already claimed by the cooperative; it cannot be claimed again. |
| 9 | `AlreadyExpired` | The advance tranche was already returned to the buyer via `reclaim_advance_*`; it cannot be reclaimed again. |
| 10 | `ClaimWindowPassed` | The cooperative tried to claim an advance after its window closed; only the buyer can reclaim it now. |
| 11 | `ClaimWindowNotPassed` | The buyer tried to reclaim an advance before its window closed; the cooperative still has time to claim. |
| 12 | `TrancheUnresolved` | `settle` (or `resolve_fx_shortfall`) requires both advance tranches to be either claimed or reclaimed before it will run; at least one is still open. |
| 13 | `RemainderAlreadyFunded` | The buyer already funded the remainder; it cannot be funded twice. |
| 14 | `RemainderWindowPassed` | The buyer tried to fund the remainder after the deadline; `expire_remainder_window` is the only legal path from here. |
| 15 | `RemainderWindowNotPassed` | `expire_remainder_window` was called before the deadline; the buyer's payment window is still open. |
| 16 | `RemainderNotFunded` | `confirm_delivery` was called but the buyer has not funded the remainder yet; delivery cannot be confirmed while money is still owed. |
| 17 | `DeliveryDeadlineNotPassed` | `reclaim_on_nondelivery` was called before the delivery deadline; the cooperative still has time to deliver. |
| 18 | `InvalidQuantity` | `contracted_quantity` was zero at `initialize`; a contract must specify a positive quantity. |
| 19 | `InvalidGradeSchedule` | `grade_price_bps` was empty, or one of its entries exceeded 10,000 bps (100 %); a grade tier cannot be worth more than the full agreed unit price. |
| 20 | `InvalidGradeIndex` | `confirm_delivery`'s `grade_index` does not exist in `grade_price_bps`; check the grade schedule. |
| 21 | `AllocationAlreadySet` | `set_allocation` has already run once; the allocation ledger is immutable after it is recorded. |
| 22 | `InvalidAllocation` | The member list was empty, or the sum of all `share_bps` values exceeded 10,000 bps (100 %). |
| 23 | `AllocationNotSet` | `get_allocation` was called before `set_allocation` has ever run; the allocation ledger does not exist yet. |
| 24 | `InvalidOracleConfig` | `oracle_config.max_age_secs` was zero; a staleness bound of zero would reject every real oracle quote. Use `None` for a deal with no oracle. |
| 25 | `OracleNotConfigured` | The call requires a Reflector oracle, but `initialize` was given `oracle_config: None`; this commitment has no FX conversion path. |
| 26 | `OraclePriceUnavailable` | The configured Reflector oracle has no quote for the requested asset; check that the oracle instance supports the asset symbol in `oracle_config.price_asset`. |
| 27 | `OracleStale` | The most recent oracle quote is older than `oracle_config.max_age_secs` allows; wait for Reflector to publish a fresh quote and retry. |
| 28 | `FxAlreadyResolved` | `resolve_fx_shortfall` has already run once; re-resolving at a different rate is not allowed. |
| 29 | `FxNotResolved` | `fund_fx_shortfall`, `expire_fx_shortfall_window`, or `settle` was called before `resolve_fx_shortfall` has run on an oracle-configured commitment. |
| 30 | `FxShortfallUnfunded` | `settle` was called but the FX shortfall computed by `resolve_fx_shortfall` has not been paid in yet. |
| 31 | `NoFxShortfall` | `fund_fx_shortfall` or `expire_fx_shortfall_window` was called, but `resolve_fx_shortfall` found no shortfall — the escrowed amount already covered the obligation; `settle` can run directly. |
| 32 | `FxShortfallAlreadyFunded` | The buyer already paid the FX shortfall; it cannot be funded again. |
| 33 | `FxShortfallWindowPassed` | `fund_fx_shortfall` was called after the deadline; `expire_fx_shortfall_window` is the only legal path from here. |
| 34 | `FxShortfallWindowNotPassed` | `expire_fx_shortfall_window` was called before the deadline; the buyer's payment window is still open. |
| 35 | `NotAParty` | `flag_dispute` was called with a `flagger` address that is not the buyer, cooperative, or warehouse operator; only a named party can flag a dispute. |
| 36 | `DisputeWindowNotPassed` | `expire_dispute_window` was called before the dispute deadline; the freeze is still in effect. |
| 37 | `GradeScheduleTooLong` | `grade_price_bps` had more than `MAX_GRADE_ENTRIES` (16) entries; that is longer than any realistic grading schedule. |
| 38 | `AllocationTooLarge` | `set_allocation`'s member list had more than `MAX_ALLOCATION_MEMBERS` (200) entries; that exceeds the PRD's cooperative scale. |
| 39 | `AmountTooLarge` | `total_amount` exceeded `MAX_TOTAL_AMOUNT` (`i128::MAX / 10_000`); at that scale the internal basis-point arithmetic would overflow. |
| 40 | `OraclePriceInvalid` | The oracle returned a zero or negative price; a non-positive exchange rate cannot produce a valid settlement amount. |
| 41 | `DeliveryGraceWindowNotPassed` | `expire_delivery_window` was called before the grace period (`delivery_deadline + remainder_window_secs`) has strictly passed. |
| 42 | `DisputeCapReached` | The commitment has already accumulated `MAX_DISPUTE_FLAGS` (3) lapsed dispute windows; `flag_dispute` will not start another. |
| 43 | `DeliveryDeadlinePassed` | `confirm_delivery` was called after the delivery deadline; `reclaim_on_nondelivery` is the only legal path from here. |
| 44 | `OracleConversionOutOfRange` | The oracle conversion's numerator or decimal divisor cannot be represented as an `i128`; settlement refuses rather than trapping on an unusable oracle value. |
| 45 | `OracleTimestampInFuture` | The configured Reflector oracle returned a quote timestamp later than the current ledger timestamp; wait for a valid quote. |
| 46 | `OracleUnavailable` | The configured oracle contract could not answer at all — no contract at that address, a callee that panicked or trapped, or a reply that would not decode. Distinct from `OraclePriceUnavailable`, which means it answered and quotes no such asset. |
| 47 | `LockAfterDeliveryDeadline` | `lock` was called after `delivery_deadline` had strictly passed. The delivery window starts at `initialize`, so a late lock would hand the buyer an immediate `reclaim_on_nondelivery` against a cooperative that never had time to deliver. |
| 48 | `DeliveryDeadlineNotExtended` | `extend_delivery_deadline` was given a `new_deadline` less than or equal to the current `delivery_deadline`; deadlines may only move forward. |
| 49 | `ArbiterAlreadyConfigured` | `configure_arbiter` was called a second time; the arbiter and negotiation window are one-time and immutable once agreed by buyer and cooperative. |
| 50 | `ArbiterNotConfigured` | `escalate_dispute` or `arbiter_rule` was called on a commitment with no arbiter configured via `configure_arbiter`. |
| 51 | `NegotiationWindowNotPassed` | `escalate_dispute` or `arbiter_rule` was called at or before `escalation_deadline` (`now <= escalation_deadline`); the party negotiation window is still open and arbiter authority opens strictly after it. |
| 52 | `DisputeAlreadyEscalated` | `escalate_dispute` was called when the active dispute had already been marked escalated. |
| 53 | `GradeDisputeUseOperatorAppeals` | `flag_dispute_with_reason` was called with `DisputeReason::Grade`; grade disputes are handled exclusively through the warehouse operator's grading appeals process per [`dispute-scope.md`](./dispute-scope.md), never on-chain escrow arbitration. |
| 54 | `DisallowedDisputeOutcome` | `arbiter_rule` requested a `RulingOutcome` that is not in the allowed outcome set for the active dispute's `DisputeReason`. |
| 55 | `PredecessorNotSettled` | `initialize_rollover` (or factory `rollover`) was given a `previous_escrow` that is self-referential, uninitialized, unreachable, or not in terminal `Status::Settled`. |
| 56 | `RolloverPartyMismatch` | `initialize_rollover` (or factory `rollover`) was called with a `buyer` or `cooperative` address that does not match the settled predecessor commitment. |
| 88 | `TrancheCapReached` | `add_tranche` was called when the commitment already has `MAX_TRANCHES` tranches. |
| 89 | `InvalidTranche` | The tranche index passed to `claim_advance` or `reclaim_advance` does not exist. |
| 90 | `DepegAlreadyConfigured` | `configure_depeg_breaker` was called a second time. |
| 91 | `InvalidDepegConfig` | `configure_depeg_breaker` received invalid parameters. |
| 92 | `DepegNotConfigured` | `check_peg` was called on a commitment with no depeg breaker. |
| 93 | `PegHoldActive` | Settlement was attempted while a peg hold is open. |
| 94 | `DepegDetected` | The settlement token is off its peg and no hold is open yet; call `check_peg`. |
| 95 | `DeliveryNotAttested` | A `SettleAsAttested` ruling was requested for a dispute that was not flagged from `Delivered`, so there is no attestation to settle on. |
| 96 | `NotAPanelArbiter` | The caller-supplied `arbiter` is not on the configured panel. |
| 97 | `PanelCommitClosed` | `commit_panel_vote` was called after `commit_deadline`. |
| 98 | `PanelVoteAlreadyCast` | This arbiter already committed (or already revealed) its vote. |
| 99 | `PanelRevealNotOpen` | `reveal_panel_vote` was called at or before `commit_deadline`. |
| 100 | `PanelRevealClosed` | `reveal_panel_vote` was called after `reveal_deadline`; the vote does not count. |
| 101 | `PanelVoteNotCommitted` | `reveal_panel_vote` was called by an arbiter that never committed. |
| 102 | `PanelCommitmentMismatch` | The revealed vote and salt do not hash to the arbiter's commitment. |
| 103 | `PanelVotingOpen` | `tally_panel` was called while a vote can still be cast or revealed. |
| 104 | `PanelNoRuling` | No vote reached the threshold with a strict lead. The dispute ends by agreement or by timeout instead. |
| 105 | `PanelRulingPending` | `expire_dispute_window` was called although the panel reached a ruling; call `tally_panel`. |
| 106 | `OraclePricesDiverged` | Both configured oracle sources are usable but differ by more than `oracle_config.max_divergence_bps`; settlement waits until they agree. |
| 107 | `OracleHistoryTooThin` | The oracle's records cover less than half of `oracle_config.twap_window_secs`; wait for more rounds to be published. |
| 108 | `MemberRegistryAlreadySet` | `set_member_registry` was called when a registry is already configured; it is immutable (#391). |
| 109 | `MemberRegistryNotSet` | A member-uniqueness call on a commitment with no registry configured (#391). |
| 110 | `MemberAlreadyCommitted` | `set_allocation` was refused: the registry reports a member as already counted by another live commitment (#391). |
| 111 | `MemberReleaseNotTerminal` | `release_members` before the commitment reached a terminal status (#391). |
| 112 | `AllocationRootAlreadySet` | `set_allocation_root` called when a root is already committed; it is immutable (#388). |
| 113 | `AllocationRootNotSet` | A member claim, push or sweep on a commitment with no allocation root (#388). |
| 114 | `InvalidProof` | `claim_share`'s proof does not reconstruct the committed root (#388). |
| 115 | `MemberAlreadyClaimed` | This member has already been paid (#388). |
| 116 | `ClaimWindowClosed` | The member claim window has closed, or the pool was already swept (#388). |
| 117 | `ClaimWindowOpen` | `sweep_member_pool` while the claim window is still open (#388). |
| 118 | `InvalidCoopMargin` | `coop_margin_bps` is over 10,000, or non-zero in a rung other than `DirectByDefault` (#378). |
| 119 | `PayoutRungMismatch` | The call needs a different `payout_rung`: a root on a Rung 1 commitment, or a push or wallet binding outside Rung 3 (#378, #379). |
| 120 | `AllocationRootRequired` | `lock` in Rung 2 or 3 without an allocation root (#378). |
| 121 | `WalletRebindTooSoon` | The member's wallet was bound less than `wallet_rebind_cooldown_secs` ago (#379). |
| 122 | `InvalidMemberWallet` | The wallet to bind is this escrow contract or the cooperative itself (#379). |
| 123 | `PushBatchTooLarge` | `push_shares` was given more than `MAX_PUSH_SHARES` (20) entries (#378). |

---

## PayoutRung variants (#378)

| Variant | Rung | Settlement |
| --- | --- | --- |
| `Transparent` | 1 (default) | `settle` pays the cooperative one lump sum; it distributes off chain. |
| `MemberClaims` | 2 | `settle` holds the allocated share of the payment; members pull with `claim_share`. |
| `DirectByDefault` | 3 | The cooperative keeps its `coop_margin_bps`; members split the rest by share, pushed to bound wallets with `push_shares` or pulled. |
| 145 | `KybAttestationMissing` | `lock` or a buyer reassignment found no KYB attestation for the buyer at the configured `kyb_attestor` contract. |
| 146 | `KybAttestationExpired` | The buyer's KYB attestation at `kyb_attestor` has expired (`expiry <= now`); renew it off-chain and retry. |
| 147 | `EscrowTokenUnauthorized` | The escrow contract address is deauthorized on the settlement token's SAC (issuer freeze). Re-authorize it before any value-moving call. |
| 148 | `RecipientTokenUnauthorized` | A payout recipient is deauthorized on the settlement token's SAC. Re-authorize the recipient before retrying. |
| 149 | `DepegTopupUnfunded` | `settle` needs the buyer's depeg top-up funded before it can pay the cooperative's adjusted entitlement. |
| 150 | `NoDepegTopup` | `fund_depeg_topup` or `expire_depeg_topup_window` was called when no depeg top-up is open or owed. |
| 151 | `DepegTopupAlreadyFunded` | The depeg top-up was already funded. |
| 152 | `DepegTopupWindowPassed` | `fund_depeg_topup` was called after `depeg_topup_deadline`. |
| 153 | `DepegTopupWindowNotPassed` | `expire_depeg_topup_window` was called at or before `depeg_topup_deadline`. |
| 170 | `NoBreakClause` | `exercise_break` was called on a commitment initialized with `break_clause.enabled = false`. |
| 171 | `BreakCutoffPassed` | `exercise_break` was called after the commitment moved past the break clause's `cutoff_status`. |
| 172 | `InvalidBreakClause` | `initialize` was given a break clause with an out-of-range cutoff or penalty bps. |

---

## DisputeReason variants

| Variant | What it means | Allowed `RulingOutcome`s |
|---|---|---|
| `NonDelivery` | Alleged failure by the cooperative to deliver as contracted. | `Resume`, `CancelAndRefund`, `ForfeitToBuyer` |
| `Quantity` | Contested delivered quantity or shortfall outside standard attestation. | `Resume`, `SplitFunds` |
| `CounterpartyConduct` | Alleged bad-faith conduct or contract breach by a counterparty. | `Resume`, `CancelAndRefund`, `ForfeitToBuyer`, `DefaultToCooperative`, `SplitFunds` |
| `Payment` | Contested remainder, FX top-up, or settlement payment obligation. | `Resume`, `DefaultToCooperative`, `SplitFunds` |
| `Other` | General dispute reason (also the default recorded by `flag_dispute`). | `Resume`, `CancelAndRefund`, `SplitFunds` |
| `Grade` | Contested crop quality grade — rejected at flag time with `GradeDisputeUseOperatorAppeals` (use the warehouse operator's grading appeals process). | None |

---

## RulingOutcome variants

| Variant | What it means |
|---|---|
| `Resume` | Lifts the dispute freeze and restores `dispute_pre_status`; no tokens move. |
| `CancelAndRefund` | Transitions to `Cancelled` and refunds the current escrow balance to `buyer`. |
| `ForfeitToBuyer` | Transitions to `Forfeited` and refunds the current escrow balance to `buyer`. |
| `DefaultToCooperative` | Transitions to `Defaulted` and sweeps the current escrow balance to `cooperative`. |
| `SplitFunds` | Transitions to `Settled` and splits the current escrow balance between `cooperative` (`coop_bps / 10_000`) and `buyer` (the remainder). |
| `SettleAsAttested` | Transitions to `Settled` with exactly the payout `settle` computes from the recorded delivery attestation. Only for a dispute flagged from `Delivered`. |
