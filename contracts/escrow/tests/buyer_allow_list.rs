//! #434 — moving the buyer position with the cooperative's approval on
//! record instead of its live signature.
//!
//! `transfer_buyer` is `reassign_buyer` with one signature replaced: the
//! cooperative approves a counterparty in advance, and the outgoing and
//! incoming buyers complete the transfer themselves.

#[path = "common/mod.rs"]
mod common;

use common::{
    advance_time, advance_to_remainder_funded, mock_invoke, world_in, World, REMAINDER_WINDOW,
    WINDOW,
};
use harvestlock_escrow::{DataKey, Error, Status};
use soroban_sdk::testutils::storage::Persistent as _;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, MockAuth};
use soroban_sdk::{Address, Env, IntoVal, Val, Vec};

/// The default deal, without writing a ledger snapshot per test.
fn world() -> World {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    let [buyer, cooperative, warehouse] = core::array::from_fn(|_| Address::generate(&env));
    world_in(&env, buyer, cooperative, warehouse, 1_500, 1_500, WINDOW)
}

fn approved(s: &World) -> Address {
    let candidate = Address::generate(&s.env);
    s.contract.set_buyer_approval(&candidate, &true);
    candidate
}

/// Calls `transfer_buyer(to)` with exactly `signers` authorizing it.
fn transfer_signed_by(s: &World, to: &Address, signers: &[&Address]) -> bool {
    let args: Vec<Val> = (to.clone(),).into_val(&s.env);
    let invoke = mock_invoke(&s.contract.address, "transfer_buyer", args);
    let auths: std::vec::Vec<MockAuth> = signers
        .iter()
        .map(|address| MockAuth {
            address,
            invoke: &invoke,
        })
        .collect();
    s.env.mock_auths(&auths);
    let moved = s.contract.try_transfer_buyer(to).is_ok();
    s.env.mock_all_auths();
    moved
}

#[test]
fn an_approved_buyer_takes_the_position_without_the_cooperative_signing() {
    let s = world();
    let next = approved(&s);
    assert!(transfer_signed_by(&s, &next, &[&s.buyer, &next]));
    assert_eq!(s.contract.get_commitment().buyer, next);
}

#[test]
fn an_address_the_cooperative_never_approved_is_refused() {
    let s = world();
    let stranger = Address::generate(&s.env);
    assert!(!s.contract.is_buyer_approved(&stranger));
    assert_eq!(
        s.contract.try_transfer_buyer(&stranger),
        Err(Ok(Error::BuyerNotApproved))
    );
    assert_eq!(s.contract.get_commitment().buyer, s.buyer);
}

#[test]
fn an_approval_is_kept_for_the_network_maximum() {
    let s = world();
    let key = DataKey::ApprovedBuyer(approved(&s));
    let (ttl, max_ttl) = s.env.as_contract(&s.contract.address, || {
        let storage = s.env.storage();
        (storage.persistent().get_ttl(&key), storage.max_ttl())
    });
    assert_eq!(ttl, max_ttl);
}

#[test]
fn a_revoked_approval_stops_the_transfer() {
    let s = world();
    let next = approved(&s);
    assert!(s.contract.is_buyer_approved(&next));
    s.contract.set_buyer_approval(&next, &false);
    assert!(!s.contract.is_buyer_approved(&next));
    assert_eq!(
        s.contract.try_transfer_buyer(&next),
        Err(Ok(Error::BuyerNotApproved))
    );
}

#[test]
fn only_the_cooperative_decides_who_is_approved() {
    let s = world();
    let candidate = Address::generate(&s.env);
    let args: Vec<Val> = (candidate.clone(), true).into_val(&s.env);
    let invoke = mock_invoke(&s.contract.address, "set_buyer_approval", args);
    for (signer, allowed) in [
        (&s.buyer, false),
        (&candidate, false),
        (&s.cooperative, true),
    ] {
        s.env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &invoke,
        }]);
        let result = s.contract.try_set_buyer_approval(&candidate, &true);
        assert_eq!(result.is_ok(), allowed);
    }
}

#[test]
fn neither_side_can_be_moved_without_its_own_signature() {
    let s = world();
    let next = approved(&s);
    assert!(!transfer_signed_by(&s, &next, &[&s.buyer]), "incoming");
    assert!(!transfer_signed_by(&s, &next, &[&next]), "outgoing");
    assert!(
        !transfer_signed_by(&s, &next, &[&s.cooperative, &next]),
        "the cooperative cannot sell the buyer's position"
    );
}

#[test]
fn approval_does_not_replace_the_three_signature_route() {
    let s = world();
    let next = Address::generate(&s.env);
    s.contract.reassign_buyer(&next);
    assert_eq!(s.contract.get_commitment().buyer, next);
    assert!(!s.contract.is_buyer_approved(&next));
}

#[test]
fn the_new_buyer_owes_the_remainder_and_gets_the_refund() {
    let s = world();
    s.contract.lock();
    let next = approved(&s);
    s.contract.transfer_buyer(&next);
    s.token_admin.mint(&next, &s.total_amount);
    let paid_by_first_buyer = s.total_amount - s.token.balance(&s.buyer);
    advance_to_remainder_funded(&s);
    assert_eq!(s.token.balance(&next), paid_by_first_buyer);
    s.contract.cancel();
    assert_eq!(
        s.token.balance(&s.buyer),
        s.total_amount - paid_by_first_buyer,
        "the outgoing buyer is neither charged nor refunded again"
    );
    // 70% came from the new buyer and is refunded; the claimed advances stay.
    assert_eq!(s.token.balance(&next), s.total_amount);
}

#[test]
fn a_dispute_stops_transfers_but_not_the_cooperatives_veto() {
    let s = world();
    s.contract.lock();
    let next = approved(&s);
    s.contract.flag_dispute(&s.buyer, &None, &None);
    assert_eq!(
        s.contract.try_transfer_buyer(&next),
        Err(Ok(Error::InvalidState))
    );
    // Anyone may end the freeze once it lapses, so waiting for that moment to
    // revoke would be a race the cooperative could lose.
    s.contract.set_buyer_approval(&next, &false);
    advance_time(&s, REMAINDER_WINDOW + 1);
    s.contract.expire_dispute_window();
    assert_eq!(
        s.contract.try_transfer_buyer(&next),
        Err(Ok(Error::BuyerNotApproved))
    );
}

#[test]
fn the_position_cannot_move_once_delivery_is_attested() {
    let s = world();
    s.contract.lock();
    advance_to_remainder_funded(&s);
    let next = approved(&s);
    s.contract.confirm_delivery(&1_000, &0);
    assert_eq!(s.contract.get_status(), Status::Delivered);
    assert_eq!(
        s.contract.try_transfer_buyer(&next),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        s.contract.try_set_buyer_approval(&next, &true),
        Err(Ok(Error::InvalidState))
    );
}
