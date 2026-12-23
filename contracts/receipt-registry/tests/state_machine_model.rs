//! Randomized conservation checks for receipt lots and escrow reservations (#414).

use harvestlock_receipt_registry::{
    DepotCapacity, ReceiptRegistryContract, ReceiptRegistryContractClient, Status,
};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::{contract, contractimpl, contracttype, Address, BytesN, Env};

#[contract]
struct MockEscrow;

#[contracttype]
enum MockEscrowKey {
    Status,
    Cooperative,
    WarehouseOperator,
}

#[contractimpl]
impl MockEscrow {
    pub fn get_status(env: Env) -> Status {
        env.storage()
            .instance()
            .get(&MockEscrowKey::Status)
            .unwrap_or(Status::Draft)
    }

    pub fn set_status(env: Env, status: Status) {
        env.storage()
            .instance()
            .set(&MockEscrowKey::Status, &status);
    }

    pub fn get_cooperative(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&MockEscrowKey::Cooperative)
            .unwrap()
    }

    pub fn get_warehouse_operator(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&MockEscrowKey::WarehouseOperator)
            .unwrap()
    }

    pub fn set_parties(env: Env, cooperative: Address, operator: Address) {
        env.storage()
            .instance()
            .set(&MockEscrowKey::Cooperative, &cooperative);
        env.storage()
            .instance()
            .set(&MockEscrowKey::WarehouseOperator, &operator);
    }
}

fn id(env: &Env, n: u32) -> BytesN<32> {
    let bytes = n.to_be_bytes();
    let mut full = [0u8; 32];
    full[..4].copy_from_slice(&bytes);
    BytesN::from_array(env, &full)
}

fn is_terminal(status: Status) -> bool {
    matches!(
        status,
        Status::Settled
            | Status::Cancelled
            | Status::Defaulted
            | Status::Forfeited
            | Status::SettledBySplit
    )
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(128),
        ..ProptestConfig::default()
    })]

    #[test]
    fn random_registry_operations_preserve_lot_and_booking_conservation(
        actions in prop::collection::vec((0u8..7, 0usize..2, 0usize..16, 1u64..=30), 0..80)
    ) {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        env.mock_all_auths();
        let registry_id = env.register(ReceiptRegistryContract, ());
        let registry = ReceiptRegistryContractClient::new(&env, &registry_id);
        let operator = Address::generate(&env);
        let depot = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let escrows: [(Address, MockEscrowClient<'_>); 2] =
            core::array::from_fn(|_| {
                let address = env.register(MockEscrow, ());
                let client = MockEscrowClient::new(&env, &address);
                client.set_parties(&cooperative, &operator);
                (address, client)
            });

        registry.publish_capacity(&operator, &depot, &2026, &10_000);
        let mut lots = std::vec::Vec::new();

        for (step, (operation, escrow_index, lot_index, quantity)) in actions.into_iter().enumerate() {
            let (escrow, mock) = &escrows[escrow_index];
            match operation {
                0 => {
                    let lot_id = id(&env, 10_000 + step as u32);
                    registry.issue_lot(
                        &operator,
                        &lot_id,
                        &depot,
                        &2026,
                        &quantity,
                        &id(&env, 90_000 + step as u32),
                    );
                    lots.push(lot_id);
                }
                1 if !lots.is_empty() => {
                    let source = lots[lot_index % lots.len()].clone();
                    let child = id(&env, 100_000 + step as u32);
                    if registry
                        .try_split_lot(&operator, &source, &child, &quantity)
                        .is_ok()
                    {
                        lots.push(child);
                    }
                }
                2 => {
                    if registry.get_booking(escrow).is_none() {
                        let status = mock.get_status();
                        if !is_terminal(status) {
                            let booking_size = quantity.saturating_mul(8);
                            let _ = registry.try_book_capacity(
                                &operator,
                                escrow,
                                &depot,
                                &2026,
                                &booking_size,
                            );
                        }
                    }
                }
                3 if !lots.is_empty() => {
                    let lot_id = lots[lot_index % lots.len()].clone();
                    let _ = registry.try_pledge_lot(
                        &cooperative,
                        escrow,
                        &lot_id,
                        &quantity,
                    );
                }
                4 if !lots.is_empty() => {
                    if !is_terminal(mock.get_status()) {
                        mock.set_status(&Status::ReadyForDelivery);
                    }
                    let lot_id = lots[lot_index % lots.len()].clone();
                    let _ = registry.try_record_delivery(
                        &operator,
                        escrow,
                        &lot_id,
                        &quantity,
                    );
                }
                5 => {
                    if !is_terminal(mock.get_status()) {
                        let statuses = [
                            Status::Settled,
                            Status::Cancelled,
                            Status::Defaulted,
                            Status::Forfeited,
                            Status::SettledBySplit,
                        ];
                        mock.set_status(&statuses[lot_index % statuses.len()]);
                    }
                }
                6 => {
                    let _ = registry.try_release_terminal(escrow);
                }
                _ => {}
            }

            for lot_id in &lots {
                if let Some(lot) = registry.get_lot(lot_id) {
                    let mut reserved = 0u64;
                    for (pledged_escrow, _) in &escrows {
                        if let Some(pledge) = registry.get_pledge(lot_id, pledged_escrow) {
                            reserved = reserved
                                .checked_add(pledge.quantity)
                                .expect("generated reservation totals fit u64");
                        }
                    }
                    prop_assert_eq!(lot.pledged, reserved);
                    prop_assert!(lot.pledged <= lot.quantity);
                }
            }

            for (booked_escrow, _) in &escrows {
                if let Some(booking) = registry.get_booking(booked_escrow) {
                    let pledged_total = lots.iter().fold(0u64, |sum, lot_id| {
                        sum.saturating_add(
                            registry
                                .get_pledge(lot_id, booked_escrow)
                                .map_or(0, |pledge| pledge.quantity),
                        )
                    });
                    prop_assert!(pledged_total <= booking.quantity);
                }
            }

            let capacity: Option<DepotCapacity> =
                registry.get_capacity(&operator, &depot, &2026);
            let capacity = capacity.expect("published capacity remains present");
            prop_assert!(capacity.booked <= capacity.capacity);
        }
    }
}
