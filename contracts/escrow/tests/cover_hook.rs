//! #435 — what `lock` owes an attached cover, seen from this contract alone.
//!
//! `contracts/cover` tests the real cover against the real escrow. These
//! tests use a stand-in, so this crate's own suite fails if the escrow stops
//! reporting the cover, stops activating it, or ignores a refusal.

#[path = "common/mod.rs"]
mod common;

use common::{world_in, World, WINDOW};
use harvestlock_escrow::{Error, Status};
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::{contract, contractimpl, symbol_short, Address, Env, Symbol};

const BUYER: Symbol = symbol_short!("buyer");

#[contract]
struct AcceptingCover;

#[contractimpl]
impl AcceptingCover {
    pub fn activate(env: Env, buyer: Address) {
        env.storage().instance().set(&BUYER, &buyer);
    }
}

#[contract]
struct RefusingCover;

#[contractimpl]
impl RefusingCover {
    pub fn activate(_env: Env, _buyer: Address) {
        panic!("not funded");
    }
}

fn world() -> World {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    let [buyer, cooperative, warehouse] = core::array::from_fn(|_| Address::generate(&env));
    world_in(&env, buyer, cooperative, warehouse, 1_500, 1_500, WINDOW)
}

#[test]
fn get_cover_reports_what_set_cover_stored() {
    let s = world();
    assert_eq!(s.contract.get_cover(), None);
    let cover = Address::generate(&s.env);
    s.contract.set_cover(&Some(cover.clone()));
    assert_eq!(s.contract.get_cover(), Some(cover));
    s.contract.set_cover(&None);
    assert_eq!(s.contract.get_cover(), None);
}

#[test]
fn lock_activates_the_attached_cover_for_the_buyer() {
    let s = world();
    let cover = s.env.register(AcceptingCover, ());
    s.contract.set_cover(&Some(cover.clone()));
    s.contract.lock();
    let activated_for: Option<Address> = s
        .env
        .as_contract(&cover, || s.env.storage().instance().get(&BUYER));
    assert_eq!(activated_for, Some(s.buyer.clone()));
}

#[test]
fn a_cover_that_refuses_stops_the_lock_and_moves_no_money() {
    let s = world();
    let before = s.token.balance(&s.buyer);
    s.contract
        .set_cover(&Some(s.env.register(RefusingCover, ())));
    assert_eq!(s.contract.try_lock(), Err(Ok(Error::CoverNotActivated)));
    assert_eq!(s.contract.get_status(), Status::Draft);
    assert_eq!(s.token.balance(&s.buyer), before);
}
