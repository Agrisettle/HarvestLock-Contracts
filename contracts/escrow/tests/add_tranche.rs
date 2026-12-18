//! #440 — consented extra advance tranche added mid-season.
//!
//! `add_tranche(bps, claim_window_secs)` is buyer + cooperative authorized,
//! funds the new tranche from the buyer in the same call, opens its claim
//! window immediately, and is bounded by `MAX_TRANCHES`. Settlement must
//! account for every added tranche, resolved either by claim or by reclaim.

#[path = "common/mod.rs"]
mod common;

use common::{world, World, CONTRACTED_QUANTITY, WINDOW};
use harvestlock_escrow::{Error, MAX_TRANCHES};

fn added(w: &World, bps: u32) -> u32 {
    w.contract.add_tranche(&bps, &WINDOW)
}

#[test]
fn add_tranche_funds_escrow_and_opens_a_window() {
    let w = world(1_500, 2_000);
    w.contract.lock();
    let buyer_before = w.token.balance(&w.buyer);
    let escrow_before = w.token.balance(&w.contract.address);
    let now = w.now();

    let index = w.contract.add_tranche(&500, &WINDOW);

    assert_eq!(index, 3);
    let amount = w.bps(500);
    assert_eq!(w.token.balance(&w.buyer), buyer_before - amount);
    assert_eq!(w.token.balance(&w.contract.address), escrow_before + amount);

    let view = w.contract.get_commitment_view();
    assert_eq!(view.tranches.extra.len(), 1);
    let extra = view.tranches.extra.get(0).unwrap();
    assert_eq!(extra.bps, 500);
    assert_eq!(extra.deadline, now + WINDOW);
    assert!(!extra.claimed);
    assert!(!extra.expired);
}

#[test]
fn claim_advance_pays_an_extra_tranche_and_prevents_double_claim() {
    let w = world(1_500, 2_000);
    w.contract.lock();
    added(&w, 500);
    let coop_before = w.token.balance(&w.cooperative);

    w.contract.claim_advance(&3);

    assert_eq!(w.token.balance(&w.cooperative), coop_before + w.bps(500));
    assert_eq!(
        w.contract.try_claim_advance(&3),
        Err(Ok(Error::AlreadyClaimed))
    );
    assert!(
        w.contract
            .get_commitment_view()
            .tranches
            .extra
            .get(0)
            .unwrap()
            .claimed
    );
}

#[test]
fn reclaim_advance_refunds_an_expired_extra_tranche() {
    let w = world(1_500, 2_000);
    w.contract.lock();
    let deadline = w.now() + WINDOW;
    added(&w, 500);
    w.set_time(deadline);
    assert_eq!(
        w.contract.try_reclaim_advance(&3),
        Err(Ok(Error::ClaimWindowNotPassed))
    );
    w.set_time(deadline + 1);
    let buyer_before = w.token.balance(&w.buyer);

    w.contract.reclaim_advance(&3);

    assert_eq!(w.token.balance(&w.buyer), buyer_before + w.bps(500));
    assert_eq!(
        w.contract.try_reclaim_advance(&3),
        Err(Ok(Error::AlreadyExpired))
    );
    assert_eq!(
        w.contract.try_claim_advance(&3),
        Err(Ok(Error::AlreadyExpired))
    );
}

#[test]
fn validation_rejects_bad_arguments_and_inactive_states() {
    let w = world(1_500, 2_000);
    assert_eq!(
        w.contract.try_add_tranche(&500, &WINDOW),
        Err(Ok(Error::InvalidState))
    );

    w.contract.lock();
    assert_eq!(
        w.contract.try_add_tranche(&0, &WINDOW),
        Err(Ok(Error::InvalidBps))
    );
    assert_eq!(
        w.contract.try_add_tranche(&6_501, &WINDOW),
        Err(Ok(Error::InvalidBps))
    );
    assert_eq!(
        w.contract.try_add_tranche(&500, &0),
        Err(Ok(Error::InvalidWindow))
    );
    assert_eq!(
        w.contract.try_claim_advance(&0),
        Err(Ok(Error::InvalidTranche))
    );
    assert_eq!(
        w.contract.try_claim_advance(&99),
        Err(Ok(Error::InvalidTranche))
    );
    assert_eq!(
        w.contract.try_reclaim_advance(&3),
        Err(Ok(Error::InvalidTranche))
    );
}

#[test]
fn tranche_count_is_bounded() {
    let w = world(1_500, 2_000);
    w.contract.lock();
    for _ in 2..MAX_TRANCHES {
        added(&w, 100);
    }
    assert_eq!(w.contract.get_commitment_view().tranches.extra.len(), 2);
    assert_eq!(
        w.contract.try_add_tranche(&100, &WINDOW),
        Err(Ok(Error::TrancheCapReached))
    );
}

#[test]
fn settlement_accounts_for_every_resolved_extra_tranche() {
    let w = world(1_500, 2_000);
    w.contract.lock();
    // 5% + 5% extra: total advances are now 45% of total_amount.
    assert_eq!(added(&w, 500), 3);
    assert_eq!(added(&w, 500), 4);

    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();
    w.contract.ready_for_delivery();

    // The remainder excludes both extra tranches already funded by add_tranche.
    assert!(!w.contract.get_commitment().remainder_funded);
    let buyer_before_remainder = w.token.balance(&w.buyer);
    w.contract.fund_remainder();
    assert_eq!(
        w.token.balance(&w.buyer),
        buyer_before_remainder - (w.total_amount - w.bps(4_500))
    );

    // Extra tranche 3 is claimed inside its window; extra tranche 4 lapses
    // and the buyer reclaims it after the deadline.
    w.contract.claim_advance(&3);
    w.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    assert_eq!(w.contract.try_settle(), Err(Ok(Error::TrancheUnresolved)));

    w.advance(WINDOW + 1);
    w.contract.reclaim_advance(&4);
    w.contract.settle();

    // Coop received tranche1 1500 + tranche2 2000 + extra3 500 = 4000 bps
    // from advances, plus the remaining settlement balance (5500 bps), while
    // the buyer recovered extra4's 500 bps.
    let coop_advances = w.bps(1_500) + w.bps(2_000) + w.bps(500);
    let coop_settlement = w.bps(5_500);
    assert_eq!(
        w.token.balance(&w.cooperative),
        coop_advances + coop_settlement
    );
    assert_eq!(w.token.balance(&w.buyer), w.bps(500));
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn adding_the_last_tranche_stays_within_the_tx_budget() {
    let w = world(1_500, 2_000);
    w.contract.lock();
    // One extra is already present; the measured call adds the last slot.
    added(&w, 100);

    w.env.cost_estimate().budget().reset_default();
    let index = w.contract.add_tranche(&100, &WINDOW);
    let budget = w.env.cost_estimate().budget();

    assert_eq!(index, MAX_TRANCHES);
    assert!(
        budget.cpu_instruction_cost() < 400_000_000,
        "add_tranche at the cap exceeded the transaction CPU budget: {}",
        budget.cpu_instruction_cost()
    );
    assert!(
        budget.memory_bytes_cost() < 40 * 1024 * 1024,
        "add_tranche at the cap exceeded the transaction memory budget: {}",
        budget.memory_bytes_cost()
    );
    assert_eq!(
        w.contract.try_add_tranche(&100, &WINDOW),
        Err(Ok(Error::TrancheCapReached))
    );
}
