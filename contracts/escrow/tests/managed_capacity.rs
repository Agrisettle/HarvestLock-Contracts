//! #392–#395 — factory-managed escrows hand their live capacity back to the
//! factory exactly once, on their first terminal transition.
//!
//! The factory's own suite covers its side of the callback; these tests pin
//! the escrow side with a stand-in factory that only counts callbacks, so
//! they run in the escrow crate alone (and so its mutation run sees them).

#[path = "common/mod.rs"]
mod common;

use common::{commitment_terms, test_meta, world, Terms, World};
use harvestlock_escrow::{EscrowContract, EscrowContractClient, Status};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{contract, contractimpl, contracttype, token, Address, Env};

#[contracttype]
enum MockKey {
    Releases,
    Last,
}

/// Records `release_capacity` callbacks. Like the real factory, it accepts a
/// callback only with the escrow's own authorization.
#[contract]
pub struct MockCapacityFactory;

#[contractimpl]
impl MockCapacityFactory {
    pub fn release_capacity(env: Env, escrow: Address) {
        escrow.require_auth();
        let releases: u32 = env
            .storage()
            .instance()
            .get(&MockKey::Releases)
            .unwrap_or(0);
        env.storage()
            .instance()
            .set(&MockKey::Releases, &(releases + 1));
        env.storage().instance().set(&MockKey::Last, &escrow);
    }

    pub fn releases(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&MockKey::Releases)
            .unwrap_or(0)
    }

    pub fn last(env: Env) -> Option<Address> {
        env.storage().instance().get(&MockKey::Last)
    }
}

/// A world whose escrow was initialized as factory-managed.
fn managed_world(factory: &Address, env: &Env) -> World {
    let buyer = Address::generate(env);
    let cooperative = Address::generate(env);
    let warehouse = Address::generate(env);
    let terms = Terms::default();
    let token_admin = Address::generate(env);
    let sac = env.register_stellar_asset_contract_v2(token_admin.clone());
    let token_address = sac.address();
    let token_admin_client = token::StellarAssetClient::new(env, &token_address);
    token_admin_client.mint(&buyer, &terms.total_amount);

    let contract_id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(env, &contract_id);
    contract.initialize_managed(
        &buyer,
        &cooperative,
        &warehouse,
        &token_address,
        &commitment_terms(env, &terms),
        &test_meta(env),
        &None,
        &None,
        factory,
    );

    World {
        env: env.clone(),
        contract,
        token: token::Client::new(env, &token_address),
        token_admin: token_admin_client,
        issuer: Some(sac.issuer()),
        buyer,
        cooperative,
        warehouse,
        total_amount: terms.total_amount,
    }
}

#[test]
fn a_managed_escrow_releases_its_capacity_once_when_it_settles() {
    let env = Env::default();
    env.mock_all_auths();
    let factory_id = env.register(MockCapacityFactory, ());
    let factory = MockCapacityFactoryClient::new(&env, &factory_id);
    let w = managed_world(&factory_id, &env);

    w.drive_to_delivered();
    assert_eq!(
        factory.releases(),
        0,
        "no release while the commitment is live"
    );

    w.contract.settle();
    assert_eq!(w.status(), Status::Settled);
    assert_eq!(factory.releases(), 1);
    assert_eq!(factory.last(), Some(w.contract.address.clone()));
}

#[test]
fn a_managed_rollover_links_its_predecessor_and_releases_capacity_on_expiry() {
    // An ordinary (unmanaged) season, settled, to roll over from.
    let previous = world(1_500, 2_000);
    let env = previous.env.clone();
    let factory_id = env.register(MockCapacityFactory, ());
    let factory = MockCapacityFactoryClient::new(&env, &factory_id);
    previous.drive_to_delivered();
    previous.contract.settle();
    assert_eq!(
        factory.releases(),
        0,
        "an unmanaged escrow calls no factory"
    );

    let next_id = env.register(EscrowContract, ());
    let next = EscrowContractClient::new(&env, &next_id);
    next.initialize_rollover_managed(
        &previous.contract.address,
        &previous.buyer,
        &previous.cooperative,
        &previous.warehouse,
        &previous.token.address,
        &commitment_terms(&env, &Terms::default().draft_expiry_secs(100)),
        &None,
        &factory_id,
    );
    assert_eq!(
        next.get_commitment().previous_escrow,
        Some(previous.contract.address.clone()),
    );
    assert_eq!(next.get_status(), Status::Draft);

    env.ledger()
        .set_timestamp(next.get_commitment().draft_deadline + 1);
    next.expire_draft();
    assert_eq!(factory.releases(), 1);
    assert_eq!(factory.last(), Some(next_id));
}
