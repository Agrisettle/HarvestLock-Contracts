extern crate std;

use super::*;
use soroban_sdk::testutils::Address as _;

fn hash(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}

fn setup() -> (Env, Address, ReceiptsContractClient<'static>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(ReceiptsContract, ());
    let client = ReceiptsContractClient::new(&env, &contract_id);
    let operator = Address::generate(&env);
    (env, contract_id, client, operator)
}

#[test]
fn issue_and_read_lot() {
    let (env, contract_id, client, operator) = setup();
    let lot_id = hash(&env, 1);
    let evidence_hash = hash(&env, 2);

    client.issue_lot(
        &operator,
        &lot_id,
        &Symbol::new(&env, "MAIZE"),
        &1_000,
        &7,
        &123,
        &evidence_hash,
    );

    assert_eq!(
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .get::<_, Address>(&LotKey::Operator(lot_id.clone()))
        }),
        Some(operator.clone())
    );

    assert_eq!(
        client.get_lot(&lot_id),
        (LotStatus::Stored, 1_000, 7, 123, evidence_hash, operator,)
    );
}

#[test]
fn issue_lot_rejects_invalid_input_and_duplicates() {
    let (env, _, client, operator) = setup();
    let lot_id = hash(&env, 3);
    let evidence_hash = hash(&env, 4);
    let commodity = Symbol::new(&env, "MAIZE");

    assert!(client
        .try_issue_lot(&operator, &lot_id, &commodity, &0, &7, &123, &evidence_hash)
        .is_err());
    assert!(client
        .try_issue_lot(
            &operator,
            &lot_id,
            &commodity,
            &1_000,
            &16,
            &123,
            &evidence_hash
        )
        .is_err());

    client.issue_lot(
        &operator,
        &lot_id,
        &commodity,
        &1_000,
        &7,
        &123,
        &evidence_hash,
    );
    assert!(client
        .try_issue_lot(
            &operator,
            &lot_id,
            &commodity,
            &1_000,
            &7,
            &123,
            &evidence_hash
        )
        .is_err());
}

#[test]
fn get_lot_rejects_unknown_lot() {
    let (env, _, client, _) = setup();
    assert!(client.try_get_lot(&hash(&env, 5)).is_err());
}

#[test]
fn transition_status_follows_the_lot_lifecycle() {
    let (env, _, client, operator) = setup();
    let lot_id = hash(&env, 6);
    let evidence_hash = hash(&env, 7);
    client.issue_lot(
        &operator,
        &lot_id,
        &Symbol::new(&env, "MAIZE"),
        &1_000,
        &7,
        &123,
        &evidence_hash,
    );

    client.transition_status(&operator, &lot_id, &LotStatus::Pledged);
    client.transition_status(&operator, &lot_id, &LotStatus::Delivered);
    assert_eq!(client.get_lot(&lot_id).0, LotStatus::Delivered);

    assert!(client
        .try_transition_status(&operator, &lot_id, &LotStatus::Released)
        .is_err());
}

#[test]
fn transition_status_rejects_unknown_lot_wrong_operator_and_invalid_transition() {
    let (env, _, client, operator) = setup();
    let lot_id = hash(&env, 8);
    let evidence_hash = hash(&env, 9);

    assert!(client
        .try_transition_status(&operator, &lot_id, &LotStatus::Pledged)
        .is_err());

    client.issue_lot(
        &operator,
        &lot_id,
        &Symbol::new(&env, "MAIZE"),
        &1_000,
        &7,
        &123,
        &evidence_hash,
    );

    let stranger = Address::generate(&env);
    assert!(client
        .try_transition_status(&stranger, &lot_id, &LotStatus::Pledged)
        .is_err());
    assert!(client
        .try_transition_status(&operator, &lot_id, &LotStatus::Delivered)
        .is_err());
}
