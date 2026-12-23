#![cfg(test)]
extern crate std;

use super::*;
use soroban_sdk::testutils::Address as _;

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

struct World<'a> {
    env: Env,
    registry: ReceiptRegistryContractClient<'a>,
    operator: Address,
    depot: Address,
    cooperative: Address,
    escrows: [(Address, MockEscrowClient<'a>); 3],
}

fn world() -> World<'static> {
    let env = Env::default();
    env.mock_all_auths();
    let registry_id = env.register(ReceiptRegistryContract, ());
    let registry = ReceiptRegistryContractClient::new(&env, &registry_id);
    let operator = Address::generate(&env);
    let depot = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let escrows = core::array::from_fn(|_| {
        let id = env.register(MockEscrow, ());
        let client = MockEscrowClient::new(&env, &id);
        client.set_parties(&cooperative, &operator);
        (id, client)
    });
    World {
        env,
        registry,
        operator,
        depot,
        cooperative,
        escrows,
    }
}

fn id(env: &Env, value: u8) -> BytesN<32> {
    BytesN::from_array(env, &[value; 32])
}

fn setup_capacity(w: &World, amount: u64) {
    w.registry
        .publish_capacity(&w.operator, &w.depot, &2026, &amount);
}

fn book(w: &World, escrow: &Address, amount: u64) {
    w.registry
        .book_capacity(&w.operator, escrow, &w.depot, &2026, &amount);
}

fn issue(w: &World, lot_id: BytesN<32>, quantity: u64) {
    w.registry.issue_lot(
        &w.operator,
        &lot_id,
        &w.depot,
        &2026,
        &quantity,
        &id(&w.env, 99),
    );
}

#[test]
fn capacity_rejects_overbooking_and_is_released_after_terminal_status() {
    let w = world();
    setup_capacity(&w, 10);
    let (first, first_client) = &w.escrows[0];
    let (second, _) = &w.escrows[1];
    book(&w, first, 7);

    assert_eq!(
        w.registry
            .try_book_capacity(&w.operator, second, &w.depot, &2026, &4),
        Err(Ok(ReceiptError::CapacityExceeded))
    );
    assert_eq!(
        w.registry
            .get_capacity(&w.operator, &w.depot, &2026)
            .unwrap()
            .booked,
        7
    );
    assert_eq!(
        w.registry
            .try_publish_capacity(&w.operator, &w.depot, &2026, &6),
        Err(Ok(ReceiptError::CapacityExceeded))
    );

    first_client.set_status(&Status::Settled);
    assert_eq!(w.registry.release_terminal(first), 0);
    assert_eq!(
        w.registry
            .get_capacity(&w.operator, &w.depot, &2026)
            .unwrap()
            .booked,
        0
    );
    book(&w, second, 10);
}

#[test]
fn aggregate_pledges_never_exceed_lot_quantity_and_splits_only_use_free_stock() {
    let w = world();
    setup_capacity(&w, 100);
    let (first, _) = &w.escrows[0];
    let (second, _) = &w.escrows[1];
    let (third, _) = &w.escrows[2];
    book(&w, first, 10);
    book(&w, second, 10);
    book(&w, third, 10);
    let lot = id(&w.env, 1);
    issue(&w, lot.clone(), 10);

    w.registry.pledge_lot(&w.cooperative, first, &lot, &6);
    w.registry.pledge_lot(&w.cooperative, second, &lot, &4);
    assert_eq!(
        w.registry.try_pledge_lot(&w.cooperative, third, &lot, &1),
        Err(Ok(ReceiptError::LotQuantityExceeded))
    );
    assert_eq!(
        w.registry.try_pledge_lot(&w.cooperative, first, &lot, &1),
        Err(Ok(ReceiptError::PledgeAlreadyExists))
    );
    assert_eq!(
        w.registry
            .try_split_lot(&w.operator, &lot, &id(&w.env, 2), &1),
        Err(Ok(ReceiptError::SplitWouldExceedUnpledged))
    );
    assert_eq!(
        w.registry.try_pledge_lot(&w.cooperative, first, &lot, &1),
        Err(Ok(ReceiptError::PledgeAlreadyExists))
    );
    assert_eq!(w.registry.get_lot(&lot).unwrap().pledged, 10);

    w.escrows[0].1.set_status(&Status::Cancelled);
    assert_eq!(w.registry.release_terminal(first), 1);
    assert_eq!(w.registry.get_lot(&lot).unwrap().pledged, 4);
    assert_eq!(w.registry.get_lot(&lot).unwrap().quantity, 10);
}

#[test]
fn delivered_quantity_is_consumed_when_terminal_pledge_is_released() {
    let w = world();
    setup_capacity(&w, 20);
    let (escrow, escrow_client) = &w.escrows[0];
    book(&w, escrow, 10);
    let lot = id(&w.env, 3);
    issue(&w, lot.clone(), 10);
    w.registry.pledge_lot(&w.cooperative, escrow, &lot, &5);

    escrow_client.set_status(&Status::ReadyForDelivery);
    w.registry.record_delivery(&w.operator, escrow, &lot, &3);
    assert_eq!(
        w.registry
            .try_record_delivery(&w.operator, escrow, &lot, &3),
        Err(Ok(ReceiptError::DeliveryExceedsPledge))
    );

    escrow_client.set_status(&Status::Settled);
    assert_eq!(w.registry.release_terminal(escrow), 1);
    assert_eq!(
        w.registry.get_lot(&lot),
        Some(Lot {
            operator: w.operator,
            depot: w.depot,
            season: 2026,
            quantity: 7,
            pledged: 0,
            evidence_hash: id(&w.env, 99),
        })
    );
}

#[test]
fn all_terminal_statuses_release_capacity_and_live_statuses_do_not() {
    let w = world();
    setup_capacity(&w, 100);
    let terminal_statuses = [
        Status::Settled,
        Status::Cancelled,
        Status::Defaulted,
        Status::Forfeited,
        Status::SettledBySplit,
    ];

    for (index, status) in terminal_statuses.iter().enumerate() {
        let (escrow, client) = &w.escrows[index % 3];
        client.set_status(&Status::Draft);
        book(&w, escrow, 10);
        assert_eq!(
            w.registry.try_release_terminal(escrow),
            Err(Ok(ReceiptError::EscrowStillLive))
        );
        client.set_status(status);
        assert_eq!(w.registry.release_terminal(escrow), 0);
        assert_eq!(w.registry.get_booking(escrow), None);
    }
}

#[test]
fn missing_escrow_fails_closed_for_booking() {
    let w = world();
    setup_capacity(&w, 20);
    let unknown = Address::generate(&w.env);
    assert_eq!(
        w.registry
            .try_book_capacity(&w.operator, &unknown, &w.depot, &2026, &1),
        Err(Ok(ReceiptError::EscrowUnreachable))
    );
}

#[test]
fn registry_operations_require_the_parties_named_by_the_escrow() {
    let w = world();
    setup_capacity(&w, 20);
    let (escrow, _) = &w.escrows[0];
    let wrong_operator = Address::generate(&w.env);
    let wrong_cooperative = Address::generate(&w.env);

    assert_eq!(
        w.registry
            .try_book_capacity(&wrong_operator, escrow, &w.depot, &2026, &5),
        Err(Ok(ReceiptError::NotEscrowWarehouseOperator))
    );
    book(&w, escrow, 5);
    let lot = id(&w.env, 15);
    issue(&w, lot.clone(), 5);
    assert_eq!(
        w.registry
            .try_pledge_lot(&wrong_cooperative, escrow, &lot, &5),
        Err(Ok(ReceiptError::NotEscrowCooperative))
    );
    w.registry.pledge_lot(&w.cooperative, escrow, &lot, &5);
    w.escrows[0].1.set_status(&Status::ReadyForDelivery);
    assert_eq!(
        w.registry
            .try_record_delivery(&wrong_operator, escrow, &lot, &1),
        Err(Ok(ReceiptError::NotEscrowWarehouseOperator))
    );
}
