//! #433 — `get_receivable_view` must agree with what the contract actually pays.
//!
//! The view's promise is a range: whatever happens next, the cooperative will
//! receive at least `min` and at most `max` more than it already has
//! (`settled`). Each stage test therefore builds the same commitment twice,
//! drives one copy to the worst outcome still reachable and the other to the
//! best, and compares real token balances with the bounds — exactly, not just
//! "within range", so a bound that is merely safe but useless also fails.
//! The property test at the end covers the orderings nobody wrote down.

#[path = "common/mod.rs"]
mod common;

use common::{
    advance_time, commitment_terms, mock_oracle, test_meta, world_in_with_terms, Terms, World,
    CONTRACTED_QUANTITY, DELIVERY_WINDOW, REMAINDER_WINDOW, TOTAL_AMOUNT, WINDOW,
};
use harvestlock_escrow::{
    Error, EscrowContract, EscrowContractClient, OracleConfig, Receivable, RiskReason, Status,
};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::{Address, Env, Symbol};

/// 1.0 at the mock oracle's 14 decimals.
const PAR: i128 = 100_000_000_000_000;
const A1: i128 = 150_000;
const A2: i128 = 200_000;

fn env() -> Env {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    env
}

fn new_world(terms: Terms) -> World {
    let env = env();
    let (b, c, w) = (
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
    );
    world_in_with_terms(&env, b, c, w, terms)
}

/// 15% + 20% advances on 1 000 000.
fn deal() -> World {
    new_world(Terms::default().advances(1_500, 2_000))
}

/// The same deal with an oracle attached, quoted at `price`, and a buyer with
/// enough extra balance to pay any top-up these tests produce.
fn fx_deal(denominated_amount: i128, price: i128) -> World {
    let terms = Terms::default().advances(1_500, 2_000);
    fx_deal_with(terms, denominated_amount, price)
}

fn fx_deal_with(terms: Terms, denominated_amount: i128, price: i128) -> World {
    let base = deal();
    let env = base.env.clone();
    let oracle = env.register(mock_oracle::MockOracle, ());
    mock_oracle::MockOracleClient::new(&env, &oracle).set_price(&price, &0);
    base.token_admin.mint(&base.buyer, &(TOTAL_AMOUNT * 10));
    let contract = EscrowContractClient::new(&env, &env.register(EscrowContract, ()));
    contract.initialize(
        &base.buyer,
        &base.cooperative,
        &base.warehouse,
        &base.token.address,
        &commitment_terms(&env, &terms),
        &test_meta(&env),
        &Some(OracleConfig {
            oracle_contract: oracle,
            price_asset: Some(Symbol::new(&env, "NGN")),
            stellar_asset: None,
            max_age_secs: u64::MAX / 2,
            denominated_amount,
            secondary_oracle: None,
            secondary_price_asset: None,
            secondary_stellar_asset: None,
            max_divergence_bps: None,
            twap_records: None,
            twap_window_secs: None,
            fx_floor: None,
            fx_cap: None,
        }),
        &None,
    );
    World { contract, ..base }
}

fn received(s: &World) -> i128 {
    s.token.balance(&s.cooperative)
}

fn has(r: &Receivable, reason: RiskReason) -> bool {
    r.at_risk_reasons.contains(reason)
}

// ---------- drivers ----------

/// Every step of the happy path, in order. `STEPS[..n]` is "stage n".
const STEPS: &[fn(&World)] = &[
    |s| s.contract.lock(),
    |s| s.contract.release_advance_1(),
    |s| s.contract.claim_advance_1(),
    |s| s.contract.mark_checkpoint(),
    |s| s.contract.release_advance_2(),
    |s| s.contract.claim_advance_2(),
    |s| s.contract.ready_for_delivery(),
    |s| s.contract.fund_remainder(),
    // 80% of the quantity at the 90% grade: settlement_bps = 7 200.
    |s| {
        s.contract
            .confirm_delivery(&(CONTRACTED_QUANTITY * 8 / 10), &1)
    },
    |s| s.contract.settle(),
];

fn at_stage(n: usize) -> World {
    let s = deal();
    STEPS[..n].iter().for_each(|step| step(&s));
    s
}

/// Finishes the deal as well as it can still go for the cooperative.
fn finish_best(s: &World) {
    let c = &s.contract;
    let _ = c.try_lock();
    let _ = c.try_release_advance_1();
    let _ = c.try_claim_advance_1();
    let _ = c.try_mark_checkpoint();
    let _ = c.try_release_advance_2();
    let _ = c.try_claim_advance_2();
    let _ = c.try_ready_for_delivery();
    let _ = c.try_fund_remainder();
    let _ = c.try_confirm_delivery(&CONTRACTED_QUANTITY, &0);
    let _ = c.try_reclaim_advance_1();
    let _ = c.try_reclaim_advance_2();
    let _ = c.try_settle();
}

/// Finishes the deal as badly as it can still go for the cooperative: it
/// claims nothing more, and either never delivers or settles short.
fn finish_worst(s: &World) {
    let c = &s.contract;
    advance_time(s, DELIVERY_WINDOW + REMAINDER_WINDOW + WINDOW + 1);
    let _ = c.try_reclaim_on_nondelivery();
    let _ = c.try_reclaim_advance_1();
    let _ = c.try_reclaim_advance_2();
    let _ = c.try_settle();
    if c.get_status() == Status::Draft {
        c.cancel();
    }
}

fn assert_terminal(s: &World) {
    let status = s.contract.get_status();
    assert!(
        matches!(
            status,
            Status::Settled
                | Status::Cancelled
                | Status::Defaulted
                | Status::Forfeited
                | Status::SettledBySplit
        ),
        "driver stopped at {status:?}"
    );
    let r = s.contract.get_receivable_view();
    assert_eq!(
        (r.min, r.max),
        (0, Some(0)),
        "nothing is owed after {status:?}"
    );
    assert_eq!(r.settled, received(s), "settled amount after {status:?}");
    assert!(r.at_risk_reasons.is_empty());
}

// ---------- lifecycle ----------

#[test]
fn bounds_equal_the_worst_and_best_real_payout_at_every_stage() {
    for stage in 0..=STEPS.len() {
        let (worst, best) = (at_stage(stage), at_stage(stage));
        let r = worst.contract.get_receivable_view();
        let before = received(&worst);
        assert_eq!(r.settled, before, "settled at stage {stage}");

        finish_worst(&worst);
        finish_best(&best);
        assert_eq!(r.min, received(&worst) - before, "min at stage {stage}");
        assert_eq!(
            r.max,
            Some(received(&best) - before),
            "max at stage {stage}"
        );
        assert_terminal(&worst);
        assert_terminal(&best);
    }
}

#[test]
fn an_attested_delivery_fixes_the_amount_once_both_advances_are_resolved() {
    let s = at_stage(9);
    let r = s.contract.get_receivable_view();
    assert_eq!(r.settled, A1 + A2);
    // 72% of 1 000 000, less the advances already claimed.
    assert_eq!((r.min, r.max), (370_000, Some(370_000)));
    assert!(r.at_risk_reasons.is_empty());
    assert_eq!(r.assigned_to, None);
}

#[test]
fn a_claimed_advance_is_never_clawed_back_by_a_worthless_delivery() {
    let s = at_stage(8);
    s.contract.confirm_delivery(&0, &0);
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max, r.settled), (0, Some(0), A1 + A2));
    s.contract.settle();
    assert_terminal(&s);
}

#[test]
fn unclaimed_advances_at_delivery_widen_the_range_until_they_resolve() {
    let build = || {
        let s = deal();
        for step in [0, 1, 3, 4, 6, 7] {
            STEPS[step](&s);
        }
        // Worth 10% of the deal: less than either advance on its own.
        s.contract.confirm_delivery(&(CONTRACTED_QUANTITY / 10), &0);
        s
    };
    let (worst, best) = (build(), build());
    let r = worst.contract.get_receivable_view();
    assert!(has(&r, RiskReason::AdvanceUnresolved));
    finish_worst(&worst);
    finish_best(&best);
    assert_eq!((r.min, received(&worst)), (100_000, 100_000));
    assert_eq!((r.max, received(&best)), (Some(A1 + A2), A1 + A2));
}

#[test]
fn a_lapsed_advance_no_longer_counts_towards_the_best_case_settlement() {
    let build = || {
        let s = deal();
        STEPS[0](&s);
        STEPS[1](&s);
        advance_time(&s, WINDOW + 1);
        for step in [3, 4, 5, 6, 7] {
            STEPS[step](&s);
        }
        s
    };
    let (view, best) = (build(), build());
    let r = view.contract.get_receivable_view();
    assert_eq!(r.settled, A2);
    finish_best(&best);
    assert_eq!(r.max, Some(received(&best) - A2));
    assert_eq!(received(&best), TOTAL_AMOUNT - A1);
}

#[test]
fn a_buyer_default_is_worth_the_unclaimed_deposit() {
    let s = deal();
    for step in [0, 1, 2, 3, 4, 6] {
        STEPS[step](&s);
    }
    advance_time(&s, REMAINDER_WINDOW + 1);
    // Too late to fund, so the only way left for the cooperative to be paid
    // is the default sweep of what `lock` escrowed.
    let r = s.contract.get_receivable_view();
    assert!(has(&r, RiskReason::RemainderUnfunded));
    assert_eq!((r.min, r.max, r.settled), (0, Some(A2), A1));
    s.contract.expire_remainder_window();
    assert_eq!(received(&s), A1 + A2);
    assert_terminal(&s);
}

#[test]
fn past_the_delivery_deadline_only_the_deposit_is_still_reachable() {
    let build = || {
        let s = at_stage(3);
        advance_time(&s, DELIVERY_WINDOW + 1);
        s
    };
    let (view, best) = (build(), build());
    let r = view.contract.get_receivable_view();
    assert!(has(&r, RiskReason::DeliveryOverdue));
    for step in [3, 4, 5, 6] {
        STEPS[step](&best);
    }
    advance_time(&best, REMAINDER_WINDOW + 1);
    best.contract.expire_remainder_window();
    assert_eq!(r.max, Some(received(&best) - A1));
    assert_eq!(r.max, Some(A2));
}

#[test]
fn a_draft_that_can_no_longer_be_locked_is_worth_nothing() {
    let s = deal();
    advance_time(&s, DELIVERY_WINDOW + 1);
    assert_eq!(
        s.contract.try_lock(),
        Err(Ok(Error::LockAfterDeliveryDeadline))
    );
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max, r.settled), (0, Some(0), 0));
}

#[test]
fn a_fully_prepaid_deal_has_no_buyer_default_to_wait_for() {
    let s = new_world(Terms::default().advances(5_000, 5_000));
    for step in [0, 1, 2, 3, 4, 6] {
        STEPS[step](&s);
    }
    let r = s.contract.get_receivable_view();
    assert!(!has(&r, RiskReason::RemainderUnfunded));
    assert_eq!((r.max, r.settled), (Some(500_000), 500_000));
    advance_time(&s, DELIVERY_WINDOW + 1);
    // No remainder means no default, and the window to claim has closed.
    assert_eq!(s.contract.get_receivable_view().max, Some(0));
}

#[test]
fn a_dispute_widens_the_range_to_every_split_of_the_escrow() {
    for stage in 1..=9 {
        let build = || {
            let s = at_stage(stage);
            s.contract.flag_dispute(&s.buyer, &None, &None);
            s
        };
        let (none, all) = (build(), build());
        let before = at_stage(stage).contract.get_receivable_view();
        let during = none.contract.get_receivable_view();
        let held = none.token.balance(&none.contract.address);
        assert!(has(&during, RiskReason::Disputed));
        assert!(!has(&before, RiskReason::Disputed));
        assert_eq!(during.settled, before.settled, "stage {stage}");
        assert_eq!(during.min, 0, "stage {stage}");
        // Resuming keeps the old best case reachable; a split adds the escrow.
        assert_eq!(during.max, before.max.max(Some(held)), "stage {stage}");

        none.contract.resolve_dispute_split(&0);
        assert_eq!(received(&none), during.settled, "stage {stage}");
        assert_terminal(&none);
        all.contract.resolve_dispute_split(&10_000);
        assert_eq!(received(&all), during.settled + held, "stage {stage}");
        assert_terminal(&all);
    }
}

#[test]
fn a_split_of_a_worthless_delivery_can_still_pay_the_whole_escrow() {
    let s = at_stage(8);
    s.contract.confirm_delivery(&0, &0);
    assert_eq!(s.contract.get_receivable_view().max, Some(0));
    s.contract.flag_dispute(&s.buyer, &None, &None);
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max), (0, Some(TOTAL_AMOUNT - A1 - A2)));
    s.contract.resolve_dispute_split(&10_000);
    assert_eq!(received(&s), TOTAL_AMOUNT);
    assert_terminal(&s);
}

#[test]
fn an_advance_the_buyer_took_back_is_not_there_to_split() {
    let s = deal();
    STEPS[0](&s);
    STEPS[1](&s);
    advance_time(&s, WINDOW + 1);
    s.contract.reclaim_advance_1();
    advance_time(&s, DELIVERY_WINDOW);
    s.contract.flag_dispute(&s.buyer, &None, &None);
    assert_eq!(s.contract.get_receivable_view().max, Some(A2));
    s.contract.resolve_dispute_split(&10_000);
    assert_eq!(received(&s), A2);
    assert_terminal(&s);
}

#[test]
fn a_paid_fx_top_up_is_part_of_what_a_split_divides() {
    let s = fx_deal(TOTAL_AMOUNT * 2, PAR);
    STEPS[..8].iter().for_each(|step| step(&s));
    // 60% of the crop, worth 1 200 000 at the new rate.
    s.contract
        .confirm_delivery(&(CONTRACTED_QUANTITY * 6 / 10), &0);
    s.contract.resolve_fx_shortfall();
    s.contract.fund_fx_shortfall();
    s.contract.flag_dispute(&s.buyer, &None, &None);
    let held = s.token.balance(&s.contract.address);
    assert!(held > TOTAL_AMOUNT - A1 - A2, "the top-up is in escrow");
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max), (0, Some(held)));
    s.contract.resolve_dispute_split(&10_000);
    assert_eq!(received(&s), A1 + A2 + held);
    assert_terminal(&s);
}

// ---------- advances the buyer took back ----------

/// Advance 1 goes unclaimed and back to the buyer; everything else up to and
/// including `stage` follows the happy path.
fn reclaimed_then(s: World, stage: usize) -> World {
    STEPS[0](&s);
    STEPS[1](&s);
    advance_time(&s, WINDOW + 1);
    s.contract.reclaim_advance_1();
    STEPS[3..stage].iter().for_each(|step| step(&s));
    s
}

#[test]
fn a_reclaimed_advance_lowers_every_later_payout() {
    // A full delivery.
    let s = reclaimed_then(deal(), 8);
    assert_eq!(
        s.contract.get_receivable_view().max,
        Some(TOTAL_AMOUNT - A1 - A2)
    );
    s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    s.contract.settle();
    assert_eq!(received(&s), TOTAL_AMOUNT - A1);
    assert_terminal(&s);

    // The buyer never funds the remainder.
    let s = reclaimed_then(deal(), 7);
    advance_time(&s, REMAINDER_WINDOW + 1);
    assert_eq!(s.contract.get_receivable_view().max, Some(0));
    s.contract.expire_remainder_window();
    assert_eq!(received(&s), A2);
    assert_terminal(&s);

    // The buyer never funds the FX top-up.
    let s = reclaimed_then(fx_deal(TOTAL_AMOUNT * 2, PAR), 8);
    s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    s.contract.resolve_fx_shortfall();
    advance_time(&s, REMAINDER_WINDOW + 1);
    s.contract.expire_fx_shortfall_window();
    assert_eq!(received(&s), TOTAL_AMOUNT - A1);
    assert_terminal(&s);
}

#[test]
fn a_lapsed_advance_is_out_of_reach_after_a_full_delivery() {
    let s = deal();
    STEPS[0](&s);
    STEPS[1](&s);
    advance_time(&s, WINDOW + 1);
    STEPS[3..8].iter().for_each(|step| step(&s));
    s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    let r = s.contract.get_receivable_view();
    let owed = TOTAL_AMOUNT - A1 - A2;
    assert_eq!((r.min, r.max, r.settled), (owed, Some(owed), A2));
    s.contract.reclaim_advance_1();
    s.contract.settle();
    assert_eq!(received(&s), A2 + owed);
}

#[test]
fn an_advance_still_open_is_at_risk_after_a_full_delivery() {
    let s = at_stage(5);
    STEPS[6](&s);
    STEPS[7](&s);
    s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    let r = s.contract.get_receivable_view();
    let owed = TOTAL_AMOUNT - A1;
    assert_eq!((r.min, r.max, r.settled), (owed - A2, Some(owed), A1));
    advance_time(&s, WINDOW + 1);
    s.contract.reclaim_advance_2();
    s.contract.settle();
    assert_eq!(received(&s), A1 + r.min);
}

#[test]
fn an_overdue_funded_deal_is_worth_only_the_advance_still_open() {
    let s = deal();
    // Advance 1 lapses; advance 2 opens just before the delivery deadline.
    STEPS[0](&s);
    STEPS[1](&s);
    advance_time(&s, DELIVERY_WINDOW - 1);
    for step in [3, 4, 6, 7] {
        STEPS[step](&s);
    }
    advance_time(&s, 2);
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max, r.settled), (0, Some(A2), 0));
    s.contract.claim_advance_2();
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max, r.settled), (0, Some(0), A2));
}

#[test]
fn a_claimed_advance_does_not_reduce_one_still_open() {
    let s = at_stage(3);
    advance_time(&s, DELIVERY_WINDOW - 1);
    for step in [3, 4, 6, 7] {
        STEPS[step](&s);
    }
    advance_time(&s, 2);
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max, r.settled), (0, Some(A2), A1));
}

#[test]
fn a_fully_prepaid_deal_never_waits_for_a_remainder() {
    let s = new_world(Terms::default().advances(5_000, 5_000));
    assert!(!has(
        &s.contract.get_receivable_view(),
        RiskReason::RemainderUnfunded
    ));
    STEPS[0](&s);
    STEPS[1](&s);
    advance_time(&s, DELIVERY_WINDOW + 1);
    // Advance 1 lapsed and no default can sweep it, so only advance 2 is left.
    assert_eq!(s.contract.get_receivable_view().max, Some(500_000));
}

// ---------- exact deadlines ----------

#[test]
fn the_delivery_deadline_itself_is_still_in_time() {
    let s = at_stage(8);
    let deadline = s.contract.get_commitment().delivery_deadline;
    common::set_time(&s, deadline);
    let r = s.contract.get_receivable_view();
    assert!(!has(&r, RiskReason::DeliveryOverdue));
    assert_eq!(r.max, Some(TOTAL_AMOUNT - A1 - A2));
    common::set_time(&s, deadline + 1);
    let r = s.contract.get_receivable_view();
    assert!(has(&r, RiskReason::DeliveryOverdue));
    assert_eq!(r.max, Some(0));
}

#[test]
fn risk_reasons_follow_the_lifecycle() {
    use RiskReason::{AdvanceUnresolved, DeliveryUnconfirmed, NotFunded, RemainderUnfunded};
    let expected: [&[RiskReason]; 11] = [
        &[
            NotFunded,
            AdvanceUnresolved,
            RemainderUnfunded,
            DeliveryUnconfirmed,
        ],
        &[AdvanceUnresolved, RemainderUnfunded, DeliveryUnconfirmed],
        &[AdvanceUnresolved, RemainderUnfunded, DeliveryUnconfirmed],
        &[AdvanceUnresolved, RemainderUnfunded, DeliveryUnconfirmed],
        &[AdvanceUnresolved, RemainderUnfunded, DeliveryUnconfirmed],
        &[AdvanceUnresolved, RemainderUnfunded, DeliveryUnconfirmed],
        &[RemainderUnfunded, DeliveryUnconfirmed],
        &[RemainderUnfunded, DeliveryUnconfirmed],
        &[DeliveryUnconfirmed],
        &[],
        &[],
    ];
    for (stage, want) in expected.iter().enumerate() {
        let got: Vec<RiskReason> = at_stage(stage)
            .contract
            .get_receivable_view()
            .at_risk_reasons
            .iter()
            .collect();
        assert_eq!(&got, want, "stage {stage}");
    }
}

#[test]
fn get_receivable_before_initialize_is_refused() {
    let env = env();
    let contract = EscrowContractClient::new(&env, &env.register(EscrowContract, ()));
    assert_eq!(
        contract.try_get_receivable_view(),
        Err(Ok(Error::NotInitialized))
    );
}

// ---------- FX ----------

#[test]
fn an_unresolved_fx_rate_leaves_the_best_case_open() {
    let s = fx_deal(TOTAL_AMOUNT * 2, PAR);
    let r = s.contract.get_receivable_view();
    assert_eq!(r.max, None, "a top-up has no ceiling the contract can know");
    assert!(has(&r, RiskReason::FxUnresolved));
    STEPS[..9].iter().for_each(|step| step(&s));
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max, r.settled), (0, None, A1 + A2));
}

#[test]
fn an_fx_shortfall_is_worth_the_escrow_at_worst_and_the_top_up_at_best() {
    let build = || {
        let s = fx_deal(TOTAL_AMOUNT * 2, PAR);
        STEPS[..8].iter().for_each(|step| step(&s));
        s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
        s.contract.resolve_fx_shortfall();
        s
    };
    let (worst, best) = (build(), build());
    let r = worst.contract.get_receivable_view();
    assert!(has(&r, RiskReason::FxShortfallUnfunded));

    advance_time(&worst, REMAINDER_WINDOW + 1);
    let lapsed = worst.contract.get_receivable_view();
    assert_eq!(lapsed.max, Some(lapsed.min), "too late to pay the top-up");
    worst.contract.expire_fx_shortfall_window();
    best.contract.fund_fx_shortfall();
    let funded = best.contract.get_receivable_view();
    assert_eq!(funded.max, Some(funded.min));
    assert!(funded.at_risk_reasons.is_empty());
    best.contract.settle();

    assert_eq!(r.min, received(&worst) - A1 - A2);
    assert_eq!(r.max, Some(received(&best) - A1 - A2));
    assert_eq!(received(&best), TOTAL_AMOUNT * 2);
    assert_terminal(&worst);
    assert_terminal(&best);
}

#[test]
fn a_resolved_rate_without_a_shortfall_is_exact() {
    let s = fx_deal(TOTAL_AMOUNT / 2, PAR);
    STEPS[..8].iter().for_each(|step| step(&s));
    s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    s.contract.resolve_fx_shortfall();
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max), (150_000, Some(150_000)));
    s.contract.settle();
    assert_eq!(received(&s), 500_000);
    assert_terminal(&s);
}

#[test]
fn the_fx_top_up_can_still_be_paid_at_its_deadline() {
    let s = fx_deal(TOTAL_AMOUNT * 2, PAR);
    STEPS[..8].iter().for_each(|step| step(&s));
    s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    s.contract.resolve_fx_shortfall();
    common::set_time(&s, s.contract.get_commitment().fx_shortfall_deadline);
    let r = s.contract.get_receivable_view();
    assert_eq!(r.max, Some(TOTAL_AMOUNT * 2 - A1 - A2));
    s.contract.fund_fx_shortfall();
}

#[test]
fn an_unresolved_rate_does_not_matter_when_nothing_is_owed() {
    // A worthless delivery: no rate turns zero into a payment.
    let s = fx_deal(TOTAL_AMOUNT * 2, PAR);
    STEPS[..8].iter().for_each(|step| step(&s));
    s.contract.confirm_delivery(&0, &0);
    let r = s.contract.get_receivable_view();
    assert_eq!((r.min, r.max), (0, Some(0)));
    s.contract.resolve_fx_shortfall();
    s.contract.settle();
    assert_eq!(received(&s), A1 + A2);

    // The same before delivery, when every agreed grade is worth nothing.
    let s = fx_deal_with(
        Terms {
            grade_price_bps: [0; 3],
            ..Terms::default().advances(1_500, 2_000)
        },
        TOTAL_AMOUNT * 2,
        PAR,
    );
    assert_eq!(s.contract.get_receivable_view().max, Some(A1 + A2));
}

// ---------- every ordering ----------

#[derive(Clone, Copy, Debug)]
enum Op {
    Step(usize),
    Reclaim1,
    Reclaim2,
    Deliver(u32, u32),
    Forfeit,
    Default,
    Cancel,
    Dispute,
    Resume,
    Split(u32),
    Wait(u64),
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    let op = prop_oneof![
        12 => (0usize..10).prop_map(Op::Step),
        1 => Just(Op::Reclaim1),
        1 => Just(Op::Reclaim2),
        2 => (0u32..1_500, 0u32..3).prop_map(|(q, g)| Op::Deliver(q, g)),
        1 => Just(Op::Forfeit),
        1 => Just(Op::Default),
        1 => Just(Op::Cancel),
        1 => Just(Op::Dispute),
        1 => Just(Op::Resume),
        1 => (0u32..=10_000).prop_map(Op::Split),
        3 => prop_oneof![Just(WINDOW), Just(WINDOW + 1), Just(DELIVERY_WINDOW)].prop_map(Op::Wait),
    ];
    // A walk along the happy path with random detours reaches the late
    // stages often; fully random sequences almost never would.
    prop::collection::vec(prop::collection::vec(op, 0..3), STEPS.len()).prop_map(|detours| {
        detours
            .into_iter()
            .enumerate()
            .flat_map(|(i, mut d)| {
                d.push(Op::Step(i));
                d
            })
            .collect()
    })
}

fn apply(s: &World, op: Op) {
    let c = &s.contract;
    match op {
        Op::Step(0) => drop(c.try_lock()),
        Op::Step(1) => drop(c.try_release_advance_1()),
        Op::Step(2) => drop(c.try_claim_advance_1()),
        Op::Step(3) => drop(c.try_mark_checkpoint()),
        Op::Step(4) => drop(c.try_release_advance_2()),
        Op::Step(5) => drop(c.try_claim_advance_2()),
        Op::Step(6) => drop(c.try_ready_for_delivery()),
        Op::Step(7) => drop(c.try_fund_remainder()),
        Op::Step(8) => drop(c.try_confirm_delivery(&800, &1)),
        Op::Step(_) => drop(c.try_settle()),
        Op::Reclaim1 => drop(c.try_reclaim_advance_1()),
        Op::Reclaim2 => drop(c.try_reclaim_advance_2()),
        Op::Deliver(q, g) => drop(c.try_confirm_delivery(&q, &g)),
        Op::Forfeit => drop(c.try_reclaim_on_nondelivery()),
        Op::Default => drop(c.try_expire_remainder_window()),
        Op::Cancel => drop(c.try_cancel()),
        Op::Dispute => drop(c.try_flag_dispute(&s.buyer, &None, &None)),
        Op::Resume => drop(c.try_resolve_dispute()),
        Op::Split(bps) => drop(c.try_resolve_dispute_split(&bps)),
        Op::Wait(secs) => advance_time(s, secs),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever order calls arrive in, `settled` is what the cooperative has
    /// been paid, and no later payment ever leaves an earlier range. A split
    /// is the exception the view documents: it is bound only by the ranges
    /// advertised since the dispute it ended was flagged.
    #[test]
    fn no_payout_ever_leaves_an_advertised_range(
        ops in ops(),
        a1 in 0u32..=5_000,
        a2 in 0u32..=5_000,
        total in 1i128..=TOTAL_AMOUNT,
    ) {
        let mut terms = Terms::default().advances(a1, a2);
        terms.total_amount = total;
        let s = new_world(terms);
        let mut seen = std::vec![s.contract.get_receivable_view()];
        let mut before_dispute = 0;
        for op in ops {
            let was_disputed = s.contract.get_status() == Status::Disputed;
            apply(&s, op);
            let r = s.contract.get_receivable_view();
            if !was_disputed && has(&r, RiskReason::Disputed) {
                before_dispute = seen.len();
            }
            prop_assert_eq!(r.settled, received(&s), "after {:?}", op);
            seen.push(r);
        }
        let status = s.contract.get_status();
        let finished = matches!(
            status,
            Status::Settled
                | Status::Cancelled
                | Status::Defaulted
                | Status::Forfeited
                | Status::SettledBySplit
        );
        if status == Status::SettledBySplit {
            seen.drain(..before_dispute);
        }
        let paid = received(&s);
        for r in seen {
            let later = paid - r.settled;
            prop_assert!(later <= r.max.unwrap(), "{later} paid after {r:?}");
            if finished {
                prop_assert!(later >= r.min, "only {later} paid after {r:?}");
            }
            if r.at_risk_reasons.is_empty() {
                prop_assert_eq!(Some(r.min), r.max);
            }
        }
    }
}
