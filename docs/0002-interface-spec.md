# HarvestLock Escrow Contract — Machine-Readable Interface Specification

This document provides a machine-consumable specification of all public methods on the `EscrowContract` in the HarvestLock escrow contract (Soroban). The format is JSON with a human-readable markdown preface.

## How this document is kept accurate

The contract's own spec section (`contractspecv0` in the built WASM) is the source of truth for names, argument names and types, return types, events and errors. It is exported as [`docs/interface-spec.json`](./interface-spec.json), and the tables between the `GENERATED` markers below, plus the `args` and `returns` of each method block, are rewritten from it. CI (`build-wasm`) fails if any of that drifts from the WASM; regenerate with `bash .github/scripts/check_interface_spec_generated.sh --update`. Per-method `errors`, `state_transition`, `auth_requirement` and the prose cannot be read off the WASM and stay hand-written; CI still checks that every error listed exists in the `Error` enum and that every method has exactly one section.

## Specification Format

```json
{
  "contract": "HarvestLockEscrow",
  "version": "0.1.0",
  "methods": [
    { ... },  // one entry per public method
    ...
  ]
}
```

Each method entry has the following fields:

- **name** (string): The function name as it appears in the contract.
- **args** (array of objects): Each argument has a `name` and `type`. Types follow the Rust/Soroban type system as documented in the contract's `#[contracterror]` and type definitions.
- **returns** (string): The primary return type as a Rust type name (e.g., `Result<(), Error>`, `Status`, `Vec<AllocationMember>`).
- **errors** (array of strings): The `Error` variants that this method can return, listed by their constant name (e.g., `["InvalidState", "RemainderNotFunded"]`). Omitted if the method never returns an `Error` (only `Ok`).
- **state_transition** (object, optional): The from→to status transition this method enables, if applicable. Fields: `from` (Status), `to` (Status).
- **auth_requirement** (string, optional): Which party must authorize the call, or "permissionless" if no auth is required.

---

<!-- BEGIN GENERATED: interface tables (python .github/scripts/interface_spec.py update) -->

### Method index

| # | method | arguments | returns |
|---|---|---|---|
| 1 | `accept_arbitration` | `none` | `Result<(), Error>` |
| 2 | `add_evidence` | `caller: Address, evidence_hash: BytesN<32>` | `Result<(), Error>` |
| 3 | `add_tranche` | `bps: u32, claim_window_secs: u64` | `Result<u32, Error>` |
| 4 | `agree_fallback_rate` | `rate: i128, source_ref_hash: BytesN<32>` | `Result<(), Error>` |
| 5 | `amend_allocation` | `members: Vec<AllocationMember>, root: Option<BytesN<32>>` | `Result<u32, Error>` |
| 6 | `arbiter_rule` | `outcome: RulingOutcome, coop_bps: u32` | `Result<(), Error>` |
| 7 | `arbiter_rule_split` | `cooperative_bps: u32` | `Result<(), Error>` |
| 8 | `assign_receivable` | `lender: Address, amount_cap: i128` | `Result<(), Error>` |
| 9 | `available_actions` | `none` | `Vec<Action>` |
| 10 | `bind_member_wallet` | `member_hash: BytesN<32>, wallet: Address` | `Result<(), Error>` |
| 11 | `cancel` | `none` | `Result<(), Error>` |
| 12 | `cancel_with_unwind` | `unwind: UnwindTerms` | `Result<(), Error>` |
| 13 | `check_peg` | `none` | `Result<(), Error>` |
| 14 | `claim_advance` | `tranche: u32` | `Result<(), Error>` |
| 15 | `claim_advance_1` | `none` | `Result<(), Error>` |
| 16 | `claim_advance_2` | `none` | `Result<(), Error>` |
| 17 | `claim_all_open_tranches` | `none` | `Result<(), Error>` |
| 18 | `claim_share` | `member_hash: BytesN<32>, share_bps: u32, wallet: Address, proof: Vec<BytesN<32>>` | `Result<i128, Error>` |
| 19 | `commit_panel_vote` | `arbiter: Address, commitment: BytesN<32>` | `Result<(), Error>` |
| 20 | `configure_arbiter` | `config: EscalationConfig` | `Result<(), Error>` |
| 21 | `configure_arbiter_panel` | `config: PanelConfig` | `Result<(), Error>` |
| 22 | `configure_arbitration` | `config: ArbiterConfig` | `Result<(), Error>` |
| 23 | `configure_depeg_breaker` | `config: DepegConfig` | `Result<(), Error>` |
| 24 | `configure_yield` | `config: YieldConfig` | `Result<(), Error>` |
| 25 | `confirm_delivery` | `delivered_quantity: u32, grade_index: u32` | `Result<(), Error>` |
| 26 | `consent_multi_commitment` | `member_hash: BytesN<32>, other: Address` | `Result<(), Error>` |
| 27 | `escalate_dispute` | `none` | `Result<(), Error>` |
| 28 | `expire_delivery_window` | `none` | `Result<(), Error>` |
| 29 | `expire_delivery_with_bounty` | `caller: Address` | `Result<(), Error>` |
| 30 | `expire_dispute_window` | `none` | `Result<(), Error>` |
| 31 | `expire_draft` | `none` | `Result<(), Error>` |
| 32 | `expire_floor_topup_window` | `caller: Option<Address>` | `Result<(), Error>` |
| 33 | `expire_fx_shortfall_window` | `none` | `Result<(), Error>` |
| 34 | `expire_fx_shortfall_with_bounty` | `caller: Address` | `Result<(), Error>` |
| 35 | `expire_remainder_window` | `none` | `Result<(), Error>` |
| 36 | `expire_remainder_with_bounty` | `caller: Address` | `Result<(), Error>` |
| 37 | `extend_delivery_deadline` | `new_deadline: u64` | `Result<(), Error>` |
| 38 | `flag_dispute` | `flagger: Address, reason_code: Option<u32>, evidence_hash: Option<BytesN<32>>` | `Result<(), Error>` |
| 39 | `flag_dispute_with_reason` | `flagger: Address, reason: DisputeReason` | `Result<(), Error>` |
| 40 | `forfeit_arbiter_bond` | `none` | `Result<(), Error>` |
| 41 | `fund_arbiter_fee` | `payer: Address` | `Result<(), Error>` |
| 42 | `fund_floor_topup` | `none` | `Result<(), Error>` |
| 43 | `fund_fx_shortfall` | `none` | `Result<(), Error>` |
| 44 | `fund_remainder` | `none` | `Result<(), Error>` |
| 45 | `get_allocation` | `none` | `Result<Vec<AllocationMember>, Error>` |
| 46 | `get_allocation_root` | `none` | `Result<Option<AllocationCommitment>, Error>` |
| 47 | `get_allocation_version` | `none` | `Result<u32, Error>` |
| 48 | `get_arbiter_config` | `none` | `Result<Option<ArbiterConfig>, Error>` |
| 49 | `get_arbitration_state` | `none` | `Result<ArbitrationState, Error>` |
| 50 | `get_commitment` | `none` | `Result<Commitment, Error>` |
| 51 | `get_commitment_view` | `none` | `Result<CommitmentView, Error>` |
| 52 | `get_cooperative` | `none` | `Result<Address, Error>` |
| 53 | `get_cover` | `none` | `Option<Address>` |
| 54 | `get_departed_members` | `none` | `Result<Vec<DepartedMember>, Error>` |
| 55 | `get_depeg_config` | `none` | `Result<Option<DepegConfig>, Error>` |
| 56 | `get_dispute_context` | `none` | `Result<Option<DisputeContext>, Error>` |
| 57 | `get_dispute_evidence` | `none` | `Result<Vec<DisputeEvidence>, Error>` |
| 58 | `get_escalation_config` | `none` | `Result<Option<EscalationConfig>, Error>` |
| 59 | `get_fx_health` | `none` | `Result<FxHealth, Error>` |
| 60 | `get_member_entitlement` | `member_hash: BytesN<32>` | `Result<MemberEntitlement, Error>` |
| 61 | `get_member_pool` | `none` | `Result<Option<MemberPool>, Error>` |
| 62 | `get_member_registry` | `none` | `Result<Option<Address>, Error>` |
| 63 | `get_member_wallet` | `member_hash: BytesN<32>` | `Option<MemberWallet>` |
| 64 | `get_metadata` | `none` | `Result<CommitmentMeta, Error>` |
| 65 | `get_oracle_config` | `none` | `Result<Option<OracleConfig>, Error>` |
| 66 | `get_panel_config` | `none` | `Result<Option<PanelConfig>, Error>` |
| 67 | `get_panel_state` | `none` | `Result<Option<PanelState>, Error>` |
| 68 | `get_peg_hold` | `none` | `Result<Option<PegHold>, Error>` |
| 69 | `get_previous_escrow` | `none` | `Result<Option<Address>, Error>` |
| 70 | `get_price_index_base` | `none` | `Result<Option<i128>, Error>` |
| 71 | `get_price_index_config` | `none` | `Result<Option<PriceIndexConfig>, Error>` |
| 72 | `get_receipt_registry` | `none` | `Result<Option<Address>, Error>` |
| 73 | `get_receivable` | `none` | `Result<Option<ReceivableAssignment>, Error>` |
| 74 | `get_receivable_view` | `none` | `Result<Receivable, Error>` |
| 75 | `get_status` | `none` | `Result<Status, Error>` |
| 76 | `get_token_authorization` | `none` | `Result<TokenAuthorization, Error>` |
| 77 | `get_unwind_terms` | `none` | `Result<Option<UnwindTerms>, Error>` |
| 78 | `get_warehouse_operator` | `none` | `Result<Address, Error>` |
| 79 | `get_yield_config` | `none` | `Result<Option<YieldConfig>, Error>` |
| 80 | `get_yield_state` | `none` | `Result<YieldState, Error>` |
| 81 | `has_claimed` | `member_hash: BytesN<32>` | `bool` |
| 82 | `initialize` | `buyer: Address, cooperative: Address, warehouse_operator: Address, token: Address, terms: CommitmentTerms, meta: CommitmentMeta, oracle_config: Option<OracleConfig>, price_index_config: Option<PriceIndexConfig>` | `Result<(), Error>` |
| 83 | `initialize_managed` | `buyer: Address, cooperative: Address, warehouse_operator: Address, token: Address, terms: CommitmentTerms, meta: CommitmentMeta, oracle_config: Option<OracleConfig>, price_index_config: Option<PriceIndexConfig>, accounting_factory: Address` | `Result<(), Error>` |
| 84 | `initialize_rollover` | `previous_escrow: Address, buyer: Address, cooperative: Address, warehouse_operator: Address, token: Address, terms: CommitmentTerms, oracle_config: Option<OracleConfig>` | `Result<(), Error>` |
| 85 | `initialize_rollover_managed` | `previous_escrow: Address, buyer: Address, cooperative: Address, warehouse_operator: Address, token: Address, terms: CommitmentTerms, oracle_config: Option<OracleConfig>, accounting_factory: Address` | `Result<(), Error>` |
| 86 | `is_buyer_approved` | `candidate: Address` | `bool` |
| 87 | `lock` | `none` | `Result<(), Error>` |
| 88 | `mark_checkpoint` | `none` | `Result<(), Error>` |
| 89 | `mark_member_departed` | `member_hash: BytesN<32>, estate_wallet: Option<Address>, consent: Option<MemberConsent>` | `Result<(), Error>` |
| 90 | `oracle_rate` | `none` | `Result<OracleRate, Error>` |
| 91 | `push_shares` | `entries: Vec<MemberShare>` | `Result<u32, Error>` |
| 92 | `quote_share` | `share_bps: u32` | `Result<i128, Error>` |
| 93 | `ready_for_delivery` | `none` | `Result<(), Error>` |
| 94 | `reassign_buyer` | `new_buyer: Address` | `Result<(), Error>` |
| 95 | `reassign_operator` | `new_operator: Address` | `Result<(), Error>` |
| 96 | `reclaim_advance` | `tranche: u32` | `Result<(), Error>` |
| 97 | `reclaim_advance_1` | `none` | `Result<(), Error>` |
| 98 | `reclaim_advance_2` | `none` | `Result<(), Error>` |
| 99 | `reclaim_on_nondelivery` | `none` | `Result<(), Error>` |
| 100 | `refresh_fx_quote_status` | `none` | `Result<(), Error>` |
| 101 | `release_advance_1` | `none` | `Result<(), Error>` |
| 102 | `release_advance_2` | `none` | `Result<(), Error>` |
| 103 | `release_members` | `offset: u32, limit: u32` | `Result<u32, Error>` |
| 104 | `replace_oracle_config` | `new_config: OracleConfig` | `Result<(), Error>` |
| 105 | `resolve_dispute` | `none` | `Result<(), Error>` |
| 106 | `resolve_dispute_split` | `cooperative_bps: u32` | `Result<(), Error>` |
| 107 | `resolve_fx_shortfall` | `none` | `Result<(), Error>` |
| 108 | `retry_withdrawal` | `none` | `Result<(), Error>` |
| 109 | `reveal_panel_vote` | `arbiter: Address, vote: PanelVote, salt: BytesN<32>` | `Result<(), Error>` |
| 110 | `revoke_receivable` | `none` | `Result<(), Error>` |
| 111 | `set_allocation` | `members: Vec<AllocationMember>` | `Result<(), Error>` |
| 112 | `set_allocation_root` | `root: BytesN<32>` | `Result<(), Error>` |
| 113 | `set_buyer_approval` | `candidate: Address, approved: bool` | `Result<(), Error>` |
| 114 | `set_cover` | `cover: Option<Address>` | `Result<(), Error>` |
| 115 | `set_member_registry` | `registry: Address` | `Result<(), Error>` |
| 116 | `set_receipt_registry` | `registry: Address` | `Result<(), Error>` |
| 117 | `settle` | `none` | `Result<(), Error>` |
| 118 | `settle_with_options` | `payout_asset: Option<Address>, max_slippage_bps: Option<u32>` | `Result<(), Error>` |
| 119 | `sweep_member_pool` | `none` | `Result<i128, Error>` |
| 120 | `sweep_unclaimed_member_shares` | `limit: u32` | `Result<i128, Error>` |
| 121 | `tally_panel` | `none` | `Result<(), Error>` |
| 122 | `transfer_buyer` | `new_buyer: Address` | `Result<(), Error>` |

### Events

| event | topics | fields (location) | data format |
|---|---|---|---|
| `AllocationAmended` | `allocation_amended` | `version: u32 (topic), member_count: u32 (data), total_share_bps: u32 (data), root: Option<BytesN<32>> (data)` | map |
| `AllocationRecorded` | `allocation_recorded` | `member_count: u32 (data), total_share_bps: u32 (data)` | map |
| `AllocationRemainder` | `allocation_remainder` | `amount: i128 (data), recipient: Address (data)` | map |
| `AllocationRootSet` | `allocation_root_set` | `root: BytesN<32> (data), member_count: u32 (data), total_share_bps: u32 (data)` | map |
| `ArbiterAccepted` | `arbiter_accepted` | `arbiter: Address (topic), bond_amount: i128 (data), ruling_deadline: u64 (data)` | map |
| `ArbiterBondForfeited` | `arbiter_bond_forfeited` | `arbiter: Address (topic), buyer_bond: i128 (data), cooperative_bond: i128 (data), buyer_fee_refund: i128 (data), cooperative_fee_refund: i128 (data)` | map |
| `ArbiterConfigured` | `arbiter_configured` | `arbiter: Address (topic), fee_amount: i128 (data), buyer_fee_bps: u32 (data), bond_amount: i128 (data), ruling_window_secs: u64 (data)` | map |
| `ArbiterFeeFunded` | `arbiter_fee_funded` | `payer: Address (topic), amount: i128 (data), fully_funded: bool (data)` | map |
| `BuyerApprovalSet` | `buyer_approval_set` | `candidate: Address (topic), approved: bool (data)` | map |
| `BuyerReassigned` | `buyer_reassigned` | `previous: Address (topic), new_buyer: Address (topic)` | map |
| `CallerBountyPaid` | `caller_bounty_paid` | `reason: Symbol (topic), caller: Address (data), amount: i128 (data)` | map |
| `CancelledWithUnwind` | `cancelled_with_unwind` | `unwind: UnwindTerms (data), claimed_advances: i128 (data), returned_escrow: i128 (data)` | map |
| `CommitmentCreated` | `commitment_created` | `meta: CommitmentMeta (data)` | map |
| `CoverSet` | `cover_set` | `cover: Option<Address> (data)` | map |
| `DeliveryConfirmed` | `delivery_confirmed` | `grade_index: u32 (topic), delivered_quantity: u32 (data), settlement_bps: u32 (data)` | map |
| `DepegBreakerConfigured` | `depeg_breaker_configured` | `oracle_contract: Address (data), peg_price: i128 (data), depeg_threshold_bps: u32 (data), max_hold_secs: u64 (data), buyer_loss_share_bps: u32 (data)` | map |
| `DepegLossAllocated` | `depeg_loss_allocated` | `price: i128 (data), unadjusted: i128 (data), adjusted: i128 (data)` | map |
| `DisputeEnded` | `dispute_ended` | `outcome: DisputeOutcome (topic), restored: Status (data)` | map |
| `DisputeEscalated` | `dispute_escalated` | `arbiter: Address (topic), reason: DisputeReason (topic), escalated_at: u64 (data)` | map |
| `DisputeFlagged` | `dispute_flagged` | `flagger: Address (topic), pre_status: Status (data), deadline: u64 (data), reason_code: Option<u32> (data)` | map |
| `DisputeRuled` | `dispute_ruled` | `arbiter: Address (topic), reason: DisputeReason (topic), outcome: RulingOutcome (data), target_status: Status (data), coop_amount: i128 (data), buyer_amount: i128 (data)` | map |
| `DisputeSplitSettled` | `dispute_split_settled` | `outcome: DisputeOutcome (topic), cooperative_bps: u32 (data), cooperative_amount: i128 (data), buyer_amount: i128 (data)` | map |
| `DraftExpired` | `draft_expired` | `draft_deadline: u64 (data), allocation_released: bool (data)` | map |
| `EscrowRolledOver` | `escrow_rolled_over` | `previous_escrow: Address (topic), new_escrow: Address (topic), buyer: Address (data), cooperative: Address (data)` | map |
| `EvidenceAdded` | `evidence_added` | `submitter: Address (topic), evidence_hash: BytesN<32> (data), index: u32 (data)` | map |
| `FallbackRateAgreed` | `fallback_rate_agreed` | `rate: i128 (data), source_ref_hash: BytesN<32> (topic), agreed_by: Address (topic), agreed_at: u64 (data)` | map |
| `FallbackRateUsed` | `fallback_rate_used` | `rate: i128 (data), to: Address (topic), amount: i128 (data)` | map |
| `FloorTopupFunded` | `floor_topup_funded` | `from: Address (data), amount: i128 (data)` | map |
| `FloorTopupRequired` | `floor_topup_required` | `amount: i128 (data), deadline: u64 (data)` | map |
| `FxQuoteStaleChanged` | `fx_quote_stale_changed` | `stale: bool (data)` | single |
| `FxResolved` | `fx_resolved` | `rate: i128 (data), raw_rate: i128 (data), rate_timestamp: u64 (data), fx_adjusted_total: i128 (data), shortfall: i128 (data), deadline: u64 (data)` | map |
| `FxShortfallFunded` | `fx_shortfall_funded` | `from: Address (data), amount: i128 (data)` | map |
| `MemberAdvanceFunded` | `member_advance_funded` | `tranche: u32 (topic), amount: i128 (data), pool_funded: i128 (data)` | map |
| `MemberDeparted` | `member_departed` | `member_hash: BytesN<32> (topic), share_bps: u32 (data), voluntary: bool (data), policy: DepartedMemberPolicy (data)` | map |
| `MemberPoolFundedEvent` | `member_pool_funded_event` | `amount: i128 (data), total_share_bps: u32 (data), claim_deadline: u64 (data)` | map |
| `MemberPoolSwept` | `member_pool_swept` | `amount: i128 (data), unclaimed_members: u32 (data)` | map |
| `MemberShareRedirected` | `member_share_redirected` | `member_hash: BytesN<32> (topic), recipient: Address (topic), amount: i128 (data), policy: DepartedMemberPolicy (data)` | map |
| `MemberShareSwept` | `member_share_swept` | `member_hash: BytesN<32> (topic), amount: i128 (data)` | map |
| `MemberWalletBound` | `member_wallet_bound` | `member_hash: BytesN<32> (topic), wallet: Address (data)` | map |
| `OracleConfigReplaced` | `oracle_config_replaced` | `new_oracle_contract: Address (data)` | map |
| `PanelRuled` | `panel_ruled` | `reason: DisputeReason (topic), outcome: RulingOutcome (data), votes: u32 (data), target_status: Status (data), coop_amount: i128 (data), buyer_amount: i128 (data)` | map |
| `PanelVoteCommitted` | `panel_vote_committed` | `arbiter: Address (topic), commitment: BytesN<32> (data)` | map |
| `PanelVoteRevealed` | `panel_vote_revealed` | `arbiter: Address (topic), outcome: RulingOutcome (data), coop_bps: u32 (data)` | map |
| `Payout` | `payout` | `reason: Symbol (topic), to: Address (data), amount: i128 (data)` | map |
| `PegHoldEntered` | `peg_hold_entered` | `price: i128 (data), expires_at: u64 (data)` | map |
| `PegHoldRecovered` | `peg_hold_recovered` | `price: i128 (data)` | single |
| `ReceivableAssigned` | `receivable_assigned` | `cooperative: Address (topic), lender: Address (topic), amount_cap: i128 (data)` | map |
| `ReceivableRevoked` | `receivable_revoked` | `cooperative: Address (topic), lender: Address (topic), paid: i128 (data)` | map |
| `RemainderFunded` | `remainder_funded` | `from: Address (data), amount: i128 (data)` | map |
| `ShareClaimed` | `share_claimed` | `member_hash: BytesN<32> (topic), wallet: Address (topic), amount: i128 (data), pool_remaining: i128 (data)` | map |
| `SharePushed` | `share_pushed` | `member_hash: BytesN<32> (topic), wallet: Address (topic), amount: i128 (data)` | map |
| `ShareToCooperative` | `share_to_cooperative` | `member_hash: BytesN<32> (topic), amount: i128 (data)` | map |
| `StatusChanged` | `status_changed` | `from: Status (topic), to: Status (topic)` | single |
| `SwapExecuted` | `swap_executed` | `to: Address (topic), amount_in: i128 (data), amount_out: i128 (data), payout_asset: Address (topic)` | map |
| `SwapFellBackToToken` | `swap_fell_back_to_token` | `coop_payment: i128 (data), reason: Symbol (topic)` | map |
| `TrancheAdded` | `tranche_added` | `tranche: u32 (topic), bps: u32 (data), amount: i128 (data), deadline: u64 (data)` | map |
| `TrancheClaimed` | `tranche_claimed` | `tranche: u32 (topic), to: Address (data), amount: i128 (data)` | map |
| `TrancheReclaimed` | `tranche_reclaimed` | `tranche: u32 (topic), to: Address (data), amount: i128 (data)` | map |
| `WithdrawalPending` | `withdrawal_pending` | `reason: Symbol (topic), to: Address (data), amount: i128 (data)` | map |
| `YieldConfigured` | `yield_configured` | `pool: Address (topic), max_utilisation_bps: u32 (data), recipient: YieldRecipient (data), loss_bearer: LossBearer (data)` | map |
| `YieldDistributed` | `yield_distributed` | `recipient: YieldRecipient (data), buyer_amount: i128 (data), cooperative_amount: i128 (data), total: i128 (data)` | map |
| `YieldLossRealized` | `yield_loss_realized` | `loss: i128 (data), bearer: LossBearer (data), unabsorbed: i128 (data)` | map |

### Errors

| code | name |
|---|---|
| 1 | `AlreadyInitialized` |
| 2 | `NotInitialized` |
| 3 | `InvalidState` |
| 4 | `InvalidBps` |
| 5 | `ZeroAmount` |
| 6 | `InvalidWindow` |
| 7 | `NotYetOpened` |
| 8 | `AlreadyClaimed` |
| 9 | `AlreadyExpired` |
| 10 | `ClaimWindowPassed` |
| 11 | `ClaimWindowNotPassed` |
| 12 | `TrancheUnresolved` |
| 13 | `RemainderAlreadyFunded` |
| 14 | `RemainderWindowPassed` |
| 15 | `RemainderWindowNotPassed` |
| 16 | `RemainderNotFunded` |
| 17 | `DeliveryDeadlineNotPassed` |
| 18 | `InvalidQuantity` |
| 19 | `InvalidGradeSchedule` |
| 20 | `InvalidGradeIndex` |
| 21 | `AllocationAlreadySet` |
| 22 | `InvalidAllocation` |
| 23 | `AllocationNotSet` |
| 24 | `InvalidOracleConfig` |
| 25 | `OracleNotConfigured` |
| 26 | `OraclePriceUnavailable` |
| 27 | `OracleStale` |
| 28 | `FxAlreadyResolved` |
| 29 | `FxNotResolved` |
| 30 | `FxShortfallUnfunded` |
| 31 | `NoFxShortfall` |
| 32 | `FxShortfallAlreadyFunded` |
| 33 | `FxShortfallWindowPassed` |
| 34 | `FxShortfallWindowNotPassed` |
| 35 | `NotAParty` |
| 36 | `DisputeWindowNotPassed` |
| 37 | `GradeScheduleTooLong` |
| 38 | `AllocationTooLarge` |
| 39 | `AmountTooLarge` |
| 40 | `OraclePriceInvalid` |
| 41 | `DeliveryGraceWindowNotPassed` |
| 42 | `DisputeCapReached` |
| 43 | `DeliveryDeadlinePassed` |
| 44 | `OracleConversionOutOfRange` |
| 45 | `OracleTimestampInFuture` |
| 46 | `OracleUnavailable` |
| 47 | `LockAfterDeliveryDeadline` |
| 48 | `DeliveryDeadlineNotExtended` |
| 49 | `EvidenceCapReached` |
| 50 | `ArbiterAlreadyConfigured` |
| 51 | `ArbiterNotConfigured` |
| 52 | `InvalidArbiterConfig` |
| 53 | `ArbiterFeeAlreadyFunded` |
| 54 | `ArbiterFeeNotFunded` |
| 55 | `ArbitrationAlreadyAccepted` |
| 56 | `ArbitrationNotAccepted` |
| 57 | `RulingWindowPassed` |
| 58 | `RulingWindowNotPassed` |
| 59 | `ArbitrationActive` |
| 60 | `YieldAlreadyConfigured` |
| 61 | `YieldNotConfigured` |
| 62 | `InvalidYieldConfig` |
| 63 | `NoPendingWithdrawal` |
| 64 | `ReceivableAlreadyAssigned` |
| 65 | `ReceivableNotAssigned` |
| 66 | `InvalidReceivable` |
| 67 | `InvalidPriceIndexConfig` |
| 68 | `NegotiationWindowNotPassed` |
| 69 | `DisputeAlreadyEscalated` |
| 70 | `GradeDisputeUseOperatorAppeals` |
| 71 | `DisallowedDisputeOutcome` |
| 72 | `PredecessorNotSettled` |
| 73 | `RolloverPartyMismatch` |
| 74 | `InvalidFloorPrice` |
| 75 | `FloorTopupUnfunded` |
| 76 | `NoFloorTopup` |
| 77 | `FloorTopupAlreadyFunded` |
| 78 | `FloorTopupWindowPassed` |
| 79 | `FloorTopupWindowNotPassed` |
| 80 | `InvalidUnwindTerms` |
| 81 | `InvalidCallerBounty` |
| 82 | `InvalidBountyRecipient` |
| 83 | `DraftExpiryNotSet` |
| 84 | `DraftNotExpired` |
| 85 | `DraftExpired` |
| 86 | `BuyerNotApproved` |
| 87 | `CoverNotActivated` |
| 88 | `TrancheCapReached` |
| 89 | `InvalidTranche` |
| 90 | `DepegAlreadyConfigured` |
| 91 | `InvalidDepegConfig` |
| 92 | `DepegNotConfigured` |
| 93 | `PegHoldActive` |
| 94 | `DepegDetected` |
| 95 | `DeliveryNotAttested` |
| 96 | `NotAPanelArbiter` |
| 97 | `PanelCommitClosed` |
| 98 | `PanelVoteAlreadyCast` |
| 99 | `PanelRevealNotOpen` |
| 100 | `PanelRevealClosed` |
| 101 | `PanelVoteNotCommitted` |
| 102 | `PanelCommitmentMismatch` |
| 103 | `PanelVotingOpen` |
| 104 | `PanelNoRuling` |
| 105 | `PanelRulingPending` |
| 106 | `OraclePricesDiverged` |
| 107 | `OracleHistoryTooThin` |
| 108 | `MemberRegistryAlreadySet` |
| 109 | `MemberRegistryNotSet` |
| 110 | `MemberAlreadyCommitted` |
| 111 | `MemberReleaseNotTerminal` |
| 112 | `AllocationRootAlreadySet` |
| 113 | `AllocationRootNotSet` |
| 114 | `InvalidProof` |
| 115 | `MemberAlreadyClaimed` |
| 116 | `ClaimWindowClosed` |
| 117 | `ClaimWindowOpen` |
| 118 | `InvalidCoopMargin` |
| 119 | `PayoutRungMismatch` |
| 120 | `AllocationRootRequired` |
| 121 | `WalletRebindTooSoon` |
| 122 | `InvalidMemberWallet` |
| 123 | `PushBatchTooLarge` |
| 124 | `FallbackGraceNotPassed` |
| 125 | `FreshOracleAvailable` |
| 126 | `FallbackRateAlreadySet` |
| 127 | `FallbackRateNotSet` |
| 128 | `InvalidSlippageBps` |
| 129 | `SwapSlippageBreached` |
| 130 | `SwapNotConfigured` |
| 131 | `RouterUnavailable` |
| 132 | `NothingToClaim` |
| 133 | `MemberNotInAllocation` |
| 134 | `AllocationTotalChanged` |
| 135 | `AllocationHasDepartures` |
| 136 | `MemberAlreadyDeparted` |
| 137 | `InvalidEstateWallet` |
| 138 | `MemberConsentUnverifiable` |
| 139 | `InvalidMemberClaimWindow` |
| 140 | `RedistributionFixed` |
| 141 | `AmendmentRootRequired` |
| 142 | `TooManyDepartedMembers` |
| 143 | `NothingToSweep` |
| 144 | `AmendmentAfterClaims` |
| 145 | `KybAttestationMissing` |
| 146 | `KybAttestationExpired` |
| 147 | `EscrowTokenUnauthorized` |
| 148 | `RecipientTokenUnauthorized` |
| 149 | `ReceiptRegistryAlreadySet` |
| 150 | `ReceiptRegistryBookingRequired` |
| 151 | `InvalidDeliveryEvidence` |
| 152 | `InvalidWithholding` |
| 153 | `DepegTopupUnfunded` |
| 154 | `NoDepegTopup` |
| 155 | `DepegTopupAlreadyFunded` |
| 156 | `DepegTopupWindowPassed` |
| 157 | `DepegTopupWindowNotPassed` |
| 158 | `GradeIndexOutOfBounds` |
| 159 | `ReassessmentWindowNotPassed` |
| 160 | `ExcessAlreadyFunded` |
| 161 | `ExcessWindowNotPassed` |
| 162 | `DeliveryRecordLimitExceeded` |
| 163 | `ContractedQuantityExceeded` |
| 164 | `UnsupportedSnapshotVersion` |
| 165 | `InvalidSnapshotStatus` |
| 166 | `InvalidSnapshotDeadline` |
| 167 | `InvalidSnapshotFlags` |
| 168 | `MigrationBalanceMismatch` |
| 169 | `InvalidMigrationTarget` |
| 170 | `NoBreakClause` |
| 171 | `BreakCutoffPassed` |
| 172 | `InvalidBreakClause` |

<!-- END GENERATED: interface tables -->

---

## Method Specifications

### 1. `initialize`

```json
{
  "name": "initialize",
  "args": [
    { "name": "buyer", "type": "Address" },
    { "name": "cooperative", "type": "Address" },
    { "name": "warehouse_operator", "type": "Address" },
    { "name": "token", "type": "Address" },
    { "name": "terms", "type": "CommitmentTerms" },
    { "name": "meta", "type": "CommitmentMeta" },
    { "name": "oracle_config", "type": "Option<OracleConfig>" },
    { "name": "price_index_config", "type": "Option<PriceIndexConfig>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["AlreadyInitialized", "ZeroAmount", "InvalidBps", "InvalidWindow", "InvalidQuantity", "InvalidGradeSchedule", "GradeScheduleTooLong", "InvalidFloorPrice", "InvalidCallerBounty", "InvalidOracleConfig", "InvalidPriceIndexConfig", "InvalidCoopMargin", "InvalidMemberClaimWindow"],
  "state_transition": { "from": "Draft", "to": "Locked" },
  "auth_requirement": "buyer"
}
```

*Creates the commitment in `Draft`. No funds move yet. Requires the buyer's auth. `meta` is the immutable `CommitmentMeta` (#456), exposed by `get_metadata` and `get_commitment_view` and published in `commitment_created`. `price_index_config` optionally enables an index-linked settlement adjustment within an agreed band (#455).*

`CommitmentTerms` is the one agreed-terms struct (#270), shared with
`get_commitment_view`'s `terms` field so generated clients, indexers and this
document all use the same field names:

| field | type | meaning |
|---|---|---|
| `total_amount` | `i128` | the deal's total value; `> 0` and `<= MAX_TOTAL_AMOUNT` |
| `advance1_bps` | `u32` | basis points of `total_amount` released at lock-in |
| `advance2_bps` | `u32` | basis points released at the mid-season checkpoint; `advance1_bps + advance2_bps <= 10_000` |
| `claim_window_secs` | `u64` | how long the cooperative has to claim an opened advance; `> 0` |
| `remainder_window_secs` | `u64` | how long the buyer has to fund the remainder (also the FX cure window and the dispute-freeze bound); `> 0` |
| `delivery_window_secs` | `u64` | how long after creation the cooperative has to reach `Delivered`; `> 0` |
| `contracted_quantity` | `u32` | contracted quantity in caller-defined units; `> 0` |
| `grade_price_bps` | `Vec<u32>` | grade -> price multiplier schedule; non-empty, at most `MAX_GRADE_ENTRIES` entries, every entry `<= 10_000` |
| `floor_price_per_unit` | `i128` | minimum guaranteed payout per delivered unit in settlement-token units regardless of grade (#451); `0` = disabled, must be in `0..=total_amount` |
| `caller_bounty_bps` | `u32` | caller bounty in basis points paid out of swept balances on permissionless terminal expiry calls (#453); `0` = disabled, capped at `MAX_CALLER_BOUNTY_BPS` (`100`) |
| `draft_expiry_secs` | `u64` | optional lifetime in seconds for an unlocked `Draft` commitment (#454); `0` = no expiry |
| `attestation_window_secs` | `u64` | optional bounded attestation window in seconds measured from `delivery_deadline` (#416); `confirm_delivery` is accepted through `delivery_deadline + attestation_window_secs`, after which it returns `DeliveryDeadlinePassed` and only the non-delivery path remains; `0` = disabled (historical boundary at `delivery_deadline`) |
| `depeg_loss_bearer` | `DepegLossBearer` | who absorbs the difference between the cooperative's face-value token payment and its reference-asset entitlement when a peg hold expires off-peg (#418): `Cooperative` (default), `Buyer`, or `Split(bps)` where `bps` is the buyer's share (`0..=10_000`) |

Before #270 these eight terms were positional arguments. Three adjacent
`u64` windows and two adjacent `u32` bps values meant a swap type-checked and
silently produced a different deal; named fields make that impossible, and
the generated bindings carry the names through. `initialize`'s `terms` is the
same type `get_commitment_view` returns, so a client can round-trip the
values it reads without renaming a single field.

### 2. `get_oracle_config`

```json
{
  "name": "get_oracle_config",
  "args": [],
  "returns": "Result<Option<OracleConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone.*

Choose the provider with `oracle_contract`. Set exactly one asset field.
The other field can be absent on input or encoded as void.

See [`fx.md`](./fx.md) for the full decision tree, worked NGN/USDC
examples, and the generated fault matrix.

| Reflector feed | `price_asset` | `stellar_asset` | Argument to `lastprice` |
| --- | --- | --- | --- |
| Fiat or CEX | Symbol, e.g. EUR | None | `Other(symbol)` |
| Stellar DEX | None | Token contract address | `Stellar(address)` |

The Protocol 30 decoder accepts the earlier four-field fiat map. Newly
encoded maps include both keys. Update Rust struct literals to wrap the
symbol in `Some` and set `stellar_asset: None` for fiat. Regenerate typed
clients before using the new interface. Older contracts still require
their original encoders. Choose a provider whose base matches the intended
settlement units. Selecting the feed does not convert between bases.

#### Second source (#419)

| Field | Meaning |
| --- | --- |
| `secondary_oracle` | Another SEP-40 contract quoting the same currency pair. Must differ from `oracle_contract`. |
| `max_divergence_bps` | `1..=10_000`. Required with `secondary_oracle`, refused without it. |
| `secondary_price_asset` / `secondary_stellar_asset` | At most one, only if the second source names the asset differently. With neither, the primary's asset is used. |

`max_age_secs` applies to both sources. Both must quote in the same base; the
contract cannot check that.

| Sources | Rate |
| --- | --- |
| Both usable, gap within `max_divergence_bps` of the lower price | Median of the two, i.e. their midpoint, with the older timestamp |
| Both usable, gap larger | `OraclePricesDiverged`; nothing resolves until they agree |
| One usable (the other stale, down, unquoted or returning nonsense) | The usable one, alone |
| Neither usable | `OracleStale` if either is stale, otherwise the primary's error |

In the third row no divergence check is possible, so the protection is only as
good as the surviving source. The alternative, refusing, would let either
oracle's outage block settlement.

Each price is rescaled from its own oracle's `decimals()` to 14 decimals before
comparison, so `oracle_rate`, `fx_recorded_price` and the `FxResolved` rate are
always at 14 decimals when `secondary_oracle` is set. The collar bounds
`fx_floor` and `fx_cap` must then be given at 14 decimals as well.

#### Time-weighted rate (#420)

Setting both `twap_records` (`2..=12`) and `twap_window_secs` (> 0) replaces
each source's `lastprice` with an average over `prices(asset, twap_records)`.
Each record's price is weighted by the time it was in force inside the window,
up to the next record and for at most `max_age_secs`. A gap in the history
therefore drops out instead of adding weight to the print before it.

- The newest record must be no older than `max_age_secs` (`OracleStale`).
- Less than half of `twap_window_secs` covered is `OracleHistoryTooThin`.
- A non-positive price, or records not ordered newest first, is
  `OraclePriceInvalid`.
- Choose them so that `(twap_records - 1) * oracle resolution` is about
  `twap_window_secs`. Terms that could never cover half the window
  (`twap_records * max_age_secs`) are refused as `InvalidOracleConfig`.

With both options set, each source is averaged first and the averages compared.
All six fields may be absent on input, which means single source and last price.

### 3. `replace_oracle_config`

```json
{
  "name": "replace_oracle_config",
  "args": [
    { "name": "new_config", "type": "OracleConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxAlreadyResolved", "OracleNotConfigured", "InvalidOracleConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Replaces a broken oracle configuration (#215), e.g. an unreachable oracle contract. Only legal in `Delivered` while `fx_resolved` is false, and only on a commitment that already has an oracle configured. The new config must specify exactly one asset, a positive quote age limit and a denomination in `1..=MAX_DENOMINATED_AMOUNT`. A change of provider, asset, second-source or TWAP terms clears the old delivery quote and staleness flag. Resolution then reads the new configuration. Changing only `max_age_secs` or `denominated_amount` preserves the recorded rate. Requires both the buyer's and the cooperative's auth. Emits `OracleConfigReplaced`.*

### 4. `oracle_rate`

```json
{
  "name": "oracle_rate",
  "args": [],
  "returns": "Result<OracleRate, Error>",
  "errors": ["OracleNotConfigured", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleStale", "OracleTimestampInFuture", "OracleConversionOutOfRange", "OraclePricesDiverged", "OracleHistoryTooThin"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Reads the current rate for this commitment's configured oracle asset, enforcing the staleness bound and rejecting quote timestamps later than the ledger timestamp. Pure read against Reflector's own stored history, not a state transition.*

### 5. `set_allocation`

```json
{
  "name": "set_allocation",
  "args": [
    { "name": "members", "type": "Vec<AllocationMember>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "AllocationAlreadySet", "InvalidAllocation", "AllocationTooLarge", "MemberAlreadyCommitted"],
  "state_transition": { "from": "Draft", "to": "Draft" },
  "auth_requirement": "cooperative"
}
```

*Cooperative-authored record of member farmers' entitlement shares — PRD's "member allocation ledger capture at lock-in." One-time and immutable once set. Requires cooperative auth.*

### 6. `get_allocation`

```json
{
  "name": "get_allocation",
  "args": [],
  "returns": "Result<Vec<AllocationMember>, Error>",
  "errors": ["AllocationNotSet"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone.*

### 7. `extend_delivery_deadline`

```json
{
  "name": "extend_delivery_deadline",
  "args": [
    { "name": "new_deadline", "type": "u64" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DeliveryDeadlinePassed", "DeliveryDeadlineNotExtended"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Moves `delivery_deadline` later by mutual consent while the deal is pre-delivery (`Locked` through `ReadyForDelivery`) and the current deadline has not passed. Monotonic: `new_deadline` must be strictly later than the current deadline, so time already promised to the cooperative can never be taken back. Requires both the buyer's and the cooperative's auth.*

### 8. `lock`

```json
{
  "name": "lock",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DraftExpired", "LockAfterDeliveryDeadline", "CoverNotActivated", "AllocationRootRequired", "KybAttestationMissing", "KybAttestationExpired", "EscrowTokenUnauthorized", "ReceiptRegistryBookingRequired"],
  "state_transition": { "from": "Draft", "to": "Locked" },
  "auth_requirement": "buyer"
}
```

*Draft → Locked. Pulls the buyer's deposit into the contract — `advance1_bps + advance2_bps` of `total_amount`, not the full amount. No prior SEP-41 `approve()` needed.*

*Refused once `delivery_deadline` has strictly passed (#277): the delivery window counts from `initialize`, not from `lock`, so a late lock would otherwise hand the buyer an immediate `reclaim_on_nondelivery`. The deadline second itself is still in time.*

### 9. `release_advance_1`

```json
{
  "name": "release_advance_1",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Locked", "to": "Advance1Released" },
  "auth_requirement": "permissionless"
}
```

*Locked → Advance1Released. Opens tranche 1's claim window — does not move funds. Deliberately not auth-gated.*

### 10. `claim_advance_1`

```json
{
  "name": "claim_advance_1",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative claims tranche 1, if within the window. Boundary (#111): "within" is inclusive of the deadline instant.*

### 11. `reclaim_advance_1`

```json
{
  "name": "reclaim_advance_1",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer reclaims tranche 1, if the window has passed unclaimed. Boundary (#111): the exact complement of `claim_advance_1`.*

### 12. `mark_checkpoint`

```json
{
  "name": "mark_checkpoint",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Advance1Released", "to": "CheckpointPassed" },
  "auth_requirement": "warehouse_operator"
}
```

*Advance1Released → CheckpointPassed. Requires the warehouse operator's attestation.*

### 13. `release_advance_2`

```json
{
  "name": "release_advance_2",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "CheckpointPassed", "to": "Advance2Released" },
  "auth_requirement": "permissionless"
}
```

*CheckpointPassed → Advance2Released. Same mechanics as `release_advance_1`, for tranche 2.*

### 14. `claim_advance_2`

```json
{
  "name": "claim_advance_2",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative claims tranche 2, if within the window. Same inclusive deadline boundary as `claim_advance_1`.*

### 15. `reclaim_advance_2`

```json
{
  "name": "reclaim_advance_2",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer reclaims tranche 2, if the window has passed unclaimed. Same exclusive deadline boundary as `reclaim_advance_1`.*

### 16. `ready_for_delivery`

```json
{
  "name": "ready_for_delivery",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Advance2Released", "to": "ReadyForDelivery" },
  "auth_requirement": "cooperative"
}
```

*Advance2Released → ReadyForDelivery. The cooperative signaling "setting out for delivery" — opens the remainder-payment window. Auth-gated. When the advance split sums to exactly 10 000 bps the deposit already covers `total_amount`, so the remainder is zero and this call marks it funded itself (#275), instead of requiring a `fund_remainder` call that would transfer nothing.*

### 17. `fund_remainder`

```json
{
  "name": "fund_remainder",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderAlreadyFunded", "RemainderWindowPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer escrows `total_amount - deposit` — the second half of two-phase funding. Must happen within the window `ready_for_delivery` opened. A zero remainder (advance bps summing to 10 000) is already funded by `ready_for_delivery`, so this refuses with `RemainderAlreadyFunded` rather than transferring zero tokens (#275).*

### 18. `expire_remainder_window`

```json
{
  "name": "expire_remainder_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderAlreadyFunded", "RemainderWindowNotPassed"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Buyer-default path: `remainder_deadline` has strictly passed with the remainder never funded. Sweeps whatever's currently escrowed to the cooperative and sets `Defaulted`. Permissionless.*

### 19. `reclaim_on_nondelivery`

```json
{
  "name": "reclaim_on_nondelivery",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DeliveryDeadlineNotPassed"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Forfeited" },
  "auth_requirement": "buyer"
}
```

*Seller-non-delivery path: `delivery_deadline` has strictly passed without `confirm_delivery` ever having run. Returns whatever's currently escrowed to the buyer and sets `Forfeited`. Buyer-gated.*

### 20. `expire_delivery_window`

```json
{
  "name": "expire_delivery_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DeliveryGraceWindowNotPassed"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Forfeited" },
  "auth_requirement": "permissionless"
}
```

*Permissionless fallback for `reclaim_on_nondelivery` when the buyer's key is lost: once `delivery_deadline + remainder_window_secs` (the grace period) has strictly passed, anyone can return whatever's escrowed to the buyer and set `Forfeited`. Without it, a lost buyer key would lock the funds forever.*

### 21. `confirm_delivery`

```json
{
  "name": "confirm_delivery",
  "args": [
    { "name": "delivered_quantity", "type": "u32" },
    { "name": "grade_index", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderNotFunded", "InvalidGradeIndex"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Delivered" },
  "auth_requirement": "warehouse_operator"
}
```

*ReadyForDelivery → Delivered. Warehouse-operator-attested delivery confirmation. Applies the PRD §7 shortfall/grade adjustment schedule. Accepted only while `now <= delivery_deadline + attestation_window_secs` (`0` = `delivery_deadline` itself, #416); strictly after the cutoff it returns `DeliveryDeadlinePassed` and only the non-delivery path remains.*

### 22. `settle`

```json
{
  "name": "settle",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "TrancheUnresolved", "FxNotResolved", "FxShortfallUnfunded", "FloorTopupUnfunded", "DepegTopupUnfunded", "PegHoldActive", "DepegDetected", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleTimestampInFuture", "OracleStale"],
  "state_transition": { "from": "Delivered", "to": "Settled" },
  "auth_requirement": "permissionless"
}
```

*Delivered → Settled. Splits the contract's remaining token balance between the cooperative and a shortfall refund to the buyer. Requires both advance tranches already resolved (claimed or expired). Oracle-configured commitments additionally require `resolve_fx_shortfall` to have run and any found shortfall to be funded. With a depeg circuit breaker agreed (#417), `settle` also reads the settlement token's price: off-peg with no hold yet returns `DepegDetected` (call `check_peg`), an unreadable feed returns the oracle error, an open hold returns `PegHoldActive`, and once the hold has run out with the token still off-peg the cooperative's entitlement is recomputed in the reference asset and settled with the agreed `depeg_loss_bearer` absorbing the difference (#418, emitting `DepegLossAllocated`). If the buyer's share exceeds the escrow balance, `settle` returns `DepegTopupUnfunded` until the buyer funds the window opened by `check_peg`/`fund_depeg_topup`.*

### 23. `resolve_fx_shortfall`

```json
{
  "name": "resolve_fx_shortfall",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "TrancheUnresolved", "FxAlreadyResolved", "OracleNotConfigured", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleStale", "OracleTimestampInFuture", "OracleConversionOutOfRange", "OraclePricesDiverged", "OracleHistoryTooThin"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*PRD §4.2 option (b): reads a fresh oracle rate, reprices `oracle_config.denominated_amount` (adjusted by `settlement_bps`) into the settlement token, and compares that against what's actually escrowed. Computes `fx_shortfall_amount` for `fund_fx_shortfall` to collect. One-time — re-resolving later is not allowed.*

The branch-by-branch walkthrough and worked numbers are in
[`fx.md`](./fx.md).

### 24. `refresh_fx_quote_status`

```json
{
  "name": "refresh_fx_quote_status",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxAlreadyResolved", "OracleNotConfigured", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleTimestampInFuture"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Stale-quote probe (#1). Runs the same oracle read `resolve_fx_shortfall` would and records the result in `Commitment::fx_quote_stale`: `true` when the quote is too old, two sources diverge (#419) or a TWAP window is too thinly covered (#420) (`OracleStale` is recorded, not returned), `false` when it is fresh. Emits `FxQuoteStaleChanged` only when the flag changes. Other oracle failures are returned as errors so callers can see why settlement is stuck.*

*Informational only: no guard reads the flag, and `resolve_fx_shortfall` still checks staleness itself. Only legal in `Delivered` on an oracle-configured commitment whose FX step hasn't been resolved yet. Permissionless: it moves no funds, grants nothing and takes no outcome parameter.*

### 25. `fund_fx_shortfall`

```json
{
  "name": "fund_fx_shortfall",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxNotResolved", "NoFxShortfall", "FxShortfallAlreadyFunded", "FxShortfallWindowPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer pays in the shortfall `resolve_fx_shortfall` computed. Buyer-gated, matching `fund_remainder`'s own reasoning. Deadline-inclusive, exactly like `fund_remainder`.*

### 26. `expire_fx_shortfall_window`

```json
{
  "name": "expire_fx_shortfall_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxNotResolved", "NoFxShortfall", "FxShortfallAlreadyFunded", "FxShortfallWindowNotPassed"],
  "state_transition": { "from": "Delivered", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*FX-shortfall buyer-default path: `fx_shortfall_deadline` has strictly passed with the top-up never funded. Sweeps whatever's currently escrowed to the cooperative and sets `Status::Defaulted` — the same status `expire_remainder_window`'s buyer-default already uses, by explicit product decision.*

### 27. `cancel`

```json
{
  "name": "cancel",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Draft|Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Cancelled" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Mutual cancellation — PRD §7: "Defined unwind: advance settled per agreed schedule, remaining escrow returned, no penalty, logged." Allowed from any pre-delivery state. Requires both buyer's and cooperative's auth in the same call.*

### 28. `reassign_buyer`

```json
{
  "name": "reassign_buyer",
  "args": [
    { "name": "new_buyer", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": null,
  "auth_requirement": "buyer_cooperative_and_new_buyer"
}
```

*Buyer-position assignability (PRD §4.8): transfers `buyer` to `new_buyer`. Requires three signatures: current buyer, cooperative, and new buyer.*

### 29. `reassign_operator`

```json
{
  "name": "reassign_operator",
  "args": [
    { "name": "new_operator", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": null,
  "auth_requirement": "buyer_cooperative_and_new_operator"
}
```

*Replaces `warehouse_operator` with `new_operator` before delivery. Requires three signatures: buyer, cooperative, and the new operator.*

### 30. `flag_dispute`

```json
{
  "name": "flag_dispute",
  "args": [
    { "name": "flagger", "type": "Address" },
    { "name": "reason_code", "type": "Option<u32>" },
    { "name": "evidence_hash", "type": "Option<BytesN<32>>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotAParty", "DisputeCapReached", "EvidenceCapReached"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery|Delivered", "to": "Disputed" },
  "auth_requirement": "flagger"
}
```

*Dispute flagging (PRD's must-have "dispute flagging with defined escalation"). Any one of the three named parties can freeze the commitment by moving it to `Status::Disputed`, optionally recording an application-defined `reason_code` and anchoring an initial 32-byte `evidence_hash` (#445).*

### 31. `add_evidence`

```json
{
  "name": "add_evidence",
  "args": [
    { "name": "caller", "type": "Address" },
    { "name": "evidence_hash", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotAParty", "EvidenceCapReached"],
  "state_transition": null,
  "auth_requirement": "caller"
}
```

*Anchors an additional 32-byte dispute evidence digest on chain while `Disputed` (#445). Callable by any named party (`buyer`, `cooperative`, or `warehouse_operator`), capped at `MAX_DISPUTE_EVIDENCE` digests per commitment. Emits `EvidenceAdded`.*

### 32. `get_dispute_evidence`

```json
{
  "name": "get_dispute_evidence",
  "args": [],
  "returns": "Result<Vec<DisputeEvidence>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning all anchored `DisputeEvidence` entries for this commitment (#445).*

### 33. `resolve_dispute`

```json
{
  "name": "resolve_dispute",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>" },
  "auth_requirement": "buyer_cooperative_warehouse_operator"
}
```

*Resolves a dispute by unanimous consent — all three named parties' auth. Restores `status` to exactly whatever it was the moment `flag_dispute` ran. If arbitration fees or an arbiter bond were escrowed, refunds fees to payers and returns the bond to the arbiter (#446). Deadline-free on purpose.*

### 34. `resolve_dispute_split`

```json
{
  "name": "resolve_dispute_split",
  "args": [
    { "name": "cooperative_bps", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "InvalidBps"],
  "state_transition": { "from": "Disputed", "to": "SettledBySplit" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Terminates a disputed commitment by dividing the remaining escrow balance by `cooperative_bps` (`floor(escrow * cooperative_bps / 10_000)` to cooperative, remainder to buyer) (#443). If arbitration fees or an arbiter bond were escrowed before early settlement, refunds fees to payers and returns the bond to the arbiter (#446). Requires buyer and cooperative auth.*

### 35. `expire_dispute_window`

```json
{
  "name": "expire_dispute_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbitrationActive", "DisputeWindowNotPassed"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>" },
  "auth_requirement": "permissionless"
}
```

*The dispute-side escape hatch: permissionless, deadline-gated. Refuses with `ArbitrationActive` while an accepted arbiter holds an active bond; refunds any unaccepted arbitration fee funding before restoring the pre-dispute status and incrementing `dispute_count`.*

### 36. `configure_arbitration`

```json
{
  "name": "configure_arbitration",
  "args": [
    { "name": "config", "type": "ArbiterConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterAlreadyConfigured", "InvalidArbiterConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*One-time configuration of optional arbitration parameters (`arbiter`, `fee_amount`, `buyer_fee_bps`, `bond_amount`, `ruling_window_secs`) in `Draft` before `lock` (#446). Requires buyer and cooperative auth. Emits `ArbiterConfigured`.*

### 37. `get_escalation_config`

```json
{
  "name": "get_escalation_config",
  "args": [],
  "returns": "Result<Option<EscalationConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the configured `ArbiterConfig`, if any (#446).*

### 38. `get_arbitration_state`

```json
{
  "name": "get_arbitration_state",
  "args": [],
  "returns": "Result<ArbitrationState, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning current arbitration phase, paid fee amounts, bond held, and ruling deadline (#446).*

### 39. `fund_arbiter_fee`

```json
{
  "name": "fund_arbiter_fee",
  "args": [
    { "name": "payer", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "NotAParty", "ArbiterFeeAlreadyFunded"],
  "state_transition": null,
  "auth_requirement": "payer"
}
```

*Escrows `payer`'s agreed share of `ArbiterConfig::fee_amount` while `Disputed` (#446). Once both buyer and cooperative shares are satisfied, transitions arbitration phase to `FeeFunded`. Emits `ArbiterFeeFunded`.*

### 40. `accept_arbitration`

```json
{
  "name": "accept_arbitration",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "ArbiterFeeNotFunded", "ArbitrationAlreadyAccepted"],
  "state_transition": null,
  "auth_requirement": "arbiter"
}
```

*Configured arbiter accepts a fee-funded dispute, posts `bond_amount`, opens `ruling_deadline = now + ruling_window_secs`, and extends `dispute_deadline` to at least `ruling_deadline` (#446). Emits `ArbiterAccepted`.*

### 41. `arbiter_rule_split`

```json
{
  "name": "arbiter_rule_split",
  "args": [
    { "name": "cooperative_bps", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "ArbitrationNotAccepted", "RulingWindowPassed", "InvalidBps"],
  "state_transition": { "from": "Disputed", "to": "SettledBySplit" },
  "auth_requirement": "arbiter"
}
```

*Configured arbiter issues a binding partial-split ruling within `ruling_deadline` (inclusive), receiving the escrowed fee plus their returned bond and splitting the remaining escrow balance by `cooperative_bps` (#443, #446).*

### 42. `forfeit_arbiter_bond`

```json
{
  "name": "forfeit_arbiter_bond",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "ArbitrationNotAccepted", "RulingWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless no-show penalty callable strictly after `ruling_deadline`: refunds paid arbitration fees to buyer and cooperative, splits the forfeited arbiter bond 50/50 between buyer and cooperative (buyer receives the odd stroop), and clears arbitration state while keeping `Status::Disputed` (#446). Emits `ArbiterBondForfeited`.*

### 43. `configure_yield`

```json
{
  "name": "configure_yield",
  "args": [
    { "name": "config", "type": "YieldConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "YieldAlreadyConfigured", "InvalidYieldConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*One-time, `Draft`-only agreement of the optional yield strategy (#429): the lending-pool adapter `pool`, `max_utilisation_bps` (share of the deposit that may be supplied), the yield distribution policy `recipient` (`Buyer` / `Cooperative` / `Split(bps)`, #430) and the insolvency `loss_bearer` (`Buyer` / `Cooperative` / `ProRata`, #431). Requires buyer and cooperative auth. Off by default — without it nothing is ever supplied. Emits `YieldConfigured`. See `docs/yield-and-receivables.md`.*

### 44. `get_yield_config`

```json
{
  "name": "get_yield_config",
  "args": [],
  "returns": "Result<Option<YieldConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the agreed `YieldConfig`, if any (#429).*

### 45. `get_yield_state`

```json
{
  "name": "get_yield_state",
  "args": [],
  "returns": "Result<YieldState, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the yield accounting: `principal_supplied`, `yield_held`, the `pending` withdrawal queue, and running `yield_distributed` / `loss_realized` totals (#429, #431).*

### 46. `retry_withdrawal`

```json
{
  "name": "retry_withdrawal",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "YieldNotConfigured", "NoPendingWithdrawal"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless retry of payouts queued because the pool could not return funds (#431). Not status-gated: works in every status, terminal included. On a terminal commitment it also unwinds what is left in the pool, writes an insolvency loss off the owed legs per the `LossBearer` (`YieldLossRealized`), pays pending entries oldest first (`Payout`), and distributes late yield (`YieldDistributed`).*

### 47. `assign_receivable`

```json
{
  "name": "assign_receivable",
  "args": [
    { "name": "lender", "type": "Address" },
    { "name": "amount_cap", "type": "i128" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ReceivableAlreadyAssigned", "InvalidReceivable"],
  "state_transition": null,
  "auth_requirement": "cooperative_and_lender"
}
```

*Assigns the cooperative's terminal payout to `lender` (#432), legal `Draft`..=`Delivered`. Requires cooperative and lender auth; the buyer is notified by the `ReceivableAssigned` event. Every later terminal payout to the cooperative (`coop_pay`, `spl_coop`, `exp_rem`, `exp_fx`) pays the lender first up to `amount_cap` in total (`ReceivablePaid`), the rest to the cooperative. Advance tranches are never assigned.*

### 48. `revoke_receivable`

```json
{
  "name": "revoke_receivable",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ReceivableNotAssigned"],
  "state_transition": null,
  "auth_requirement": "cooperative_and_lender"
}
```

*Releases the receivable assignment, only with the lender's consent (#432): requires cooperative and lender auth, legal `Draft`..=`Delivered`. Emits `ReceivableRevoked`.*

### 49. `get_receivable`

```json
{
  "name": "get_receivable",
  "args": [],
  "returns": "Result<Option<ReceivableAssignment>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the receivable assignment on record (`lender`, `amount_cap`, `paid`), if any (#432).*

### 50. `get_status`

```json
{
  "name": "get_status",
  "args": [],
  "returns": "Result<Status, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone.*

### 51. `get_commitment`

```json
{
  "name": "get_commitment",
  "args": [],
  "returns": "Result<Commitment, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, returns the full commitment state.*

---

### 52. `get_commitment_view`

```json
{
  "name": "get_commitment_view",
  "args": [],
  "returns": "Result<CommitmentView, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the versioned read model (#256): `schema_version` (currently 5, #411), `status`, `created_at`, `meta` (`CommitmentMeta`), and the `parties` / `terms` / `tranches` / `funding` / `delivery` / `fx` / `dispute` sub-structs. Storage-layout changes to `Commitment` do not change this shape; only a `schema_version` bump does. `fx.configured` distinguishes a commitment with no oracle from one resolved with zero values.*

---

### 53. `available_actions`

```json
{
  "name": "available_actions",
  "args": [],
  "returns": "Vec<Action>",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone. Returns every state-changing call the current commitment currently permits, each as an `Action { function, auth, deadline }` where `function` is the Soroban symbol to invoke, `auth` is the party whose `require_auth()` the call needs (or `Anyone` for permissionless calls), and `deadline` bounds the call by timestamp (`None` when no timing gate applies, `Inclusive(T)` when legal up to and including `T`, `Exclusive(T)` when legal only strictly after `T`).*

*Every entry is produced by the same private guard predicate (`can_lock`, `can_claim_tranche`, `can_settle`, …) the real method calls, so the view cannot drift from the checks that actually authorize the call. `initialize` is deliberately excluded (there is no commitment to derive actions from before it runs — an empty list is returned), and the read-only getters/`oracle_rate` are excluded (they do not change state and are always callable). Oracle-backed actions are advertised purely from local state (a configured oracle and an unresolved FX step); quote freshness is an external read, so an advertised `resolve_fx_shortfall` can still return `Error::OracleStale` until the oracle publishes a fresh quote — the `fx_quote_stale` flag on `get_commitment` is the companion "waiting on a fresh quote" signal.*

### 54. `claim_all_open_tranches`

```json
{
  "name": "claim_all_open_tranches",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Claims every currently open, unclaimed tranche in one call (#457), reusing the individual claims' guards. Requires cooperative auth — once for the whole batch; never a sponsor or relayer signature (#458). Atomic: a failing tranche reverts the whole call.*

---

### 55. `get_metadata`

```json
{
  "name": "get_metadata",
  "args": [],
  "returns": "Result<CommitmentMeta, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — returns the immutable `CommitmentMeta` (`crop`, `region`, `season`, `agreement_hash`) set at `initialize` (#456).*

---

### 56. `get_price_index_config`

```json
{
  "name": "get_price_index_config",
  "args": [],
  "returns": "Result<Option<PriceIndexConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — returns the optional index-linked price-adjustment config set at `initialize` (#455), or `None` for a fixed-price deal.*

---

### 57. `get_price_index_base`

```json
{
  "name": "get_price_index_base",
  "args": [],
  "returns": "Result<Option<i128>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — returns the index value snapshotted at `lock` (#455), or `None` when no index is configured or the quote was stale/missing at lock time.*

---

### 58. `initialize_rollover`

```json
{
  "name": "initialize_rollover",
  "args": [
    { "name": "previous_escrow", "type": "Address" },
    { "name": "buyer", "type": "Address" },
    { "name": "cooperative", "type": "Address" },
    { "name": "warehouse_operator", "type": "Address" },
    { "name": "token", "type": "Address" },
    { "name": "terms", "type": "CommitmentTerms" },
    { "name": "oracle_config", "type": "Option<OracleConfig>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["AlreadyInitialized", "ZeroAmount", "AmountTooLarge", "InvalidBps", "InvalidWindow", "InvalidQuantity", "InvalidGradeSchedule", "GradeScheduleTooLong", "InvalidFloorPrice", "InvalidCallerBounty", "InvalidOracleConfig", "PredecessorNotSettled", "RolloverPartyMismatch"],
  "state_transition": { "from": "Draft", "to": "Draft" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Creates a new season's commitment in `Draft` linked to a settled predecessor escrow (#450). Verifies `previous_escrow` is in `Status::Settled` with matching `buyer` and `cooperative`, records `Commitment::previous_escrow`, requires both `buyer` and `cooperative` auth, and emits `EscrowRolledOver`.*

### 59. `get_previous_escrow`

```json
{
  "name": "get_previous_escrow",
  "args": [],
  "returns": "Result<Option<Address>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning `Commitment::previous_escrow` for walking multi-season rollover history (#450).*

### 60. `configure_arbiter`

```json
{
  "name": "configure_arbiter",
  "args": [
    { "name": "config", "type": "EscalationConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterAlreadyConfigured", "InvalidWindow"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Configures an optional arbiter and negotiation window (`negotiation_window_secs > 0`) once by mutual buyer + cooperative consent from any active pre-dispute status (`Draft` through `Delivered`) (#444).*

### 61. `get_arbiter_config`

```json
{
  "name": "get_arbiter_config",
  "args": [],
  "returns": "Result<Option<ArbiterConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the configured `ArbiterConfig`, if any (#444).*

### 62. `flag_dispute_with_reason`

```json
{
  "name": "flag_dispute_with_reason",
  "args": [
    { "name": "flagger", "type": "Address" },
    { "name": "reason", "type": "DisputeReason" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "NotAParty", "DisputeCapReached", "GradeDisputeUseOperatorAppeals"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery|Delivered", "to": "Disputed" },
  "auth_requirement": "flagger"
}
```

*Flags a dispute with an explicit `DisputeReason` (#449). Rejects `DisputeReason::Grade` with `GradeDisputeUseOperatorAppeals` per `docs/dispute-scope.md`. Records `DisputeContext` including `escalation_deadline` when an arbiter is configured.*

### 63. `get_dispute_context`

```json
{
  "name": "get_dispute_context",
  "args": [],
  "returns": "Result<Option<DisputeContext>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the active dispute's `DisputeContext` (`reason`, `escalation_deadline`, `escalated`), or `None` when not disputed (#444, #449).*

### 64. `escalate_dispute`

```json
{
  "name": "escalate_dispute",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "NegotiationWindowNotPassed", "DisputeAlreadyEscalated"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless — marks an active dispute escalated once `now > escalation_deadline` and emits `DisputeEscalated` (#444). Party resolution via `resolve_dispute` remains allowed afterwards.*

### 65. `arbiter_rule`

```json
{
  "name": "arbiter_rule",
  "args": [
    { "name": "outcome", "type": "RulingOutcome" },
    { "name": "coop_bps", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "NegotiationWindowNotPassed", "DisallowedDisputeOutcome", "InvalidBps", "DeliveryNotAttested", "TrancheUnresolved", "FxNotResolved", "FxShortfallUnfunded", "FloorTopupUnfunded", "PegHoldActive", "DepegDetected", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleTimestampInFuture", "OracleStale"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>|Cancelled|Forfeited|Defaulted|Settled" },
  "auth_requirement": "arbiter"
}
```

*Requires the configured arbiter's auth. Allowed only strictly after `escalation_deadline` (`now > escalation_deadline`). Enforces the per-reason `DisputeReason::allows_outcome` matrix (#449), strictly conserves escrowed funds within `{buyer, cooperative}` (#448), emits `DisputeEscalated` (if not already emitted), any `Payout` legs, and `DisputeRuled`.*

---

### 66. `expire_draft`

```json
{
  "name": "expire_draft",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DraftExpiryNotSet", "DraftNotExpired"],
  "state_transition": { "from": "Draft", "to": "Cancelled" },
  "auth_requirement": "permissionless"
}
```

*Permissionless Draft expiry (#454): closes an unlocked `Draft` strictly after `draft_deadline` (`now > draft_deadline`), removes any pre-lock `DataKey::Allocation` persistent entry, transitions `Draft -> Cancelled`, and emits `StatusChanged` and `DraftExpired`. No funds move.*

---

### 67. `expire_remainder_with_bounty`

```json
{
  "name": "expire_remainder_with_bounty",
  "args": [
    { "name": "caller", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "RemainderAlreadyFunded", "RemainderWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Permissionless buyer-default expiry with optional caller bounty (#453): identical guard and transition to `expire_remainder_window`, paying `caller_bounty_bps` (<= 100 bps) of the swept balance to `caller` and the rest to the cooperative.*

---

### 68. `expire_delivery_with_bounty`

```json
{
  "name": "expire_delivery_with_bounty",
  "args": [
    { "name": "caller", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DeliveryGraceWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Forfeited" },
  "auth_requirement": "permissionless"
}
```

*Permissionless forfeiture fallback with optional caller bounty (#453): identical guard (`now > delivery_deadline + remainder_window_secs`) and transition to `expire_delivery_window`, paying `caller_bounty_bps` of the swept balance to `caller` and the rest to the buyer.*

---

### 69. `fund_floor_topup`

```json
{
  "name": "fund_floor_topup",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "NoFloorTopup", "FloorTopupAlreadyFunded", "FloorTopupWindowPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer funds the floor-price top-up owed at settlement (#451). Deadline-inclusive (`now <= floor_topup_deadline`). Emits `FloorTopupFunded`.*

---

### 70. `expire_floor_topup_window`

```json
{
  "name": "expire_floor_topup_window",
  "args": [
    { "name": "caller", "type": "Option<Address>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "NoFloorTopup", "FloorTopupAlreadyFunded", "FloorTopupWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "Delivered", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Permissionless buyer-default expiry when a floor-price top-up goes unfunded strictly past `floor_topup_deadline` (#451, #453). Sweeps escrow to the cooperative (paying optional `caller_bounty_bps` to `caller` when `Some`) and transitions `Delivered -> Defaulted`.*

---

### 71. `expire_fx_shortfall_with_bounty`

```json
{
  "name": "expire_fx_shortfall_with_bounty",
  "args": [
    { "name": "caller", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "FxNotResolved", "NoFxShortfall", "FxShortfallAlreadyFunded", "FxShortfallWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "Delivered", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Permissionless FX-shortfall buyer-default expiry with optional caller bounty (#453): identical guard and transition to `expire_fx_shortfall_window`, paying `caller_bounty_bps` of the swept balance to `caller` and the rest to the cooperative.*

---

### 72. `cancel_with_unwind`

```json
{
  "name": "cancel_with_unwind",
  "args": [
    { "name": "unwind", "type": "UnwindTerms" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "InvalidUnwindTerms"],
  "state_transition": { "from": "Draft|Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Cancelled" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Mutual cancellation with the PRD §7 defined unwind schedule (#452): requires buyer and cooperative auth, records `UnwindTerms` (`Forgiven`, `OffsetAgainstSuccessor(Address)`, or `RepaidByDate(u64)`), returns remaining escrow to the buyer, sets `Cancelled` (no reputation penalty), and emits `CancelledWithUnwind`.*

---

### 73. `get_unwind_terms`

```json
{
  "name": "get_unwind_terms",
  "args": [],
  "returns": "Result<Option<UnwindTerms>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the `UnwindTerms` recorded by `cancel_with_unwind`, or `None` if not cancelled with unwind terms (#452).*

---

### 74. `get_receivable_view`

```json
{
  "name": "get_receivable_view",
  "args": [],
  "returns": "Result<Receivable, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — what the cooperative has been paid and can still be paid (#433), for a lender pricing the payment stream. Amounts are in the settlement token's smallest unit.*

| field | type | meaning |
|---|---|---|
| `min` | `i128` | the least the cooperative can still receive, over every terminal status still reachable now. Always `0` before `Delivered`, because a cancellation or forfeiture returns the escrow to the buyer |
| `max` | `Option<i128>` | the most it can still receive. `None` while an unresolved FX rate decides the amount, because the buyer's top-up has no known ceiling before `resolve_fx_shortfall` |
| `settled` | `i128` | what it has already been paid, advances included |
| `assigned_to` | `Option<Address>` | always `None` until the receivable can be assigned (#432) |
| `at_risk_reasons` | `Vec<RiskReason>` | why the payment is uncertain; when empty, `min == max` |

*`RiskReason` is one of `Disputed`, `NotFunded`, `AdvanceUnresolved`, `RemainderUnfunded`, `DeliveryUnconfirmed`, `DeliveryOverdue`, `FxUnresolved`, `FxShortfallUnfunded`. The bounds say nothing about timing: a buyer who never reclaims a lapsed advance delays settlement without changing what it pays. Tokens sent to the contract outside its entry points are not counted.*

---

### 75. `set_buyer_approval`

```json
{
  "name": "set_buyer_approval",
  "args": [
    { "name": "candidate", "type": "Address" },
    { "name": "approved", "type": "bool" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Adds an address to the list `transfer_buyer` accepts, or removes it (#434). Legal from `Draft` through `ReadyForDelivery` and while `Disputed`. An approval lasts until it is revoked and applies to this commitment only.*

---

### 76. `is_buyer_approved`

```json
{
  "name": "is_buyer_approved",
  "args": [
    { "name": "candidate", "type": "Address" }
  ],
  "returns": "bool",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — whether the cooperative currently approves this address for `transfer_buyer`.*

---

### 77. `transfer_buyer`

```json
{
  "name": "transfer_buyer",
  "args": [
    { "name": "new_buyer", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "BuyerNotApproved", "InvalidArbiterConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_new_buyer"
}
```

*`reassign_buyer` with the cooperative's recorded approval in place of its live signature (#434). Requires two signatures: current buyer and new buyer. Same statuses, effect and `buyer_reassigned` event. The position token in `contracts/position` calls this on every transfer.*

---

### 78. `set_cover`

```json
{
  "name": "set_cover",
  "args": [
    { "name": "cover", "type": "Option<Address>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Attaches, replaces or (with `None`) detaches a parametric cover contract while in `Draft` (#435). Once one is attached, `lock` puts it in force and takes the premium from the buyer in the same transaction, or fails with `CoverNotActivated`. See [parametric-cover.md](./parametric-cover.md).*

---

### 79. `get_cover`

```json
{
  "name": "get_cover",
  "args": [],
  "returns": "Option<Address>",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the attached parametric cover, if any.*

----

### 80. `agree_fallback_rate`

```json
{
  "name": "agree_fallback_rate",
  "args": [
    { "name": "rate", "type": "i128" },
    { "name": "source_ref_hash", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "OracleNotConfigured", "FallbackGraceNotPassed", "FreshOracleAvailable", "FallbackRateAlreadySet", "InvalidBps"],
  "state_transition": null,
  "auth_requirement": "buyer_cooperative_and_warehouse_operator"
}
```

*Delivered-only, three-party manual fallback agreement. The parties may set a positive, nonzero-reference fallback rate only after the stale-oracle grace window strictly passes and only while no fresh oracle quote is available.*

---

### 81. `get_fx_health`

```json
{
  "name": "get_fx_health",
  "args": [],
  "returns": "Result<FxHealth, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required; reports live oracle freshness, divergence from the delivery-attested peg, collar membership, and overall peg health.*

---

### 82. `settle_with_options`

```json
{
  "name": "settle_with_options",
  "args": [
    { "name": "payout_asset", "type": "Option<Address>" },
    { "name": "max_slippage_bps", "type": "Option<u32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "TrancheUnresolved", "FxNotResolved", "FxShortfallUnfunded", "FloorTopupUnfunded", "DepegTopupUnfunded", "InvalidSlippageBps", "SwapNotConfigured"],
  "state_transition": { "from": "Delivered", "to": "Settled" },
  "auth_requirement": "permissionless"
}
```

*Permissionless settlement with an optional payout asset and slippage bound.*

---

### 83. `configure_arbiter_panel`

```json
{
  "name": "configure_arbiter_panel",
  "args": [
    { "name": "config", "type": "PanelConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterAlreadyConfigured", "InvalidArbiterConfig", "InvalidWindow"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Optional, one-time k-of-n arbiter panel (#442). `Draft` only. Excludes `configure_arbiter` and `configure_arbitration`, and they exclude it.*

---

### 84. `get_panel_config`

```json
{
  "name": "get_panel_config",
  "args": [],
  "returns": "Result<Option<PanelConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view (#442).*

---

### 85. `get_panel_state`

```json
{
  "name": "get_panel_state",
  "args": [],
  "returns": "Result<Option<PanelState>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view of the active dispute's voting windows and ballots (#442); `None` outside a panel dispute.*

---

### 86. `commit_panel_vote`

```json
{
  "name": "commit_panel_vote",
  "args": [
    { "name": "arbiter", "type": "Address" },
    { "name": "commitment", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "NegotiationWindowNotPassed", "PanelCommitClosed", "PanelVoteAlreadyCast", "NotAPanelArbiter"],
  "state_transition": null,
  "auth_requirement": "arbiter"
}
```

*Commits a hidden vote while `commit_opens < now <= commit_deadline` (#442). Final once sent. Emits `PanelVoteCommitted`.*

---

### 87. `reveal_panel_vote`

```json
{
  "name": "reveal_panel_vote",
  "args": [
    { "name": "arbiter", "type": "Address" },
    { "name": "vote", "type": "PanelVote" },
    { "name": "salt", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "PanelRevealNotOpen", "PanelRevealClosed", "NotAPanelArbiter", "PanelVoteNotCommitted", "PanelVoteAlreadyCast", "PanelCommitmentMismatch", "DisallowedDisputeOutcome", "InvalidBps", "DeliveryNotAttested"],
  "state_transition": null,
  "auth_requirement": "arbiter"
}
```

*Opens a committed vote while `commit_deadline < now <= reveal_deadline` (#442). Emits `PanelVoteRevealed`.*

---

### 88. `tally_panel`

```json
{
  "name": "tally_panel",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "PanelVotingOpen", "PanelNoRuling"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>|Cancelled|Forfeited|Defaulted|Settled" },
  "auth_requirement": "permissionless"
}
```

*Applies the panel's ruling once every committed vote is revealed or `reveal_deadline` has passed (#442). With no winner it fails with `PanelNoRuling` and `expire_dispute_window` ends the dispute. Emits any `Payout` legs and `PanelRuled`.*

---

### 89. `add_tranche`

```json
{
  "name": "add_tranche",
  "args": [
    { "name": "bps", "type": "u32" },
    { "name": "claim_window_secs", "type": "u64" }
  ],
  "returns": "Result<u32, Error>",
  "errors": ["InvalidState", "TrancheCapReached", "InvalidBps", "InvalidWindow"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Adds a consented mid-season advance tranche (#440) while the commitment is active (`Locked` through `ReadyForDelivery`) and under `MAX_TRANCHES`. Requires both buyer and cooperative auth. Transfers `bps * total_amount / 10_000` from the buyer into escrow in the same call, opens the tranche's claim window immediately, and returns its 1-based index (3, 4, ...). Emits `TrancheAdded`.*

### 90. `claim_advance`

```json
{
  "name": "claim_advance",
  "args": [
    { "name": "tranche", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "InvalidTranche", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative claims any advance tranche by its 1-based index (1/2 fixed, 3+ added by `add_tranche`), within the inclusive deadline boundary. Requires cooperative auth.*

### 91. `reclaim_advance`

```json
{
  "name": "reclaim_advance",
  "args": [
    { "name": "tranche", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "InvalidTranche", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer reclaims any advance tranche by its 1-based index after its claim window has passed unclaimed (strictly after the deadline). Requires buyer auth.*

### 92. `configure_depeg_breaker`

```json
{
  "name": "configure_depeg_breaker",
  "args": [
    { "name": "config", "type": "DepegConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DepegAlreadyConfigured", "InvalidDepegConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*One-time, `Draft`-only agreement of the depeg circuit breaker (#417, PRD §16.3): the oracle feed for the settlement token (exactly one of `price_asset` / `stellar_asset`), `peg_price`, `depeg_threshold_bps` (`1..=10_000`) and `max_hold_secs` (`1..=MAX_PEG_HOLD_SECS`). `buyer_loss_share_bps` (`0..=10_000`) is retained for ABI compatibility and range-checked, but settlement uses `CommitmentTerms::depeg_loss_bearer` (#418) instead. Requires buyer and cooperative auth. Emits `DepegBreakerConfigured`. See `docs/fx.md` §"Depeg circuit breaker".*

### 93. `get_depeg_config`

```json
{
  "name": "get_depeg_config",
  "args": [],
  "returns": "Result<Option<DepegConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view of the agreed depeg circuit breaker, if any (#417). No auth required.*

### 94. `get_peg_hold`

```json
{
  "name": "get_peg_hold",
  "args": [],
  "returns": "Result<Option<PegHold>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view of the commitment's peg hold, if `check_peg` ever opened one (#417): `started_at`, `expires_at`, the last off-peg `observed_price`, and whether it is still `active`. No auth required.*

### 95. `check_peg`

```json
{
  "name": "check_peg",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DepegNotConfigured"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless peg probe in `Delivered` (#417). With no hold yet, an off-peg — or unreadable — quote opens the commitment's one hold until `now + max_hold_secs` (`PegHoldEntered`); with a hold open, a fresh in-band quote closes it (`PegHoldRecovered`) and an off-peg one refreshes `observed_price`. Once the hold has expired with the token still off-peg, it also recomputes the depeg loss allocation and opens a buyer top-up window if the escrow balance cannot cover the cooperative's adjusted entitlement (#418, emitting `DepegTopupRequired`); a fresh in-band quote clears an unfunded top-up. The expiry never moves and no second hold is opened, so a depeg delays `settle` by at most `max_hold_secs`. Moves no funds itself.*

### 96. `set_allocation_root`

```json
{
  "name": "set_allocation_root",
  "args": [
    { "name": "root", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "PayoutRungMismatch", "AllocationRootAlreadySet", "AllocationNotSet"],
  "state_transition": { "from": "Draft", "to": "Draft" },
  "auth_requirement": "cooperative"
}
```

*Commits the Merkle root over the member wallet list (Rung 2/3, #388/#389; leaf encoding in `docs/transparency-ladder.md` §5). Requires `set_allocation` first; `member_count` and `total_share_bps` are copied from the recorded allocation. `Draft` only, once, cooperative auth, and only on a commitment that agreed `MemberClaims` or `DirectByDefault` at `initialize` (#378). Emits `AllocationRootSet`.*

### 97. `get_allocation_root`

```json
{
  "name": "get_allocation_root",
  "args": [],
  "returns": "Result<Option<AllocationCommitment>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the committed `AllocationCommitment { root, member_count, total_share_bps }`, if any.*

### 98. `get_member_pool`

```json
{
  "name": "get_member_pool",
  "args": [],
  "returns": "Result<Option<MemberPool>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the claimable member pool in Rungs 2/3: `remaining`, `claim_deadline`, `claimed_count`. Each advance claimed (#384) and `settle` pay into it. `None` until the first of those and after the sweep.*

### 99. `has_claimed`

```json
{
  "name": "has_claimed",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" }
  ],
  "returns": "bool",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — whether this member has been paid in full, by a claim made after the commitment ended or by `push_shares`. A claim of advance shares before then (#384) does not set it.*

### 100. `get_member_entitlement`

```json
{
  "name": "get_member_entitlement",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" }
  ],
  "returns": "Result<MemberEntitlement, Error>",
  "errors": ["NotInitialized", "AllocationNotSet", "MemberNotInAllocation"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — one member's entitlement computed live (#385): `share_bps`, `payout_rung`, `advance_received` (their share of the advances claimed so far), `projected_settlement_min`/`max` (what they are still owed on top: a range bounded by the grade schedule before delivery, exact once delivery is attested and every tranche resolved, `max` `None` while an unresolved FX rate decides it) and `claimed` (what the contract has paid them; 0 at Rung 1, where the cooperative pays off chain). Uses the contract's own payout arithmetic. Answers in every status.*

### 101. `quote_share`

```json
{
  "name": "quote_share",
  "args": [
    { "name": "share_bps", "type": "u32" }
  ],
  "returns": "Result<i128, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — what a member with `share_bps` is paid from the funded pool: `member_share(funded, share_bps, total_share_bps)`, floored (#377). `0` when no pool is funded.*

### 102. `claim_share`

```json
{
  "name": "claim_share",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" },
    { "name": "share_bps", "type": "u32" },
    { "name": "wallet", "type": "Address" },
    { "name": "proof", "type": "Vec<BytesN<32>>" }
  ],
  "returns": "Result<i128, Error>",
  "errors": ["NotInitialized", "InvalidState", "AllocationRootNotSet", "InvalidProof", "MemberAlreadyClaimed", "NothingToClaim", "MemberAlreadyDeparted", "ClaimWindowClosed"],
  "state_transition": null,
  "auth_requirement": "member_wallet"
}
```

*A member pulls their share (Rung 2, and underneath Rung 3). Requires `wallet`'s auth — the wallet in the leaf. Rebuilds the leaf and walks the sorted-pair proof to the committed root. Pays the member's floored share of everything funded so far, less what they have already been paid: before the commitment ends that is their share of the advances (#384), refused with `NothingToClaim` when nothing is new; once it has ended, the rest, once, inside the claim window. A departed member is refused (`MemberAlreadyDeparted`, #381); under `RedistributeProRata` the share is divided by the remaining members' total. Emits `ShareClaimed` — the issue's `MemberShareClaimed` (#383).*

### 103. `sweep_member_pool`

```json
{
  "name": "sweep_member_pool",
  "args": [],
  "returns": "Result<i128, Error>",
  "errors": ["NotInitialized", "InvalidState", "AllocationRootNotSet", "ClaimWindowClosed", "ClaimWindowOpen"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless, once the commitment has ended (settled, or cancelled, defaulted or forfeited after an advance funded the pool, #384) and the claim window has closed: pays everything still in the pool — unclaimed shares plus the rounding remainder — to the cooperative. Emits `AllocationRemainder` (#377) with the remainder part, then `MemberPoolSwept`.*

### 104. `push_shares`

```json
{
  "name": "push_shares",
  "args": [
    { "name": "entries", "type": "Vec<MemberShare>" }
  ],
  "returns": "Result<u32, Error>",
  "errors": ["NotInitialized", "InvalidState", "PayoutRungMismatch", "PushBatchTooLarge", "AllocationRootNotSet", "ClaimWindowClosed"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless Rung 3 push crank (#378): pays up to `MAX_PUSH_SHARES` (20) leaves, each given with its proof. A leaf is paid when its proof checks, it is unpaid, and its wallet is either the member's bound wallet (`SharePushed`) or the cooperative's own address — the fallback for a member with no wallet (`ShareToCooperative`). Anything else, including a failed transfer, is skipped and stays claimable. Returns how many were paid.*

### 105. `bind_member_wallet`

```json
{
  "name": "bind_member_wallet",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" },
    { "name": "wallet", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "PayoutRungMismatch", "InvalidMemberWallet", "WalletRebindTooSoon"],
  "state_transition": null,
  "auth_requirement": "cooperative_and_member_wallet"
}
```

*Rung 3 push opt-in (#379). Requires both `wallet`'s and the cooperative's auth. Routes no money: `push_shares` only pays a leaf whose own wallet is the bound one. Re-binding needs both signatures again and `wallet_rebind_cooldown_secs`. Not this contract or the cooperative. `Draft` through `Settled`. Emits `MemberWalletBound`.*

### 106. `get_member_wallet`

```json
{
  "name": "get_member_wallet",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" }
  ],
  "returns": "Option<MemberWallet>",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the member's bound `MemberWallet { wallet, bound_at }`, if any (#379).*

### 107. `set_member_registry`

```json
{
  "name": "set_member_registry",
  "args": [
    { "name": "registry", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "MemberRegistryAlreadySet"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Agrees the cross-commitment member-uniqueness registry (#391). Requires buyer and cooperative auth; `Draft` only, once. With one configured, `set_allocation` registers every member and is refused (`MemberAlreadyCommitted`) if another live commitment counts one.*

### 108. `get_member_registry`

```json
{
  "name": "get_member_registry",
  "args": [],
  "returns": "Result<Option<Address>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the configured member-uniqueness registry, if any (#391).*

### 109. `consent_multi_commitment`

```json
{
  "name": "consent_multi_commitment",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" },
    { "name": "other", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "MemberRegistryNotSet"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative-gated half of the two-party override that lets one member be counted by this commitment and `other` at once (legitimate multi-crop membership, #391).*

### 110. `release_members`

```json
{
  "name": "release_members",
  "args": [
    { "name": "offset", "type": "u32" },
    { "name": "limit", "type": "u32" }
  ],
  "returns": "Result<u32, Error>",
  "errors": ["NotInitialized", "MemberReleaseNotTerminal", "MemberRegistryNotSet", "AllocationNotSet"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless, once the commitment is terminal: releases one page of its members from the registry (#391). Returns how many entries the page removed; re-running a page returns 0.*

---

### 111. `initialize_managed`

```json
{
  "name": "initialize_managed",
  "args": [
    { "name": "buyer", "type": "Address" },
    { "name": "cooperative", "type": "Address" },
    { "name": "warehouse_operator", "type": "Address" },
    { "name": "token", "type": "Address" },
    { "name": "terms", "type": "CommitmentTerms" },
    { "name": "meta", "type": "CommitmentMeta" },
    { "name": "oracle_config", "type": "Option<OracleConfig>" },
    { "name": "price_index_config", "type": "Option<PriceIndexConfig>" },
    { "name": "accounting_factory", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["AlreadyInitialized", "ZeroAmount", "InvalidBps", "InvalidWindow", "InvalidQuantity", "InvalidGradeSchedule", "GradeScheduleTooLong", "InvalidFloorPrice", "InvalidCallerBounty", "InvalidOracleConfig", "InvalidPriceIndexConfig", "InvalidCoopMargin"],
  "state_transition": { "from": "Uninitialized", "to": "Draft" },
  "auth_requirement": "buyer"
}
```

*Factory-managed initialization stores the accounting factory so terminal transitions release live quantity and exposure reservations. Requires buyer auth.*

### 112. `initialize_rollover_managed`

```json
{
  "name": "initialize_rollover_managed",
  "args": [
    { "name": "previous_escrow", "type": "Address" },
    { "name": "buyer", "type": "Address" },
    { "name": "cooperative", "type": "Address" },
    { "name": "warehouse_operator", "type": "Address" },
    { "name": "token", "type": "Address" },
    { "name": "terms", "type": "CommitmentTerms" },
    { "name": "oracle_config", "type": "Option<OracleConfig>" },
    { "name": "accounting_factory", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["AlreadyInitialized", "ZeroAmount", "AmountTooLarge", "InvalidBps", "InvalidWindow", "InvalidQuantity", "InvalidGradeSchedule", "GradeScheduleTooLong", "InvalidFloorPrice", "InvalidCallerBounty", "InvalidOracleConfig", "PredecessorNotSettled", "RolloverPartyMismatch"],
  "state_transition": { "from": "Uninitialized", "to": "Draft" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Factory-managed rollover: like `initialize_rollover`, and also stores the accounting factory so a terminal transition releases the new season's live capacity reservation. Requires buyer and cooperative auth.*

### 113. `amend_allocation`

```json
{
  "name": "amend_allocation",
  "args": [
    { "name": "members", "type": "Vec<AllocationMember>" },
    { "name": "root", "type": "Option<BytesN<32>>" }
  ],
  "returns": "Result<u32, Error>",
  "errors": ["NotInitialized", "InvalidState", "AllocationNotSet", "AllocationHasDepartures", "InvalidAllocation", "AllocationTooLarge", "AllocationTotalChanged", "AmendmentAfterClaims", "AmendmentRootRequired", "PayoutRungMismatch", "AllocationRootNotSet", "MemberAlreadyCommitted"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Joint amendment of the recorded allocation (#380). Requires both the buyer's and the cooperative's auth. `Draft` through `Delivered` — never after settlement, never while `Disputed`. The total share must not change (`AllocationTotalChanged`); behind an allocation root a new `root` is required, and none may be given without one. With a member registry, dropped members are released and added ones registered. Refused once a member is marked departed, or once any member has claimed an advance share (`AmendmentAfterClaims`, #384). Returns the new version; emits `AllocationAmended`. See `docs/allocation-amendments.md`.*

### 114. `get_allocation_version`

```json
{
  "name": "get_allocation_version",
  "args": [],
  "returns": "Result<u32, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view: `0` before `set_allocation`, `1` for the list it recorded, plus one per `amend_allocation` (#380).*

### 115. `mark_member_departed`

```json
{
  "name": "mark_member_departed",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" },
    { "name": "estate_wallet", "type": "Option<Address>" },
    { "name": "consent", "type": "Option<MemberConsent>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "AllocationNotSet", "MemberNotInAllocation", "MemberAlreadyDeparted", "TooManyDepartedMembers", "InvalidEstateWallet", "RedistributionFixed", "MemberAlreadyClaimed", "ClaimWindowClosed", "MemberConsentUnverifiable", "InvalidProof"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Records a departed or deceased member so their share follows the `departed_member_policy` agreed at `initialize` (#381). Requires the buyer's and the cooperative's auth, and — for a voluntary departure, given as `consent` — the auth of the wallet in the member's leaf, checked against the allocation root. `estate_wallet` is required under `ToEstate` and refused otherwise. Before settlement `settle` resolves the departure; after it, an unclaimed share is paid at once (`RedistributeProRata` is refused). At most `MAX_DEPARTED_MEMBERS` (20). `Draft` through `Settled`, never `Disputed`. Emits `MemberDeparted`, and `MemberShareRedirected` when it pays.*

### 116. `get_departed_members`

```json
{
  "name": "get_departed_members",
  "args": [],
  "returns": "Result<Vec<DepartedMember>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the members marked departed (#381), in order, each with whether settlement has resolved it.*

### 117. `sweep_unclaimed_member_shares`

```json
{
  "name": "sweep_unclaimed_member_shares",
  "args": [
    { "name": "limit", "type": "u32" }
  ],
  "returns": "Result<i128, Error>",
  "errors": ["NotInitialized", "InvalidState", "AllocationRootNotSet", "NothingToSweep", "ClaimWindowOpen"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless, after the member claim window (#382): the first call pays the unclaimed pool to the cooperative exactly as `sweep_member_pool` does; every call then emits one `MemberShareSwept` per unclaimed member for the next `limit` members (at most `MAX_SWEEP_DISCLOSURES`, 20; `0` means that many), each member once. Returns the amount this call transferred.*

### 118. `get_token_authorization`

```json
{
  "name": "get_token_authorization",
  "args": [],
  "returns": "Result<TokenAuthorization, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the escrow address's authorization state on its settlement token (#494): `TokenAuthorization { token, available, escrow_authorized }`. `available` is false for non-SAC tokens without `authorized`, in which case `escrow_authorized` is true by convention.*

### 119. `set_receipt_registry`

```json
{
  "name": "set_receipt_registry",
  "args": [
    { "name": "registry", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ReceiptRegistryAlreadySet"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer selects one immutable receipt registry in `Draft` (#412). Its capacity booking must cover the escrow's contracted quantity and season, and its lot pledges must cover that quantity before `lock` can move funds.*

### 120. `get_receipt_registry`

```json
{
  "name": "get_receipt_registry",
  "args": [],
  "returns": "Result<Option<Address>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the configured receipt registry, if any (#412).*

### 121. `get_cooperative`

```json
{
  "name": "get_cooperative",
  "args": [],
  "returns": "Result<Address, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the cooperative named by this escrow. The receipt registry uses this to verify pledge authorization (#412).*

### 122. `get_warehouse_operator`

```json
{
  "name": "get_warehouse_operator",
  "args": [],
  "returns": "Result<Address, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the warehouse operator named by this escrow. The receipt registry uses this to verify booking and delivery authorization (#412).*

### 123. `confirm_delivery_with_evidence`

```json
{
  "name": "confirm_delivery_with_evidence",
  "args": [
    { "name": "delivered_quantity", "type": "u32" },
    { "name": "grade_index", "type": "u32" },
    { "name": "evidence", "type": "DeliveryEvidence" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderNotFunded", "DeliveryDeadlinePassed", "InvalidGradeIndex", "InvalidDeliveryEvidence"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Delivered" },
  "auth_requirement": "warehouse_operator"
}
```

*ReadyForDelivery → Delivered. `confirm_delivery` plus quality evidence (#411): `DeliveryEvidence { moisture_bp, aflatoxin_ppb, evidence_hash }`. `moisture_bp` must be at most 10 000, `aflatoxin_ppb` at most 1 000 000 000, and `evidence_hash` (SHA-256 of the lab sheet or other documents, kept off chain) must not be all zeros, or the call returns `InvalidDeliveryEvidence` before asking for auth. The evidence is stored once, returned as `delivery.evidence` by `get_commitment_view` (schema version 5) and carried in `delivery_confirmed`. The contract checks only that the readings are possible; `grade_index` stays the operator's attestation.*

### 124. `set_withholding`

```json
{
  "name": "set_withholding",
  "args": [
    { "name": "withholding", "type": "Option<Withholding>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "InvalidWithholding"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Draft only, buyer and cooperative auth (#490, PRD §16.1): agree a withholding-tax split on the settlement payment, or clear it with `None`. At `settle`, `floor(payment × bps / 10_000)` is paid to `recipient` before the member pool, the Rung 3 margin and any receivable lender are served from the rest; `TaxWithheld` is published. See [withholding.md](./withholding.md).*

### 125. `get_withholding`

```json
{
  "name": "get_withholding",
  "args": [],
  "returns": "Option<Withholding>",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view: the agreed `Withholding { bps, recipient }`, if any (#490).*

### 126. `get_depeg_topup`

```json
{
  "name": "get_depeg_topup",
  "args": [],
  "returns": "Result<Option<DepegTopUp>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the buyer's depeg top-up window (#418), if `check_peg` or `fund_depeg_topup` opened one: `{ price, unadjusted, adjusted, amount, deadline, funded }`.*

### 127. `fund_depeg_topup`

```json
{
  "name": "fund_depeg_topup",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "EscrowTokenUnauthorized", "InvalidWindow", "DepegDetected", "PegHoldActive", "NoDepegTopup", "DepegTopupAlreadyFunded", "DepegTopupWindowPassed", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleTimestampInFuture", "OracleStale"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer funds the depeg top-up (#418). Requires buyer auth; deadline-inclusive (`now <= deadline`). If `check_peg` did not open a window yet, computes the quote on demand after the hold expires and opens it (`DepegTopupRequired`). Transfers `amount` into escrow and emits `DepegTopupFunded`; afterwards `settle` pays the adjusted cooperative entitlement.*

### 128. `expire_depeg_topup_window`

```json
{
  "name": "expire_depeg_topup_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "RecipientTokenUnauthorized", "NoDepegTopup", "DepegTopupAlreadyFunded", "DepegTopupWindowNotPassed"],
  "state_transition": { "from": "Delivered", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Permissionless buyer-default expiry when a depeg top-up goes unfunded strictly past `depeg_topup_deadline` (#418). Sweeps the escrow balance to the cooperative and transitions `Delivered -> Defaulted`.*

### 129. `accept_excess`

```json
{
  "name": "accept_excess",
  "args": [
    { "name": "excess_quantity", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ExcessAlreadyFunded", "ExcessWindowNotPassed"],
  "state_transition": { "from": "Delivered", "to": "Delivered" },
  "auth_requirement": "buyer"
}
```

*Buyer accepts and funds the excess quantity at the contract unit price (#406). Records that the buyer has accepted the excess quantity and funded it at the contract unit price (excess_unit_price per unit). After this call, the excess is considered funded and settle will include it. Auth: buyer.*

### 130. `add_delivery_record`

```json
{
  "name": "add_delivery_record",
  "args": [
    { "name": "delivered_quantity", "type": "u32" },
    { "name": "grade_index", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DeliveryRecordLimitExceeded", "ContractedQuantityExceeded"],
  "state_transition": { "from": "Delivered", "to": "Delivered" },
  "auth_requirement": "warehouse_operator"
}
```

*Installment delivery records: add a new delivery record (#407). Records a new delivery with delivered_quantity and grade_index. The total delivered quantity is capped at contracted_quantity. Each record contributes to the weighted grade price computation at settle time. Auth: warehouse operator.*

### 131. `expire_excess_window`

```json
{
  "name": "expire_excess_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ExcessAlreadyFunded", "ExcessWindowNotPassed"],
  "state_transition": { "from": "Delivered", "to": "Delivered" },
  "auth_requirement": "permissionless"
}
```

*Permissionless expiry of the excess funding window (#406). Marks the excess as released (no longer fundable) when the window has passed without the buyer accepting. After this, excess_funded remains false and the excess quantity is effectively released back to the market. Permissionless — no auth required.*

### 132. `expire_excess_with_bounty`

```json
{
  "name": "expire_excess_with_bounty",
  "args": [
    { "name": "caller", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ExcessAlreadyFunded", "ExcessWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "Delivered", "to": "Delivered" },
  "auth_requirement": "permissionless"
}
```

*Permissionless expiry of the excess funding window with optional caller bounty (#453). Same guard and effect as `expire_excess_window`, plus pays caller_bounty_bps of the swept balance to caller when caller_bounty_bps > 0. Zero-bounty behavior is identical to expire_excess_window. Permissionless — no auth required.*

### 133. `reassess_grade`

```json
{
  "name": "reassess_grade",
  "args": [
    { "name": "new_grade_index", "type": "u32" },
    { "name": "evidence_hash", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ReassessmentWindowNotPassed", "GradeIndexOutOfBounds"],
  "state_transition": { "from": "Delivered", "to": "Delivered" },
  "auth_requirement": "warehouse_operator"
}
```

*Re-assess the grade of a delivered commitment (#405). Updates grade_index and grade_loss_bearer per the terms. Settlement thereafter applies the loss per the grade_loss_bearer field. Auth: warehouse operator.*

### 134. `migrate_to`
```json
{
  "name": "migrate_to",
  "args": [
    {
      "name": "new_escrow",
      "type": "Address"
    },
    {
      "name": "wasm_hash",
      "type": "BytesN<32>"
    }
  ],
  "returns": "Result<(), Error>",
  "errors": [
    "NotInitialized",
    "InvalidState",
    "InvalidMigrationTarget",
    "AlreadyInitialized",
    "UnsupportedSnapshotVersion",
    "InvalidSnapshotStatus",
    "InvalidSnapshotDeadline",
    "InvalidSnapshotFlags",
    "MigrationBalanceMismatch"
  ],
  "state_transition": "any non-terminal status -> Migrated",
  "auth_requirement": "buyer_cooperative_and_warehouse_operator (plus the arbiter while an arbiter bond is held)"
}
```

*Consented migration (#467). Moves the commitment and its whole token balance to a freshly deployed, uninitialized instance of the WASM the parties name, and marks this instance `Migrated`. There is no upgrade function: this instance's code never changes. Requires the buyer's, the cooperative's and the warehouse operator's auth, each over exactly `(new_escrow, wasm_hash)`, and the arbiter's while an accepted arbitration holds the arbiter's bond. `new_escrow` must run `wasm_hash` (read from the ledger) and must not be this instance.*

*Allowed from every non-terminal status including `Disputed`, which stays disputed on the successor; deadlines carry over unchanged. The successor validates the snapshot and the balance in the same transaction, so a failure leaves this instance untouched. Emits `StatusChanged` and `MigratedOut`.*

### 135. `import_snapshot`
```json
{
  "name": "import_snapshot",
  "args": [
    {
      "name": "source",
      "type": "Address"
    },
    {
      "name": "snapshot",
      "type": "CommitmentSnapshot"
    }
  ],
  "returns": "Result<(), Error>",
  "errors": [
    "AlreadyInitialized",
    "UnsupportedSnapshotVersion",
    "InvalidSnapshotStatus",
    "InvalidSnapshotDeadline",
    "InvalidSnapshotFlags",
    "ZeroAmount",
    "AmountTooLarge",
    "InvalidBps",
    "InvalidWindow",
    "InvalidQuantity",
    "InvalidGradeSchedule",
    "GradeScheduleTooLong",
    "InvalidOracleConfig",
    "InvalidAllocation",
    "AllocationTooLarge",
    "EvidenceCapReached",
    "InvalidArbiterConfig",
    "MigrationBalanceMismatch"
  ],
  "state_transition": "uninitialized -> status of the snapshot",
  "auth_requirement": "source_and_all_named_parties"
}
```

*Adopts a predecessor's commitment (#467, #468); called by `migrate_to`. Requires the auth of `source` and of the buyer, cooperative and warehouse operator the snapshot names (and the arbiter while it records a held bond), so no instance can be given state that names a party who did not consent. Refuses a snapshot whose version is not `SNAPSHOT_VERSION` or whose state the contract could not be in, each with its own error, and one the importing instance does not hold the balance for. Emits `MigratedIn`.*

### 136. `export_snapshot`
```json
{
  "name": "export_snapshot",
  "args": [],
  "returns": "Result<CommitmentSnapshot, Error>",
  "errors": [
    "NotInitialized",
    "InvalidState"
  ],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone. The commitment as a versioned `CommitmentSnapshot` (#468): the frozen version 1 state, the oracle configuration, the allocation ledger, dispute evidence, arbitration terms and accounting, and the token balance held. Refused once the commitment has `Migrated`.*

---

### 137. `exercise_break`
```json
{
  "name": "exercise_break",
  "args": [
    { "name": "breaker", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "NotAParty", "NoBreakClause", "BreakCutoffPassed"],
  "state_transition": { "from": "Draft/…/ReadyForDelivery (at or before cutoff_status)", "to": "Cancelled" },
  "auth_requirement": "buyer or cooperative (breaker)"
}
```

*Either party exits under the agreed break clause (#497) while the current status is at or before `break_clause.cutoff_status`. The breaker pays `penalty_bps_*` of `total_amount` to the counterparty: the buyer's penalty is deducted from remaining escrow (capped at escrow), while the cooperative's penalty is transferred in from its own token balance. All remaining escrow returns to the buyer, status becomes `Cancelled`, and `BreakExercised` is emitted so reputation records a break rather than a default.*

---

## Summary

| Total Methods | 122 public methods |
|---|---|
| Auth-gated | 57 methods require explicit auth (buyer/cooperative/warehouse_operator/new buyer/new operator/flagger/arbiter/lender/member wallet) |
| Permissionless | 65 methods are permissionless reads or state transitions that don't require auth |
| State transitions | 33 methods declare a `state_transition`, 34 are read-only views |
| Error variants | 145 distinct `Error` variants across all methods |

*`.github/scripts/check_interface_spec.sh` (run in CI) fails if a `pub fn` in the `#[contractimpl]` block has no section here, a section names a method that doesn't exist, or the counts above stop matching the JSON blocks.*

*This specification is deliberately JSON-structured so that SDK generators, test-harness automata, or a second independent client implementation can programmatically discover and validate every call site against the contract's actual interface, without needing to parse Rust doc comments or guess at argument ordering.*