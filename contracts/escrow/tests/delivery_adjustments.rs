#[path = "common/mod.rs"]
mod common;

use common::{world, world_with_terms, Terms, World};
use harvestlock_escrow::{Commitment, DataKey, Error, Status};
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::{Address, BytesN};

fn delivered_world(quantity: u32, caller_bounty_bps: u32) -> World {
    let terms = Terms::default()
        .advances(1_500, 2_000)
        .caller_bounty_bps(caller_bounty_bps);
    let w = world_with_terms(terms);
    w.drive_to_remainder_funded();
    w.contract.confirm_delivery(&quantity, &0);
    w
}

fn store_commitment(w: &World, commitment: &Commitment) {
    w.env.as_contract(&w.contract.address, || {
        w.env
            .storage()
            .instance()
            .set(&DataKey::Commitment, commitment);
    });
}

/// True when the invocation that just ran emitted no event from the settlement
/// token, i.e. moved no tokens. `events().all()` only holds the most recent
/// invocation, so call this straight after the call under test.
fn no_token_events(w: &World) -> bool {
    w.env
        .events()
        .all()
        .filter_by_contract(&w.token.address)
        .events()
        .is_empty()
}

fn after_excess_window(w: &World) {
    let c = w.contract.get_commitment();
    w.env
        .ledger()
        .set_timestamp(c.delivery_deadline + c.remainder_window_secs + 1);
}

#[test]
fn reassess_grade_updates_price_and_enforces_state_window_and_grade() {
    let not_delivered = world(1_500, 2_000);
    let evidence = BytesN::from_array(&not_delivered.env, &[7; 32]);
    assert_eq!(
        not_delivered.contract.try_reassess_grade(&1, &evidence),
        Err(Ok(Error::InvalidState))
    );

    let w = delivered_world(1_200, 0);
    let before = w.contract.get_commitment();
    assert_eq!(before.excess_quantity, 200);
    assert_eq!(before.excess_unit_price, 1_000);

    w.env
        .ledger()
        .set_timestamp(before.delivery_deadline + before.remainder_window_secs);
    let evidence = BytesN::from_array(&w.env, &[8; 32]);
    w.contract.reassess_grade(&1, &evidence);
    let reassessed = w.contract.get_commitment();
    assert_eq!(reassessed.grade_index, 1);
    assert_eq!(reassessed.delivered_quantity, 1_200);
    assert_eq!(reassessed.settlement_bps, 9_000);

    let invalid_grade = delivered_world(1_000, 0);
    let evidence = BytesN::from_array(&invalid_grade.env, &[9; 32]);
    assert_eq!(
        invalid_grade.contract.try_reassess_grade(&3, &evidence),
        Err(Ok(Error::GradeIndexOutOfBounds))
    );

    let expired = delivered_world(1_000, 0);
    after_excess_window(&expired);
    let evidence = BytesN::from_array(&expired.env, &[10; 32]);
    assert_eq!(
        expired.contract.try_reassess_grade(&1, &evidence),
        Err(Ok(Error::ReassessmentWindowNotPassed))
    );

    let settled = delivered_world(1_000, 0);
    settled.contract.settle();
    let evidence = BytesN::from_array(&settled.env, &[11; 32]);
    assert_eq!(
        settled.contract.try_reassess_grade(&1, &evidence),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn accept_excess_funds_overdelivery_once_and_checks_status_and_window() {
    let not_delivered = world(1_500, 2_000);
    assert_eq!(
        not_delivered.contract.try_accept_excess(&1),
        Err(Ok(Error::InvalidState))
    );

    let w = delivered_world(1_200, 0);
    w.token_admin.mint(&w.buyer, &200_000);
    let buyer_before = w.token.balance(&w.buyer);
    let escrow_before = w.token.balance(&w.contract.address);
    w.contract.accept_excess(&200);
    assert_eq!(w.token.balance(&w.buyer), buyer_before - 200_000);
    assert_eq!(
        w.token.balance(&w.contract.address),
        escrow_before + 200_000
    );
    assert!(w.contract.get_commitment().excess_funded);
    assert_eq!(
        w.contract.try_accept_excess(&200),
        Err(Ok(Error::ExcessAlreadyFunded))
    );

    let expired = delivered_world(1_200, 0);
    after_excess_window(&expired);
    assert_eq!(
        expired.contract.try_accept_excess(&200),
        Err(Ok(Error::ExcessWindowNotPassed))
    );

    let zero_price_terms = Terms {
        total_amount: 999,
        ..Terms::default().advances(1_500, 2_000)
    };
    let zero_price = world_with_terms(zero_price_terms);
    zero_price.drive_to_remainder_funded();
    zero_price.contract.confirm_delivery(&1_200, &0);
    assert_eq!(zero_price.contract.get_commitment().excess_unit_price, 0);
    zero_price.contract.accept_excess(&200);
    assert!(zero_price.contract.get_commitment().excess_funded);
}

#[test]
fn delivery_records_accumulate_weighted_quantity_and_enforce_bounds() {
    let not_delivered = world(1_500, 2_000);
    assert_eq!(
        not_delivered.contract.try_add_delivery_record(&1, &0),
        Err(Ok(Error::InvalidState))
    );

    let w = delivered_world(1_000, 0);
    w.contract.add_delivery_record(&400, &0);
    w.contract.add_delivery_record(&600, &1);
    let c = w.contract.get_commitment();
    assert_eq!(c.delivery_record_count, 2);
    assert_eq!(c.total_delivered_quantity, 1_000);
    assert_eq!(c.accumulated_grade_bps, 9_400);

    let invalid_grade = delivered_world(1_000, 0);
    assert_eq!(
        invalid_grade.contract.try_add_delivery_record(&100, &3),
        Err(Ok(Error::GradeIndexOutOfBounds))
    );

    let excess_quantity = delivered_world(1_000, 0);
    assert_eq!(
        excess_quantity.contract.try_add_delivery_record(&1_001, &0),
        Err(Ok(Error::ContractedQuantityExceeded))
    );

    let expired = delivered_world(1_000, 0);
    let c = expired.contract.get_commitment();
    expired.env.ledger().set_timestamp(c.delivery_deadline + 1);
    assert_eq!(
        expired.contract.try_add_delivery_record(&1, &0),
        Err(Ok(Error::DeliveryDeadlinePassed))
    );

    let record_limit = delivered_world(1_000, 0);
    let mut c = record_limit.contract.get_commitment();
    c.delivery_record_count = 100;
    store_commitment(&record_limit, &c);
    assert_eq!(
        record_limit.contract.try_add_delivery_record(&1, &0),
        Err(Ok(Error::DeliveryRecordLimitExceeded))
    );
}

#[test]
fn excess_expiry_handles_window_funding_and_bounty_cases() {
    let not_delivered = world(1_500, 2_000);
    assert_eq!(
        not_delivered.contract.try_expire_excess_window(),
        Err(Ok(Error::InvalidState))
    );

    let early = delivered_world(1_200, 0);
    let c = early.contract.get_commitment();
    early
        .env
        .ledger()
        .set_timestamp(c.delivery_deadline + c.remainder_window_secs);
    assert_eq!(
        early.contract.try_expire_excess_window(),
        Err(Ok(Error::ExcessWindowNotPassed))
    );

    let funded = delivered_world(1_200, 0);
    funded.token_admin.mint(&funded.buyer, &200_000);
    funded.contract.accept_excess(&200);
    after_excess_window(&funded);
    assert_eq!(
        funded.contract.try_expire_excess_window(),
        Err(Ok(Error::ExcessAlreadyFunded))
    );

    let expired = delivered_world(1_200, 0);
    after_excess_window(&expired);
    expired.contract.expire_excess_window();
    assert!(!expired.contract.get_commitment().excess_funded);

    let bounty = delivered_world(1_200, 100);
    after_excess_window(&bounty);
    let keeper = Address::generate(&bounty.env);
    assert_eq!(
        bounty
            .contract
            .try_expire_excess_with_bounty(&bounty.contract.address),
        Err(Ok(Error::InvalidBountyRecipient))
    );
    let before = bounty.token.balance(&keeper);
    bounty.contract.expire_excess_with_bounty(&keeper);
    assert_eq!(bounty.token.balance(&keeper) - before, 2);
    assert_eq!(bounty.contract.get_commitment().excess_quantity, 0);
}

#[test]
fn excess_expiry_is_one_shot_and_cannot_drain_the_escrow() {
    // Regression: the permissionless bounty path used to leave the excess in
    // place, so the same keeper could call it again and again.
    let w = delivered_world(1_200, 100);
    after_excess_window(&w);
    let keeper = Address::generate(&w.env);
    let escrow_before = w.token.balance(&w.contract.address);
    w.contract.expire_excess_with_bounty(&keeper);
    for _ in 0..3 {
        assert_eq!(
            w.contract.try_expire_excess_with_bounty(&keeper),
            Err(Ok(Error::InvalidState))
        );
        assert_eq!(
            w.contract.try_expire_excess_window(),
            Err(Ok(Error::InvalidState))
        );
    }
    assert_eq!(w.token.balance(&keeper), 2);
    assert_eq!(w.token.balance(&w.contract.address), escrow_before - 2);
}

#[test]
fn accept_excess_window_closes_inclusively_at_deadline_plus_remainder_window() {
    // The last second of the window still accepts: the guard is
    // `now > delivery_deadline + remainder_window_secs`.
    let w = delivered_world(1_200, 0);
    w.token_admin.mint(&w.buyer, &200_000);
    let c = w.contract.get_commitment();
    assert!(c.remainder_window_secs > 0);
    w.env
        .ledger()
        .set_timestamp(c.delivery_deadline + c.remainder_window_secs);
    w.contract.accept_excess(&200);
    assert!(w.contract.get_commitment().excess_funded);
}

#[test]
fn delivery_record_deadline_is_inclusive() {
    let w = delivered_world(1_000, 0);
    let c = w.contract.get_commitment();
    w.env.ledger().set_timestamp(c.delivery_deadline);
    w.contract.add_delivery_record(&400, &0);
    assert_eq!(w.contract.get_commitment().delivery_record_count, 1);
}

#[test]
fn zero_value_excess_paths_move_no_tokens() {
    // Funding excess at a zero unit price transfers nothing, not a 0 transfer.
    let zero_price_terms = Terms {
        total_amount: 999,
        ..Terms::default().advances(1_500, 2_000)
    };
    let zero_price = world_with_terms(zero_price_terms);
    zero_price.drive_to_remainder_funded();
    zero_price.contract.confirm_delivery(&1_200, &0);
    zero_price.contract.accept_excess(&200);
    assert!(no_token_events(&zero_price));

    // A bounty that rounds to zero pays nothing either.
    let no_bounty = delivered_world(1_200, 0);
    after_excess_window(&no_bounty);
    let keeper = Address::generate(&no_bounty.env);
    no_bounty.contract.expire_excess_with_bounty(&keeper);
    assert!(no_token_events(&no_bounty));
    assert_eq!(no_bounty.token.balance(&keeper), 0);
}
