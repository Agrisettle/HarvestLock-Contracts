//! #434 — the token's owner is the escrow's buyer, at every moment and by
//! every route.

use harvestlock_escrow::testutils::{advance_time, world_in, World, DELIVERY_WINDOW, WINDOW};
use harvestlock_position::{Error, PositionContract, PositionContractClient, TOKEN_ID};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Events as _, MockAuth, MockAuthInvoke};
use soroban_sdk::{Address, Env, IntoVal, String};

/// The default deal, without writing a ledger snapshot per test.
fn world() -> World {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    let [buyer, cooperative, warehouse] = core::array::from_fn(|_| Address::generate(&env));
    world_in(&env, buyer, cooperative, warehouse, 1_500, 1_500, WINDOW)
}

fn tokenized() -> (World, PositionContractClient<'static>) {
    let s = world();
    let id = s.env.register(PositionContract, (&s.contract.address,));
    let token = PositionContractClient::new(&s.env, &id);
    (s, token)
}

fn approved(s: &World) -> Address {
    let candidate = Address::generate(&s.env);
    s.contract.set_buyer_approval(&candidate, &true);
    candidate
}

#[test]
fn the_buyer_owns_the_one_token() {
    let (s, token) = tokenized();
    assert_eq!(token.owner_of(&TOKEN_ID), s.buyer);
    assert_eq!(token.balance(&s.buyer), 1);
    assert_eq!(token.balance(&s.cooperative), 0);
    assert_eq!(token.escrow(), s.contract.address);
    assert_eq!(token.symbol(), String::from_str(&s.env, "HLPOS"));
    assert_eq!(
        token.try_owner_of(&(TOKEN_ID + 1)),
        Err(Ok(Error::TokenNotFound))
    );
}

#[test]
fn transferring_the_token_makes_the_new_owner_the_buyer_of_record() {
    let (s, token) = tokenized();
    let next = approved(&s);
    token.transfer(&s.buyer, &next, &TOKEN_ID);
    assert_eq!(s.env.events().all().events().len(), 2, "escrow and token");
    assert_eq!(s.contract.get_commitment().buyer, next);
    assert_eq!(token.owner_of(&TOKEN_ID), next);
    assert_eq!((token.balance(&s.buyer), token.balance(&next)), (0, 1));
}

#[test]
fn a_transfer_to_an_unapproved_address_is_refused() {
    let (s, token) = tokenized();
    let stranger = Address::generate(&s.env);
    assert_eq!(
        token.try_transfer(&s.buyer, &stranger, &TOKEN_ID),
        Err(Ok(Error::NotApproved))
    );
    assert_eq!(token.owner_of(&TOKEN_ID), s.buyer);
}

#[test]
fn only_the_owner_can_be_transferred_from() {
    let (s, token) = tokenized();
    let next = approved(&s);
    assert_eq!(
        token.try_transfer(&s.cooperative, &next, &TOKEN_ID),
        Err(Ok(Error::NotOwner))
    );
    assert_eq!(
        token.try_transfer(&s.buyer, &next, &(TOKEN_ID + 1)),
        Err(Ok(Error::TokenNotFound))
    );
}

#[test]
fn a_position_past_delivery_or_closed_is_not_transferable() {
    let (s, token) = tokenized();
    let next = approved(&s);
    s.contract.lock();
    advance_time(&s, DELIVERY_WINDOW + 1);
    s.contract.reclaim_on_nondelivery();
    assert_eq!(
        token.try_transfer(&s.buyer, &next, &TOKEN_ID),
        Err(Ok(Error::NotTransferable))
    );
}

/// The real signature shape: each party signs the token's `transfer`, with
/// the escrow call nested under it, and nobody else signs anything.
#[test]
fn both_sides_sign_the_token_transfer_and_nobody_else_does() {
    let (s, token) = tokenized();
    let next = approved(&s);
    let nested = [MockAuthInvoke {
        contract: &s.contract.address,
        fn_name: "transfer_buyer",
        args: (next.clone(),).into_val(&s.env),
        sub_invokes: &[],
    }];
    let invoke = MockAuthInvoke {
        contract: &token.address,
        fn_name: "transfer",
        args: (s.buyer.clone(), next.clone(), TOKEN_ID).into_val(&s.env),
        sub_invokes: &nested,
    };
    let sign = |address| MockAuth {
        address,
        invoke: &invoke,
    };
    for missing in [&[sign(&s.buyer)], &[sign(&next)]] {
        s.env.mock_auths(missing);
        assert!(token.try_transfer(&s.buyer, &next, &TOKEN_ID).is_err());
        assert_eq!(token.owner_of(&TOKEN_ID), s.buyer);
    }
    s.env.mock_auths(&[sign(&s.buyer), sign(&next)]);
    token.transfer(&s.buyer, &next, &TOKEN_ID);
    assert_eq!(token.owner_of(&TOKEN_ID), next);
}

#[derive(Clone, Copy, Debug)]
enum Op {
    TokenTransfer { from: usize, to: usize },
    EscrowTransfer { to: usize },
    Reassign { to: usize },
    Approve { who: usize, approved: bool },
    Lock,
    Dispute,
    Resolve,
    Cancel,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0usize..4, 0usize..4).prop_map(|(from, to)| Op::TokenTransfer { from, to }),
        3 => (0usize..4).prop_map(|to| Op::EscrowTransfer { to }),
        2 => (0usize..4).prop_map(|to| Op::Reassign { to }),
        5 => (0usize..4, any::<bool>()).prop_map(|(who, approved)| Op::Approve { who, approved }),
        1 => Just(Op::Lock),
        1 => Just(Op::Dispute),
        1 => Just(Op::Resolve),
        1 => Just(Op::Cancel),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn the_token_owner_is_always_the_escrow_buyer(ops in prop::collection::vec(op(), 1..25)) {
        let (s, token) = tokenized();
        let people: [Address; 4] = core::array::from_fn(|i| {
            if i == 0 { s.buyer.clone() } else { Address::generate(&s.env) }
        });
        let mut allowed = [false; 4];
        for op in ops {
            let before = s.contract.get_commitment().buyer;
            match op {
                Op::TokenTransfer { from, to } => {
                    let moved = token.try_transfer(&people[from], &people[to], &TOKEN_ID).is_ok();
                    prop_assert!(!moved || (allowed[to] && people[from] == before));
                }
                Op::EscrowTransfer { to } => {
                    let moved = s.contract.try_transfer_buyer(&people[to]).is_ok();
                    prop_assert!(!moved || allowed[to]);
                }
                Op::Reassign { to } => drop(s.contract.try_reassign_buyer(&people[to])),
                Op::Approve { who, approved } => {
                    if s.contract.try_set_buyer_approval(&people[who], &approved).is_ok() {
                        allowed[who] = approved;
                    }
                }
                Op::Lock => drop(s.contract.try_lock()),
                Op::Dispute => drop(s.contract.try_flag_dispute(&s.cooperative, &None, &None)),
                Op::Resolve => drop(s.contract.try_resolve_dispute()),
                Op::Cancel => drop(s.contract.try_cancel()),
            }
            let buyer = s.contract.get_commitment().buyer;
            prop_assert_eq!(&token.owner_of(&TOKEN_ID), &buyer);
            let held: u32 = people.iter().map(|p| token.balance(p)).sum();
            prop_assert_eq!(held, 1);
        }
    }
}
