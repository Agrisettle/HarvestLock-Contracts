//! #448 & #449 — Property tests for arbiter dispute rulings, conservation,
//! recipient containment, no-side-effects on rejection, and exhaustive
//! `DisputeReason × RulingOutcome` enforcement.
//!
//! ## Invariants pinned
//!
//! 1. **Recipient containment (`recipients ⊆ parties`)**: every `Payout` event
//!    and every balance increase produced by a ruling targets only the named
//!    financial parties (`buyer` or `cooperative`). Non-parties (warehouse
//!    operator, arbiter, and arbitrary bystander addresses) never receive
//!    escrowed funds from a ruling.
//! 2. **Fund conservation (`Σ payouts ≤ balance`)**: the sum of all payouts in
//!    any ruling never exceeds the escrow contract's pre-ruling balance;
//!    terminal rulings distribute the full balance (`coop_delta + buyer_delta
//!    == pre_balance` and `escrow_after == 0`), while `Resume` moves zero
//!    tokens.
//! 3. **No state change on rejected calls**: any rejected `flag_dispute_with_reason`,
//!    `escalate_dispute`, or `arbiter_rule` call (wrong status, `Grade`
//!    reason, negotiation window still open, disallowed `reason × outcome`,
//!    invalid `coop_bps`, missing/wrong auth, or unconfigured arbiter) leaves
//!    storage, all token balances, and the event log byte-for-byte unchanged.
//! 4. **Exhaustive `DisputeReason × RulingOutcome` matrix (#449)**: every one
//!    of the 6 × 6 pairs is exercised on-chain, including `DisputeReason::Grade`
//!    returning `Error::GradeDisputeUseOperatorAppeals`.
//!
//! ## Running in CI vs. long nightly sweeps
//!
//! Runs automatically in CI via `cargo test --locked` (defaulting to 64 cases
//! per property when `PROPTEST_CASES` is unset). For long nightly / fuzz-style
//! runs, override `PROPTEST_CASES`:
//!
//! ```text
//! PROPTEST_CASES=10000 cargo test --locked --manifest-path contracts/escrow/Cargo.toml --test ruling_invariants
//! ```
//!
//! Or via the `justfile` recipe:
//!
//! ```text
//! just ruling-invariants-nightly
//! ```

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::{commitment_terms, create_token, Terms, CONTRACTED_QUANTITY};
use harvestlock_escrow::{
    DisputeReason, Error, EscrowContract, EscrowContractClient, Payout, RulingOutcome, Status,
};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Events as _, Ledger as _};
use soroban_sdk::xdr::{ContractEventBody, ScVal, ToXdr};
use soroban_sdk::{token, Address, Bytes, Env, Event as _};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn proptest_config() -> ProptestConfig {
    let mut cfg = ProptestConfig::default();
    if std::env::var("PROPTEST_CASES").is_err() {
        cfg.cases = 64;
    }
    cfg
}

const ALL_REASONS: [DisputeReason; 6] = [
    DisputeReason::NonDelivery,
    DisputeReason::Quantity,
    DisputeReason::CounterpartyConduct,
    DisputeReason::Payment,
    DisputeReason::Other,
    DisputeReason::Grade,
];

const ALL_OUTCOMES: [RulingOutcome; 6] = [
    RulingOutcome::Resume,
    RulingOutcome::CancelAndRefund,
    RulingOutcome::ForfeitToBuyer,
    RulingOutcome::DefaultToCooperative,
    RulingOutcome::SplitFunds,
    RulingOutcome::SettleAsAttested,
];

struct RulingFixture {
    env: Env,
    escrow: EscrowContractClient<'static>,
    escrow_id: Address,
    token: token::Client<'static>,
    buyer: Address,
    cooperative: Address,
    warehouse: Address,
    arbiter: Address,
    bystander_a: Address,
    bystander_b: Address,
    initial_total: i128,
}

impl RulingFixture {
    fn new(
        total_amount: i128,
        advance1_bps: u32,
        advance2_bps: u32,
        negotiation_window_secs: u64,
        remainder_window_secs: u64,
        configure_arbiter: bool,
    ) -> Self {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        env.mock_all_auths();
        env.ledger().set_timestamp(1_000);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let arbiter = Address::generate(&env);
        let bystander_a = Address::generate(&env);
        let bystander_b = Address::generate(&env);

        let token_admin = Address::generate(&env);
        let (token_id, token, token_admin_client) = create_token(&env, &token_admin);
        token_admin_client.mint(&buyer, &total_amount);

        let terms = Terms {
            total_amount,
            advance1_bps,
            advance2_bps,
            claim_window_secs: 7 * 24 * 60 * 60,
            remainder_window_secs,
            delivery_window_secs: 120 * 24 * 60 * 60,
            contracted_quantity: CONTRACTED_QUANTITY,
            grade_price_bps: common::GRADE_PRICE_BPS,
            ..Terms::default()
        };

        let escrow_id = env.register(EscrowContract, ());
        let escrow = EscrowContractClient::new(&env, &escrow_id);
        escrow.initialize(
            &buyer,
            &cooperative,
            &warehouse,
            &token_id,
            &commitment_terms(&env, &terms),
            &harvestlock_escrow::testutils::test_meta(&env),
            &None,
            &None,
        );

        if configure_arbiter {
            escrow.configure_arbiter(&harvestlock_escrow::EscalationConfig {
                arbiter: arbiter.clone(),
                negotiation_window_secs,
            });
        }

        Self {
            env,
            escrow,
            escrow_id,
            token,
            buyer,
            cooperative,
            warehouse,
            arbiter,
            bystander_a,
            bystander_b,
            initial_total: total_amount,
        }
    }

    fn drive_stage(&self, stage: u8) {
        match stage % 8 {
            0 => {
                self.escrow.lock();
            }
            1 => {
                self.escrow.lock();
                self.escrow.release_advance_1();
            }
            2 => {
                self.escrow.lock();
                self.escrow.release_advance_1();
                self.escrow.claim_advance_1();
            }
            3 => {
                self.escrow.lock();
                self.escrow.release_advance_1();
                self.escrow.claim_advance_1();
                self.escrow.mark_checkpoint();
            }
            4 => {
                self.escrow.lock();
                self.escrow.release_advance_1();
                self.escrow.claim_advance_1();
                self.escrow.mark_checkpoint();
                self.escrow.release_advance_2();
            }
            5 => {
                self.escrow.lock();
                self.escrow.release_advance_1();
                self.escrow.claim_advance_1();
                self.escrow.mark_checkpoint();
                self.escrow.release_advance_2();
                self.escrow.claim_advance_2();
                self.escrow.ready_for_delivery();
            }
            6 => {
                self.escrow.lock();
                self.escrow.release_advance_1();
                self.escrow.claim_advance_1();
                self.escrow.mark_checkpoint();
                self.escrow.release_advance_2();
                self.escrow.claim_advance_2();
                self.escrow.ready_for_delivery();
                let _ = self.escrow.try_fund_remainder();
            }
            _ => {
                self.escrow.lock();
                self.escrow.release_advance_1();
                self.escrow.claim_advance_1();
                self.escrow.mark_checkpoint();
                self.escrow.release_advance_2();
                self.escrow.claim_advance_2();
                self.escrow.ready_for_delivery();
                let _ = self.escrow.try_fund_remainder();
                self.escrow.confirm_delivery(&CONTRACTED_QUANTITY, &0);
            }
        }
    }

    fn snapshot(&self) -> StateSnap {
        let commitment = self.escrow.get_commitment().to_xdr(&self.env);
        let dispute_ctx = self
            .escrow
            .get_dispute_context()
            .map(|c| c.to_xdr(&self.env));
        let arbiter_cfg = self
            .escrow
            .get_escalation_config()
            .map(|a| a.to_xdr(&self.env));
        let events = self
            .env
            .events()
            .all()
            .filter_by_contract(&self.escrow_id)
            .events()
            .len();
        StateSnap {
            commitment,
            dispute_ctx,
            arbiter_cfg,
            buyer_bal: self.token.balance(&self.buyer),
            coop_bal: self.token.balance(&self.cooperative),
            warehouse_bal: self.token.balance(&self.warehouse),
            arbiter_bal: self.token.balance(&self.arbiter),
            bystander_a_bal: self.token.balance(&self.bystander_a),
            bystander_b_bal: self.token.balance(&self.bystander_b),
            escrow_bal: self.token.balance(&self.escrow_id),
            events,
        }
    }

    fn assert_payout_events_only_target_parties(
        &self,
        escrow_events: &soroban_sdk::testutils::ContractEvents,
        expected_coop: i128,
        expected_buyer: i128,
    ) {
        let mut payout_events = 0usize;
        for ev in escrow_events.events() {
            let ContractEventBody::V0(body) = &ev.body;
            if let Some(ScVal::Symbol(sym)) = body.topics.first() {
                if sym.as_ref() as &[u8] == b"payout" {
                    payout_events += 1;
                }
            }
        }
        let expected_legs = usize::from(expected_coop > 0) + usize::from(expected_buyer > 0);
        assert_eq!(payout_events, expected_legs);

        if expected_coop > 0 {
            let ev = Payout {
                reason: soroban_sdk::symbol_short!("ruling"),
                to: self.cooperative.clone(),
                amount: expected_coop,
            }
            .to_xdr(&self.env, &self.escrow_id);
            assert!(escrow_events.events().contains(&ev));
        }
        if expected_buyer > 0 {
            let ev = Payout {
                reason: soroban_sdk::symbol_short!("ruling"),
                to: self.buyer.clone(),
                amount: expected_buyer,
            }
            .to_xdr(&self.env, &self.escrow_id);
            assert!(escrow_events.events().contains(&ev));
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct StateSnap {
    commitment: Bytes,
    dispute_ctx: Option<Bytes>,
    arbiter_cfg: Option<Bytes>,
    buyer_bal: i128,
    coop_bal: i128,
    warehouse_bal: i128,
    arbiter_bal: i128,
    bystander_a_bal: i128,
    bystander_b_bal: i128,
    escrow_bal: i128,
    events: usize,
}

fn arb_reason() -> impl Strategy<Value = DisputeReason> {
    prop_oneof![
        Just(DisputeReason::NonDelivery),
        Just(DisputeReason::Quantity),
        Just(DisputeReason::CounterpartyConduct),
        Just(DisputeReason::Payment),
        Just(DisputeReason::Other),
        Just(DisputeReason::Grade),
    ]
}

fn arb_outcome() -> impl Strategy<Value = RulingOutcome> {
    prop_oneof![
        Just(RulingOutcome::Resume),
        Just(RulingOutcome::CancelAndRefund),
        Just(RulingOutcome::ForfeitToBuyer),
        Just(RulingOutcome::DefaultToCooperative),
        Just(RulingOutcome::SplitFunds),
        Just(RulingOutcome::SettleAsAttested),
    ]
}

#[derive(Clone, Copy, Debug)]
enum SeqOp {
    Flag(u8, u8),
    Advance(u64),
    Escalate,
    PartyResolve,
    ExpireDispute,
    PanelVoteAndRule { votes: [u8; 3], coop_bps: u32 },
    Claim1,
    Reclaim1,
}

fn arb_seq_op() -> impl Strategy<Value = SeqOp> {
    prop_oneof![
        (0u8..4, 0u8..6).prop_map(|(f, r)| SeqOp::Flag(f, r)),
        (0u64..10_000).prop_map(SeqOp::Advance),
        Just(SeqOp::Escalate),
        Just(SeqOp::PartyResolve),
        Just(SeqOp::ExpireDispute),
        ([0u8..6, 0u8..6, 0u8..6], 0u32..=12_000)
            .prop_map(|(votes, coop_bps)| SeqOp::PanelVoteAndRule { votes, coop_bps }),
        Just(SeqOp::Claim1),
        Just(SeqOp::Reclaim1),
    ]
}

/// Majority-quorum (2-of-3) panel tally helper: if at least 2 panelists agree on
/// the same outcome index, returns that outcome; otherwise no quorum.
fn panel_majority(votes: [u8; 3]) -> Option<RulingOutcome> {
    if votes[0] == votes[1] || votes[0] == votes[2] {
        Some(ALL_OUTCOMES[usize::from(votes[0]) % ALL_OUTCOMES.len()])
    } else if votes[1] == votes[2] {
        Some(ALL_OUTCOMES[usize::from(votes[1]) % ALL_OUTCOMES.len()])
    } else {
        None
    }
}

proptest! {
    #![proptest_config(proptest_config())]

    /// Property 1 (#448): Across random commitment shapes, lifecycle stages,
    /// dispute reasons, timing offsets, ruling outcomes, splits, and auth
    /// configurations:
    /// - recipients ⊆ {buyer, cooperative} (no non-party ever receives tokens)
    /// - Σ payouts ≤ pre-ruling escrow balance (strict conservation)
    /// - any rejected call produces zero state, balance, or event side effects.
    #[test]
    fn rulings_never_pay_non_parties_or_exceed_escrow_and_rejections_are_pure(
        total_amount in 1i128..=10_000_000,
        adv1 in 0u32..=5_000,
        adv2 in 0u32..=5_000,
        neg_window in 1u64..=50_000,
        rem_window in 1u64..=50_000,
        stage in 0u8..8,
        configure_arbiter in any::<bool>(),
        flagger_idx in 0u8..4,
        reason in arb_reason(),
        time_mode in 0u8..4,
        call_escalate_first in any::<bool>(),
        outcome in arb_outcome(),
        coop_bps in 0u32..=12_000,
        authorized in any::<bool>(),
    ) {
        let f = RulingFixture::new(
            total_amount,
            adv1,
            adv2,
            neg_window,
            rem_window,
            configure_arbiter,
        );
        f.drive_stage(stage);

        let flagger = match flagger_idx {
            0 => f.buyer.clone(),
            1 => f.cooperative.clone(),
            2 => f.warehouse.clone(),
            _ => f.bystander_a.clone(),
        };

        // Clear event buffer before candidate flag call.
        let _ = f.escrow.get_status();
        let before_flag = f.snapshot();
        let flag_res = f.escrow.try_flag_dispute_with_reason(&flagger, &reason);

        if flag_res.is_err() {
            let after_flag = f.snapshot();
            prop_assert_eq!(before_flag, after_flag, "rejected flag_dispute_with_reason mutated state");
            if flagger_idx == 3 {
                prop_assert_eq!(flag_res, Err(Ok(Error::NotAParty)));
            } else if reason == DisputeReason::Grade {
                prop_assert_eq!(flag_res, Err(Ok(Error::GradeDisputeUseOperatorAppeals)));
            }
            return Ok(());
        }

        // Advance time relative to escalation_deadline: before, exact edge, or after.
        let ctx = f.escrow.get_dispute_context().unwrap();
        let target_ts = match time_mode {
            0 => f.env.ledger().timestamp(),
            1 => ctx.escalation_deadline.saturating_sub(1),
            2 => ctx.escalation_deadline,
            _ => ctx.escalation_deadline.saturating_add(1),
        };
        f.env.ledger().set_timestamp(target_ts);

        if call_escalate_first {
            let _ = f.escrow.get_status();
            let before_esc = f.snapshot();
            let esc_res = f.escrow.try_escalate_dispute();
            if esc_res.is_err() {
                let after_esc = f.snapshot();
                prop_assert_eq!(before_esc, after_esc, "rejected escalate_dispute mutated state");
            }
        }

        if !authorized {
            f.env.mock_auths(&[]);
        }

        let _ = f.escrow.get_status();
        let before_rule = f.snapshot();
        let rule_succeeded = catch_unwind(AssertUnwindSafe(|| {
            f.escrow
                .try_arbiter_rule(&outcome, &coop_bps)
                .is_ok_and(|inner| inner.is_ok())
        }))
        .unwrap_or(false);

        let rule_events = f.env.events().all().filter_by_contract(&f.escrow_id);
        let after_rule = f.snapshot();

        if !rule_succeeded {
            prop_assert_eq!(
                before_rule,
                after_rule,
                "rejected arbiter_rule mutated storage, balances, or events"
            );
        } else {
            // Invariant 1: recipients ⊆ {buyer, cooperative} — non-parties never gain or lose tokens.
            prop_assert_eq!(after_rule.warehouse_bal, before_rule.warehouse_bal);
            prop_assert_eq!(after_rule.arbiter_bal, before_rule.arbiter_bal);
            prop_assert_eq!(after_rule.bystander_a_bal, before_rule.bystander_a_bal);
            prop_assert_eq!(after_rule.bystander_b_bal, before_rule.bystander_b_bal);

            // Invariant 2: Σ payouts ≤ pre_balance and strict conservation.
            let buyer_delta = after_rule.buyer_bal - before_rule.buyer_bal;
            let coop_delta = after_rule.coop_bal - before_rule.coop_bal;
            prop_assert!(buyer_delta >= 0, "buyer balance decreased on ruling");
            prop_assert!(coop_delta >= 0, "cooperative balance decreased on ruling");
            prop_assert!(
                buyer_delta + coop_delta <= before_rule.escrow_bal,
                "payouts exceeded escrowed balance"
            );
            prop_assert_eq!(
                buyer_delta + coop_delta + after_rule.escrow_bal,
                before_rule.escrow_bal,
                "escrow conservation violated"
            );
            prop_assert_eq!(
                after_rule.buyer_bal + after_rule.coop_bal + after_rule.escrow_bal,
                f.initial_total,
                "global token conservation violated"
            );

            // Outcome-specific checks.
            prop_assert!(reason.allows_outcome(outcome));
            prop_assert!(after_rule.dispute_ctx.is_none());
            if outcome == RulingOutcome::Resume {
                prop_assert_eq!(buyer_delta, 0);
                prop_assert_eq!(coop_delta, 0);
                prop_assert_eq!(after_rule.escrow_bal, before_rule.escrow_bal);
            } else {
                prop_assert_eq!(after_rule.escrow_bal, 0);
                prop_assert_eq!(buyer_delta + coop_delta, before_rule.escrow_bal);
            }
            f.assert_payout_events_only_target_parties(&rule_events, coop_delta, buyer_delta);
        }
    }

    /// Property 2 (#448): Multi-step sequences mixing dispute flagging,
    /// negotiation-window escalation, party resolution, timeout expiry,
    /// tranche claims/reclaims, and 2-of-3 arbiter panel voting always
    /// preserve token conservation, recipient containment, and purity on
    /// rejected calls.
    #[test]
    fn multi_step_panel_and_dispute_sequences_preserve_invariants(
        total_amount in 10_000i128..=5_000_000,
        adv1 in 500u32..=4_000,
        adv2 in 500u32..=4_000,
        neg_window in 10u64..=5_000,
        ops in prop::collection::vec(arb_seq_op(), 1..20),
    ) {
        let f = RulingFixture::new(total_amount, adv1, adv2, neg_window, neg_window * 2, true);
        f.escrow.lock();
        f.escrow.release_advance_1();

        for op in ops {
            let _ = f.escrow.get_status();
            let before = f.snapshot();
            let mut expect_pure_if_err = true;

            let succeeded = match op {
                SeqOp::Flag(flagger_i, reason_i) => {
                    let flagger = match flagger_i {
                        0 => f.buyer.clone(),
                        1 => f.cooperative.clone(),
                        2 => f.warehouse.clone(),
                        _ => f.bystander_a.clone(),
                    };
                    let reason = ALL_REASONS[usize::from(reason_i) % ALL_REASONS.len()];
                    f.escrow
                        .try_flag_dispute_with_reason(&flagger, &reason)
                        .is_ok_and(|r| r.is_ok())
                }
                SeqOp::Advance(secs) => {
                    expect_pure_if_err = false;
                    let now = f.env.ledger().timestamp();
                    f.env.ledger().set_timestamp(now.saturating_add(secs));
                    true
                }
                SeqOp::Escalate => f.escrow.try_escalate_dispute().is_ok_and(|r| r.is_ok()),
                SeqOp::PartyResolve => f.escrow.try_resolve_dispute().is_ok_and(|r| r.is_ok()),
                SeqOp::ExpireDispute => f
                    .escrow
                    .try_expire_dispute_window()
                    .is_ok_and(|r| r.is_ok()),
                SeqOp::PanelVoteAndRule { votes, coop_bps } => {
                    if let Some(outcome) = panel_majority(votes) {
                        f.escrow
                            .try_arbiter_rule(&outcome, &coop_bps)
                            .is_ok_and(|r| r.is_ok())
                    } else {
                        // Panel deadlocked without quorum -> no on-chain call.
                        false
                    }
                }
                SeqOp::Claim1 => f.escrow.try_claim_advance_1().is_ok_and(|r| r.is_ok()),
                SeqOp::Reclaim1 => f.escrow.try_reclaim_advance_1().is_ok_and(|r| r.is_ok()),
            };

            let after = f.snapshot();
            if !succeeded && expect_pure_if_err {
                prop_assert_eq!(&before, &after, "rejected op {:?} had side effects", op);
            }

            // Global conservation & recipient containment hold after every single step.
            prop_assert_eq!(after.warehouse_bal, 0);
            prop_assert_eq!(after.arbiter_bal, 0);
            prop_assert_eq!(after.bystander_a_bal, 0);
            prop_assert_eq!(after.bystander_b_bal, 0);
            prop_assert!(after.buyer_bal >= 0);
            prop_assert!(after.coop_bal >= 0);
            prop_assert!(after.escrow_bal >= 0);
            prop_assert_eq!(
                after.buyer_bal + after.coop_bal + after.escrow_bal,
                f.initial_total,
                "conservation violated after {:?}",
                op
            );
        }
    }
}

/// Exhaustive #449 matrix test: exercises all 6 × 6 = 36 `(DisputeReason, RulingOutcome)`
/// combinations on-chain and verifies exact acceptance/rejection, error codes,
/// status transitions, and token payouts.
#[test]
fn exhaustive_dispute_reason_by_ruling_outcome_matrix() {
    // 1. Grade is rejected at flag time with the dedicated operator-appeals pointer error,
    //    and allows zero outcomes in the pure predicate.
    for outcome in ALL_OUTCOMES {
        assert!(
            !DisputeReason::Grade.allows_outcome(outcome),
            "Grade must never allow {outcome:?}"
        );
    }
    {
        let f = RulingFixture::new(1_000_000, 1_500, 2_000, 3_600, 7 * 24 * 3_600, true);
        f.drive_stage(0); // Locked
        let before = f.snapshot();
        assert_eq!(
            f.escrow
                .try_flag_dispute_with_reason(&f.buyer, &DisputeReason::Grade),
            Err(Ok(Error::GradeDisputeUseOperatorAppeals))
        );
        let after = f.snapshot();
        assert_eq!(before.commitment, after.commitment);
        assert_eq!(f.escrow.get_status(), Status::Locked);
        assert_eq!(f.escrow.get_dispute_context(), None);
    }

    // 2. Exhaustive 5 × 6 on-chain matrix for all valid dispute reasons.
    let valid_reasons = [
        DisputeReason::NonDelivery,
        DisputeReason::Quantity,
        DisputeReason::CounterpartyConduct,
        DisputeReason::Payment,
        DisputeReason::Other,
    ];

    for reason in valid_reasons {
        for outcome in ALL_OUTCOMES {
            let f = RulingFixture::new(1_000_000, 1_500, 2_000, 3_600, 7 * 24 * 3_600, true);
            // `SettleAsAttested` needs an attestation; everything else is
            // ruled from Locked, with the 350_000 deposit in escrow.
            let attested = outcome == RulingOutcome::SettleAsAttested;
            f.drive_stage(if attested { 7 } else { 0 });
            let escrowed = f.token.balance(&f.escrow_id);
            assert_eq!(escrowed, if attested { 650_000 } else { 350_000 });

            f.escrow.flag_dispute_with_reason(&f.buyer, &reason);
            let ctx = f.escrow.get_dispute_context().unwrap();
            assert_eq!(ctx.reason, reason);
            assert!(!ctx.escalated);

            // Strictly past negotiation window.
            f.env.ledger().set_timestamp(ctx.escalation_deadline + 1);

            let coop_bps = if outcome == RulingOutcome::SplitFunds {
                4_000
            } else {
                0
            };

            let expected_allowed = match (reason, outcome) {
                (
                    DisputeReason::NonDelivery,
                    RulingOutcome::Resume
                    | RulingOutcome::CancelAndRefund
                    | RulingOutcome::ForfeitToBuyer,
                ) => true,
                (
                    DisputeReason::Quantity,
                    RulingOutcome::Resume
                    | RulingOutcome::SplitFunds
                    | RulingOutcome::SettleAsAttested,
                ) => true,
                (
                    DisputeReason::Payment,
                    RulingOutcome::Resume
                    | RulingOutcome::DefaultToCooperative
                    | RulingOutcome::SplitFunds
                    | RulingOutcome::SettleAsAttested,
                ) => true,
                (DisputeReason::CounterpartyConduct, _) => true,
                (
                    DisputeReason::Other,
                    RulingOutcome::Resume
                    | RulingOutcome::CancelAndRefund
                    | RulingOutcome::SplitFunds
                    | RulingOutcome::SettleAsAttested,
                ) => true,
                _ => false,
            };
            assert_eq!(
                reason.allows_outcome(outcome),
                expected_allowed,
                "predicate mismatch for ({reason:?}, {outcome:?})"
            );

            let before = f.snapshot();
            let res = f.escrow.try_arbiter_rule(&outcome, &coop_bps);

            if expected_allowed {
                assert!(
                    res.as_ref().is_ok_and(|inner| inner.is_ok()),
                    "expected ({reason:?}, {outcome:?}) to succeed, got {res:?}"
                );
                assert_eq!(f.escrow.get_dispute_context(), None);
                match outcome {
                    RulingOutcome::Resume => {
                        assert_eq!(f.escrow.get_status(), Status::Locked);
                        assert_eq!(f.token.balance(&f.escrow_id), escrowed);
                        assert_eq!(f.token.balance(&f.cooperative), 0);
                    }
                    RulingOutcome::CancelAndRefund => {
                        assert_eq!(f.escrow.get_status(), Status::Cancelled);
                        assert_eq!(f.token.balance(&f.escrow_id), 0);
                        assert_eq!(f.token.balance(&f.buyer), 1_000_000);
                        assert_eq!(f.token.balance(&f.cooperative), 0);
                    }
                    RulingOutcome::ForfeitToBuyer => {
                        assert_eq!(f.escrow.get_status(), Status::Forfeited);
                        assert_eq!(f.token.balance(&f.escrow_id), 0);
                        assert_eq!(f.token.balance(&f.buyer), 1_000_000);
                        assert_eq!(f.token.balance(&f.cooperative), 0);
                    }
                    RulingOutcome::DefaultToCooperative => {
                        assert_eq!(f.escrow.get_status(), Status::Defaulted);
                        assert_eq!(f.token.balance(&f.escrow_id), 0);
                        assert_eq!(f.token.balance(&f.cooperative), escrowed);
                    }
                    RulingOutcome::SplitFunds => {
                        assert_eq!(f.escrow.get_status(), Status::Settled);
                        assert_eq!(f.token.balance(&f.escrow_id), 0);
                        let expected_coop = escrowed * 4_000 / 10_000;
                        let expected_buyer_back = escrowed - expected_coop;
                        assert_eq!(f.token.balance(&f.cooperative), expected_coop);
                        assert_eq!(
                            f.token.balance(&f.buyer),
                            1_000_000 - escrowed + expected_buyer_back
                        );
                    }
                    RulingOutcome::SettleAsAttested => {
                        assert_eq!(f.escrow.get_status(), Status::Settled);
                        assert_eq!(f.token.balance(&f.escrow_id), 0);
                        assert_eq!(f.token.balance(&f.cooperative), 1_000_000);
                        assert_eq!(f.token.balance(&f.buyer), 0);
                    }
                }
            } else {
                assert_eq!(
                    res,
                    Err(Ok(Error::DisallowedDisputeOutcome)),
                    "expected DisallowedDisputeOutcome for ({reason:?}, {outcome:?})"
                );
                let after = f.snapshot();
                assert_eq!(before.commitment, after.commitment);
                assert_eq!(before.dispute_ctx, after.dispute_ctx);
                assert_eq!(before.buyer_bal, after.buyer_bal);
                assert_eq!(before.coop_bal, after.coop_bal);
                assert_eq!(before.escrow_bal, after.escrow_bal);
            }
        }
    }
}

/// Edge-case coverage for `configure_arbiter`, `arbiter_rule` bps bounds,
/// unconfigured arbiter rejection, and direct `initialize_rollover` guards.
#[test]
fn arbiter_config_and_bps_guard_edge_cases() {
    // 1. Zero negotiation window rejected; double configure rejected.
    let f = RulingFixture::new(1_000_000, 1_500, 2_000, 3_600, 7 * 24 * 3_600, false);
    assert_eq!(f.escrow.get_escalation_config(), None);
    assert_eq!(
        f.escrow
            .try_configure_arbiter(&harvestlock_escrow::EscalationConfig {
                arbiter: f.arbiter.clone(),
                negotiation_window_secs: 0,
            }),
        Err(Ok(Error::InvalidWindow))
    );
    f.escrow
        .configure_arbiter(&harvestlock_escrow::EscalationConfig {
            arbiter: f.arbiter.clone(),
            negotiation_window_secs: 3_600,
        });
    assert_eq!(
        f.escrow
            .try_configure_arbiter(&harvestlock_escrow::EscalationConfig {
                arbiter: f.arbiter.clone(),
                negotiation_window_secs: 7_200,
            }),
        Err(Ok(Error::ArbiterAlreadyConfigured))
    );

    // 2. Unconfigured arbiter cannot escalate or rule.
    let no_arb = RulingFixture::new(1_000_000, 1_500, 2_000, 3_600, 7 * 24 * 3_600, false);
    no_arb.drive_stage(0);
    no_arb.escrow.flag_dispute(&no_arb.buyer, &None, &None);
    no_arb.env.ledger().set_timestamp(100_000);
    assert_eq!(
        no_arb.escrow.try_escalate_dispute(),
        Err(Ok(Error::ArbiterNotConfigured))
    );
    assert_eq!(
        no_arb.escrow.try_arbiter_rule(&RulingOutcome::Resume, &0),
        Err(Ok(Error::ArbiterNotConfigured))
    );

    // 3. Invalid coop_bps values rejected cleanly.
    f.drive_stage(0);
    f.escrow
        .flag_dispute_with_reason(&f.buyer, &DisputeReason::CounterpartyConduct);
    let deadline = f.escrow.get_dispute_context().unwrap().escalation_deadline;
    f.env.ledger().set_timestamp(deadline + 1);

    assert_eq!(
        f.escrow
            .try_arbiter_rule(&RulingOutcome::SplitFunds, &10_001),
        Err(Ok(Error::InvalidBps))
    );
    assert_eq!(
        f.escrow.try_arbiter_rule(&RulingOutcome::Resume, &1),
        Err(Ok(Error::InvalidBps))
    );
    assert_eq!(
        f.escrow
            .try_arbiter_rule(&RulingOutcome::CancelAndRefund, &5_000),
        Err(Ok(Error::InvalidBps))
    );

    // Boundary bps values (0 and 10_000) both work cleanly on SplitFunds.
    f.escrow.arbiter_rule(&RulingOutcome::SplitFunds, &10_000);
    assert_eq!(f.escrow.get_status(), Status::Settled);
    assert_eq!(f.token.balance(&f.cooperative), 350_000);
    assert_eq!(f.token.balance(&f.escrow_id), 0);

    let f0 = RulingFixture::new(1_000_000, 1_500, 2_000, 3_600, 7 * 24 * 3_600, true);
    f0.drive_stage(0);
    f0.escrow
        .flag_dispute_with_reason(&f0.buyer, &DisputeReason::Quantity);
    let d0 = f0.escrow.get_dispute_context().unwrap().escalation_deadline;
    f0.env.ledger().set_timestamp(d0 + 1);
    f0.escrow.arbiter_rule(&RulingOutcome::SplitFunds, &0);
    assert_eq!(f0.escrow.get_status(), Status::Settled);
    assert_eq!(f0.token.balance(&f0.cooperative), 0);
    assert_eq!(f0.token.balance(&f0.buyer), 1_000_000);
    assert_eq!(f0.token.balance(&f0.escrow_id), 0);
}
