//! Escrow and receipt-registry handshake for storage-capacity bookings (#412).

#[path = "common/mod.rs"]
mod common;

use common::world;
use harvestlock_escrow::{Error, Status};
use harvestlock_receipt_registry::ReceiptRegistryContract;
use harvestlock_receipt_registry::ReceiptRegistryContractClient;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::{Address, BytesN};

#[test]
fn configured_registry_requires_booking_before_lock_and_accepts_it_afterwards() {
    let w = world(1_500, 1_500);
    let registry_id = w.env.register(ReceiptRegistryContract, ());
    let registry = ReceiptRegistryContractClient::new(&w.env, &registry_id);
    let depot = Address::generate(&w.env);

    w.contract.set_receipt_registry(&registry_id);
    assert_eq!(
        w.contract.try_lock(),
        Err(Ok(Error::ReceiptRegistryBookingRequired))
    );
    assert_eq!(w.contract.get_status(), Status::Draft);

    registry.publish_capacity(&w.warehouse, &depot, &2026, &1_000);
    registry.book_capacity(&w.warehouse, &w.contract.address, &depot, &2026, &1_000);
    let lot_id = BytesN::from_array(&w.env, &[1; 32]);
    registry.issue_lot(
        &w.warehouse,
        &lot_id,
        &depot,
        &2026,
        &1_000,
        &BytesN::from_array(&w.env, &[2; 32]),
    );
    registry.pledge_lot(&w.cooperative, &w.contract.address, &lot_id, &1_000);
    assert!(registry.has_capacity_booking(&w.contract.address, &1_000, &2026));

    w.contract.lock();
    assert_eq!(w.contract.get_status(), Status::Locked);
}

#[test]
fn receipt_registry_configuration_is_immutable() {
    let w = world(1_500, 1_500);
    let first = w.env.register(ReceiptRegistryContract, ());
    let second = w.env.register(ReceiptRegistryContract, ());
    w.contract.set_receipt_registry(&first);
    assert_eq!(
        w.contract.try_set_receipt_registry(&second),
        Err(Ok(Error::ReceiptRegistryAlreadySet))
    );
    assert_eq!(w.contract.get_receipt_registry(), Some(first));
}

#[test]
fn booking_must_cover_the_contracted_quantity() {
    let w = world(1_500, 1_500);
    let registry_id = w.env.register(ReceiptRegistryContract, ());
    let registry = ReceiptRegistryContractClient::new(&w.env, &registry_id);
    let depot = Address::generate(&w.env);

    w.contract.set_receipt_registry(&registry_id);
    registry.publish_capacity(&w.warehouse, &depot, &2026, &1_000);
    registry.book_capacity(&w.warehouse, &w.contract.address, &depot, &2026, &999);
    let lot_id = BytesN::from_array(&w.env, &[3; 32]);
    registry.issue_lot(
        &w.warehouse,
        &lot_id,
        &depot,
        &2026,
        &1_000,
        &BytesN::from_array(&w.env, &[4; 32]),
    );
    registry.pledge_lot(&w.cooperative, &w.contract.address, &lot_id, &999);

    assert_eq!(
        w.contract.try_lock(),
        Err(Ok(Error::ReceiptRegistryBookingRequired))
    );
    assert_eq!(w.contract.get_status(), Status::Draft);
}
