//! #491 — optional on-chain KYB attestation checked at `lock` and on every
//! buyer reassignment.

#[path = "common/mod.rs"]
mod common;

use common::{world_in_with_terms, MockKybAttestation, MockKybAttestationClient, Terms, WINDOW};
use harvestlock_escrow::Error;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, Env};

fn setup() -> (Env, common::World, MockKybAttestationClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_700_000_000);
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let attestor = env.register(MockKybAttestation, ());
    let oracle = MockKybAttestationClient::new(&env, &attestor);
    let terms = Terms::default()
        .advances(1_500, 1_500)
        .claim_window(WINDOW)
        .kyb_attestor(attestor);
    let world = world_in_with_terms(&env, buyer, cooperative, warehouse, terms);
    (env, world, oracle)
}

#[test]
fn lock_is_rejected_without_an_attestation() {
    let (_env, s, _oracle) = setup();
    assert_eq!(s.contract.try_lock(), Err(Ok(Error::KybAttestationMissing)));
    assert_eq!(s.status(), harvestlock_escrow::Status::Draft);
}

#[test]
fn lock_is_rejected_when_the_attestation_has_expired() {
    let (env, s, oracle) = setup();
    let now = env.ledger().timestamp();
    oracle.set_expiry(&s.buyer, &Some(now));
    assert_eq!(s.contract.try_lock(), Err(Ok(Error::KybAttestationExpired)));
    assert_eq!(s.status(), harvestlock_escrow::Status::Draft);
}

#[test]
fn lock_succeeds_with_a_live_attestation() {
    let (env, s, oracle) = setup();
    let now = env.ledger().timestamp();
    oracle.set_expiry(&s.buyer, &Some(now + 100));
    assert!(s.contract.try_lock().is_ok());
    assert_eq!(s.status(), harvestlock_escrow::Status::Locked);
}

#[test]
fn reassignment_requires_a_live_attestation_for_the_incoming_buyer() {
    let (env, s, oracle) = setup();
    let now = env.ledger().timestamp();
    oracle.set_expiry(&s.buyer, &Some(now + 1_000));
    s.contract.lock();

    let incoming = Address::generate(&env);
    assert_eq!(
        s.contract.try_reassign_buyer(&incoming),
        Err(Ok(Error::KybAttestationMissing))
    );
    oracle.set_expiry(&incoming, &Some(now));
    assert_eq!(
        s.contract.try_reassign_buyer(&incoming),
        Err(Ok(Error::KybAttestationExpired))
    );
    oracle.set_expiry(&incoming, &Some(now + 1_000));
    assert!(s.contract.try_reassign_buyer(&incoming).is_ok());
    assert_eq!(s.contract.get_commitment().buyer, incoming);
}

#[test]
fn transfer_buyer_also_checks_the_kyb_attestation() {
    let (env, s, oracle) = setup();
    let now = env.ledger().timestamp();
    oracle.set_expiry(&s.buyer, &Some(now + 1_000));
    s.contract.lock();

    let incoming = Address::generate(&env);
    s.contract.set_buyer_approval(&incoming, &true);
    assert_eq!(
        s.contract.try_transfer_buyer(&incoming),
        Err(Ok(Error::KybAttestationMissing))
    );
    oracle.set_expiry(&incoming, &Some(now + 1));
    assert!(s.contract.try_transfer_buyer(&incoming).is_ok());
}

#[test]
fn no_attestor_keeps_the_legacy_open_lock() {
    let env = Env::default();
    env.mock_all_auths();
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let s = common::world_in_with_terms(
        &env,
        buyer,
        cooperative,
        warehouse,
        Terms::default().advances(1_500, 1_500),
    );
    assert!(s.contract.try_lock().is_ok());
}
