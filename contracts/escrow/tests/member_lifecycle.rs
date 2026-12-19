//! The member lifecycle around a payout: joint allocation amendments (#380),
//! departed or deceased members (#381), the member claim window and the sweep
//! of unclaimed shares (#382), and the member-level events each path emits
//! (#383).
//!
//! Expected amounts are literals computed by hand from the deal below, not
//! re-derived with the contract's own formulas:
//!
//! - `TOTAL = 1_000_003`; at full delivery `settle` owes the cooperative
//!   `COOP_SHARE = 700_003` (the total less two 15% advances).
//! - In `OptInDirect` with no margin the whole share is the members' pool.
//!   Three members hold 4,000 + 3,500 + 2,499 = 9,999 bps, so the reserve is
//!   `floor(700_003 * 9_999 / 10_000) = 699_932` and 71 is unallocated.
//! - Each member's own share is the floor of `700_003 * share / 10_000`:
//!   280,001, 245,001 and 174,930. Together exactly the reserve.
//! - Redistributing the third member's share over the remaining 7,500 bps:
//!   `floor(699_932 * 4_000 / 7_500) = 373_297` and
//!   `floor(699_932 * 3_500 / 7_500) = 326_634`, remainder 1.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::allocation::{inclusion_proof, leaf_hash, root_of};
use harvestlock_escrow::{
    AllocationAmended, AllocationMember, AllocationRemainder, DepartedMemberPolicy, Error,
    MemberDeparted, MemberPaidViaCooperative, MemberShareClaimed, MemberShareRedirected,
    MemberShareSwept, PayoutRung, Status, UnclaimedSharesSwept, MAX_MEMBER_CLAIM_WINDOW_SECS,
};
use soroban_sdk::testutils::{Address as _, Events as _, MockAuth};
use soroban_sdk::{Address, BytesN, Env, IntoVal, Vec};

const TOTAL: i128 = 1_000_003;
const COOP_SHARE: i128 = 700_003;
const UNALLOCATED: i128 = 71;
const SHARES: [u32; 3] = [4_000, 3_500, 2_499];
const OWN: [i128; 3] = [280_001, 245_001, 174_930];
const WINDOW: u64 = 30 * 24 * 60 * 60;

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn deal(policy: DepartedMemberPolicy, window: u64) -> World {
    world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
            .payout(PayoutRung::OptInDirect, 0, 0)
            .member_lifecycle(policy, window)
    })
}

fn members(env: &Env) -> Vec<AllocationMember> {
    let mut v = Vec::new(env);
    for (i, share) in SHARES.iter().enumerate() {
        v.push_back(AllocationMember {
            member_hash: hash(env, i as u8 + 1),
            share_bps: *share,
        });
    }
    v
}

/// Records the three members as a stored list.
fn with_list(w: &World) -> Vec<AllocationMember> {
    let m = members(&w.env);
    w.contract.set_allocation(&m);
    m
}

/// `World::drive_to_delivered` for a deal that is already `Locked`.
fn delivered_after_lock(w: &World) {
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();
    w.contract.ready_for_delivery();
    w.contract.fund_remainder();
    w.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
}

fn claim(w: &World, m: &Vec<AllocationMember>, i: u32) -> Result<i128, Error> {
    let member = m.get(i).unwrap();
    match w.contract.try_claim_member_payout(
        &i,
        &member.member_hash,
        &member.share_bps,
        &Vec::new(&w.env),
    ) {
        Ok(Ok(amount)) => Ok(amount),
        Err(Ok(e)) => Err(e),
        other => panic!("unexpected host result: {other:?}"),
    }
}

fn depart(
    w: &World,
    m: &Vec<AllocationMember>,
    i: u32,
    estate: Option<Address>,
) -> Result<(), Error> {
    let member = m.get(i).unwrap();
    match w.contract.try_mark_member_departed(
        &i,
        &member.member_hash,
        &member.share_bps,
        &Vec::new(&w.env),
        &estate,
        &false,
    ) {
        Ok(Ok(())) => Ok(()),
        Err(Ok(e)) => Err(e),
        other => panic!("unexpected host result: {other:?}"),
    }
}

fn emitted(w: &World, expected: impl soroban_sdk::Event) -> bool {
    let want = expected.to_xdr(&w.env, &w.contract.address);
    w.env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .iter()
        .any(|e| e == &want)
}

fn count_named(w: &World, name: &str) -> usize {
    use soroban_sdk::xdr::{ContractEventBody, ScVal};
    w.env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .iter()
        .filter(|e| {
            let ContractEventBody::V0(body) = &e.body;
            matches!(body.topics.first(), Some(ScVal::Symbol(s)) if AsRef::<[u8]>::as_ref(s) == name.as_bytes())
        })
        .count()
}

/// Asserts that only `signers` (each once) authorizing `fn_name` with `args`
/// is refused, for every proper subset given.
fn refused_with_only(
    w: &World,
    fn_name: &str,
    args: Vec<soroban_sdk::Val>,
    subsets: &[std::vec::Vec<&Address>],
    call: impl Fn() -> bool,
) {
    let invoke = mock_invoke(&w.contract.address, fn_name, args);
    for signers in subsets {
        let auths: std::vec::Vec<MockAuth> = signers
            .iter()
            .map(|a| MockAuth {
                address: a,
                invoke: &invoke,
            })
            .collect();
        w.env.mock_auths(&auths);
        assert!(
            call(),
            "{fn_name} went through with only {} signer(s)",
            signers.len()
        );
    }
    w.env.mock_all_auths();
}

// ===========================================================================
// #380 — joint allocation amendment after lock
// ===========================================================================

fn reweighted(env: &Env) -> Vec<AllocationMember> {
    // The same 9,999 bps, divided differently, with a fourth member.
    let mut v = Vec::new(env);
    for (n, share) in [(1u8, 3_000u32), (2, 3_500), (3, 2_499), (4, 1_000)] {
        v.push_back(AllocationMember {
            member_hash: hash(env, n),
            share_bps: share,
        });
    }
    v
}

#[test]
fn an_amendment_needs_both_the_buyer_and_the_cooperative() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    with_list(&w);
    w.contract.lock();
    let amended = reweighted(&w.env);
    let stranger = Address::generate(&w.env);
    refused_with_only(
        &w,
        "amend_allocation",
        (amended.clone(),).into_val(&w.env),
        &[
            std::vec![&w.buyer],
            std::vec![&w.cooperative],
            std::vec![&stranger, &w.cooperative],
        ],
        || w.contract.try_amend_allocation(&amended).is_err(),
    );
    assert_eq!(w.contract.get_allocation_version(), 0);

    let invoke = mock_invoke(
        &w.contract.address,
        "amend_allocation",
        (amended.clone(),).into_val(&w.env),
    );
    w.env.mock_auths(&[
        MockAuth {
            address: &w.buyer,
            invoke: &invoke,
        },
        MockAuth {
            address: &w.cooperative,
            invoke: &invoke,
        },
    ]);
    assert_eq!(w.contract.amend_allocation(&amended), 1);
    w.env.mock_all_auths();
    assert_eq!(w.contract.get_allocation(), amended);
}

#[test]
fn an_amendment_is_refused_after_settlement() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    with_list(&w);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(
        w.contract.try_amend_allocation(&reweighted(&w.env)),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn an_amendment_is_refused_while_disputed() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    with_list(&w);
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);
    assert_eq!(w.status(), Status::Disputed);
    assert_eq!(
        w.contract.try_amend_allocation(&reweighted(&w.env)),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract
            .try_amend_allocation_root(&hash(&w.env, 9), &4, &9_999),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn an_amendment_may_only_re_divide_the_same_total() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    // Nothing to amend yet.
    assert_eq!(
        w.contract.try_amend_allocation(&reweighted(&w.env)),
        Err(Ok(Error::AllocationNotSet))
    );
    with_list(&w);
    w.contract.lock();

    let mut more = reweighted(&w.env);
    more.set(
        3,
        AllocationMember {
            member_hash: hash(&w.env, 4),
            share_bps: 1_001,
        },
    );
    assert_eq!(
        w.contract.try_amend_allocation(&more),
        Err(Ok(Error::AllocationTotalChanged))
    );
    assert_eq!(
        w.contract
            .try_amend_allocation_root(&hash(&w.env, 9), &4, &10_000),
        Err(Ok(Error::AllocationTotalChanged))
    );
    assert_eq!(
        w.contract.try_amend_allocation(&Vec::new(&w.env)),
        Err(Ok(Error::InvalidAllocation))
    );
    assert_eq!(
        w.contract
            .try_amend_allocation_root(&hash(&w.env, 9), &0, &9_999),
        Err(Ok(Error::InvalidAllocation))
    );
    assert_eq!(w.contract.get_allocation(), members(&w.env));
    assert_eq!(w.contract.get_allocation_version(), 0);
}

#[test]
fn each_amendment_bumps_the_version_and_settlement_pays_the_latest() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    with_list(&w);
    w.contract.lock();

    // Version 1: re-divided list.
    let v1 = reweighted(&w.env);
    assert_eq!(w.contract.amend_allocation(&v1), 1);
    assert!(emitted(
        &w,
        AllocationAmended {
            version: 1,
            member_count: 4,
            total_share_bps: 9_999,
        }
    ));
    // Version 2: the same four members committed as a Merkle root.
    let mut leaves = Vec::new(&w.env);
    for m in v1.iter() {
        leaves.push_back(leaf_hash(&w.env, &m.member_hash, m.share_bps));
    }
    let root = root_of(&w.env, &leaves).unwrap();
    assert_eq!(w.contract.amend_allocation_root(&root, &4, &9_999), 2);
    assert_eq!(w.contract.get_allocation_version(), 2);
    // The list representation is gone; the root is what pays.
    assert_eq!(
        w.contract.try_get_allocation(),
        Err(Ok(Error::AllocationNotSet))
    );

    delivered_after_lock(&w);
    w.contract.settle();
    // Member 1 now holds 3,000 bps: floor(700_003 * 3_000 / 10_000).
    let m = v1.get(0).unwrap();
    let proof = inclusion_proof(&w.env, &leaves, 0);
    assert_eq!(
        w.contract
            .claim_member_payout(&0, &m.member_hash, &m.share_bps, &proof),
        210_000
    );
    // The share as first recorded no longer proves anything.
    assert_eq!(
        w.contract.try_claim_member_payout(
            &1,
            &hash(&w.env, 2),
            &4_000,
            &inclusion_proof(&w.env, &leaves, 1)
        ),
        Err(Ok(Error::InvalidAllocationProof))
    );
}

#[test]
fn an_amendment_is_refused_once_a_member_has_departed() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    let m = with_list(&w);
    w.contract.lock();
    depart(&w, &m, 2, None).unwrap();
    assert_eq!(
        w.contract.try_amend_allocation(&reweighted(&w.env)),
        Err(Ok(Error::AllocationHasDepartures))
    );
}

// ===========================================================================
// #381 — departed or deceased members
// ===========================================================================

#[test]
fn to_estate_pays_the_estate_wallet_the_members_own_share() {
    let w = deal(DepartedMemberPolicy::ToEstate, 0);
    let m = with_list(&w);
    let estate = Address::generate(&w.env);
    w.contract.lock();
    depart(&w, &m, 2, Some(estate.clone())).unwrap();
    assert!(emitted(
        &w,
        MemberDeparted {
            member_hash: hash(&w.env, 3),
            voluntary: false,
            estate_wallet: Some(estate.clone()),
        }
    ));
    let record = w.contract.get_departed_member(&hash(&w.env, 3)).unwrap();
    assert_eq!((record.index, record.share_bps), (2, 2_499));

    delivered_after_lock(&w);
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(claim(&w, &m, 2), Ok(OWN[2]));
    assert!(emitted(
        &w,
        MemberShareClaimed {
            member_hash: hash(&w.env, 3),
            index: 2,
            amount: OWN[2],
        }
    ));
    assert!(emitted(
        &w,
        MemberShareRedirected {
            member_hash: hash(&w.env, 3),
            policy: DepartedMemberPolicy::ToEstate,
            recipient: Some(estate.clone()),
            amount: OWN[2],
        }
    ));
    assert_eq!(w.token.balance(&estate), OWN[2]);
    // The others are paid their own shares as usual (via the cooperative:
    // no wallet is bound), and nothing is left behind.
    assert_eq!(claim(&w, &m, 0), Ok(OWN[0]));
    assert_eq!(claim(&w, &m, 1), Ok(OWN[1]));
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        UNALLOCATED + OWN[0] + OWN[1]
    );
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn to_cooperative_pays_the_departed_share_to_the_cooperative() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    let m = with_list(&w);
    let alice = Address::generate(&w.env);
    w.contract.bind_member_wallet(&hash(&w.env, 1), &alice);
    w.contract.lock();
    depart(&w, &m, 0, None).unwrap();
    delivered_after_lock(&w);
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();

    // Alice had a bound wallet, but she has departed: her share follows the
    // policy, not the wallet.
    assert_eq!(claim(&w, &m, 0), Ok(OWN[0]));
    assert!(emitted(
        &w,
        MemberShareRedirected {
            member_hash: hash(&w.env, 1),
            policy: DepartedMemberPolicy::ToCooperative,
            recipient: Some(w.cooperative.clone()),
            amount: OWN[0],
        }
    ));
    assert_eq!(w.token.balance(&alice), 0);
    claim(&w, &m, 1).unwrap();
    claim(&w, &m, 2).unwrap();
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, COOP_SHARE);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn redistribute_pro_rata_shares_the_departed_share_with_rounding_disclosed() {
    let w = deal(DepartedMemberPolicy::RedistributeProRata, 0);
    let m = with_list(&w);
    let alice = Address::generate(&w.env);
    let bob = Address::generate(&w.env);
    w.contract.bind_member_wallet(&hash(&w.env, 1), &alice);
    w.contract.bind_member_wallet(&hash(&w.env, 2), &bob);
    w.contract.lock();
    depart(&w, &m, 2, None).unwrap();
    delivered_after_lock(&w);
    w.contract.settle();
    assert_eq!(
        w.contract.get_member_payouts().redistribute_active_bps,
        7_500
    );

    // The departed member's position settles for nothing; the event names
    // the share that was spread over the others.
    assert_eq!(claim(&w, &m, 2), Ok(0));
    assert!(emitted(
        &w,
        MemberShareRedirected {
            member_hash: hash(&w.env, 3),
            policy: DepartedMemberPolicy::RedistributeProRata,
            recipient: None,
            amount: OWN[2],
        }
    ));
    assert_eq!(claim(&w, &m, 0), Ok(373_297));
    assert_eq!(claim(&w, &m, 1), Ok(326_634));
    assert!(emitted(
        &w,
        AllocationRemainder {
            amount: 1,
            recipient: w.cooperative.clone(),
        }
    ));
    assert_eq!(w.token.balance(&alice), 373_297);
    assert_eq!(w.token.balance(&bob), 326_634);
    // 373,297 + 326,634 + 1 = the whole reserve: nothing created or lost.
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn redistribute_pro_rata_with_nobody_left_falls_back_to_the_cooperative() {
    let w = deal(DepartedMemberPolicy::RedistributeProRata, 0);
    let m = with_list(&w);
    w.contract.lock();
    for i in 0..3 {
        depart(&w, &m, i, None).unwrap();
    }
    delivered_after_lock(&w);
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(w.contract.get_member_payouts().redistribute_active_bps, 0);
    for i in 0..3 {
        assert_eq!(claim(&w, &m, i), Ok(OWN[i as usize]));
    }
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, COOP_SHARE);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn the_policy_is_fixed_at_initialize_and_validated() {
    let w = deal(DepartedMemberPolicy::ToEstate, WINDOW);
    with_list(&w);
    w.contract.lock();
    let view = w.contract.get_commitment_view();
    assert_eq!(view.schema_version, 5);
    assert_eq!(
        view.terms.departed_member_policy,
        DepartedMemberPolicy::ToEstate
    );
    assert_eq!(view.terms.member_claim_window_secs, WINDOW);

    // A `Transparent` commitment pays no member, so it refuses either term;
    // and the window is bounded by what the instance TTL can cover.
    for terms in [
        Terms::new().member_lifecycle(DepartedMemberPolicy::ToEstate, 0),
        Terms::new().member_lifecycle(DepartedMemberPolicy::RedistributeProRata, 0),
        Terms::new().member_lifecycle(DepartedMemberPolicy::ToCooperative, 1),
        Terms::new()
            .payout(PayoutRung::OptInDirect, 0, 0)
            .member_lifecycle(
                DepartedMemberPolicy::ToCooperative,
                MAX_MEMBER_CLAIM_WINDOW_SECS + 1,
            ),
    ] {
        assert_eq!(
            try_initialize(terms),
            Err(Ok(Error::InvalidMemberClaimTerms))
        );
    }
    // The longest window is accepted.
    assert_eq!(
        try_initialize(
            Terms::new()
                .payout(PayoutRung::OptInDirect, 0, 0)
                .member_lifecycle(
                    DepartedMemberPolicy::ToCooperative,
                    MAX_MEMBER_CLAIM_WINDOW_SECS
                )
        ),
        Ok(Ok(()))
    );
}

/// Initializes a fresh escrow with `terms` and returns the raw result.
fn try_initialize(
    terms: Terms,
) -> Result<Result<(), soroban_sdk::ConversionError>, Result<Error, soroban_sdk::InvokeError>> {
    let env = Env::default();
    env.mock_all_auths();
    let token = create_token(&env, &Address::generate(&env)).0;
    let id = env.register(harvestlock_escrow::EscrowContract, ());
    let client = harvestlock_escrow::EscrowContractClient::new(&env, &id);
    client.try_initialize(
        &Address::generate(&env),
        &Address::generate(&env),
        &Address::generate(&env),
        &token,
        &commitment_terms(&env, &terms),
        &test_meta(&env),
        &None,
        &None,
    )
}

#[test]
fn marking_a_departure_needs_the_buyer_and_the_cooperative() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    let m = with_list(&w);
    w.contract.lock();
    let member = m.get(1).unwrap();
    let empty: Vec<BytesN<32>> = Vec::new(&w.env);
    let args = (
        1u32,
        member.member_hash.clone(),
        member.share_bps,
        empty.clone(),
        None::<Address>,
        false,
    )
        .into_val(&w.env);
    refused_with_only(
        &w,
        "mark_member_departed",
        args,
        &[std::vec![&w.buyer], std::vec![&w.cooperative]],
        || {
            w.contract
                .try_mark_member_departed(
                    &1,
                    &member.member_hash,
                    &member.share_bps,
                    &empty,
                    &None,
                    &false,
                )
                .is_err()
        },
    );
    assert!(w
        .contract
        .get_departed_member(&member.member_hash)
        .is_none());
}

#[test]
fn a_voluntary_departure_also_needs_the_members_own_wallet() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    let m = with_list(&w);
    let member = m.get(0).unwrap();
    let empty: Vec<BytesN<32>> = Vec::new(&w.env);
    w.contract.lock();
    // No wallet bound: the member's consent cannot be checked.
    assert_eq!(
        w.contract.try_mark_member_departed(
            &0,
            &member.member_hash,
            &member.share_bps,
            &empty,
            &None,
            &true,
        ),
        Err(Ok(Error::MemberWalletRequired))
    );
    let wallet = Address::generate(&w.env);
    w.contract.bind_member_wallet(&member.member_hash, &wallet);
    let args = (
        0u32,
        member.member_hash.clone(),
        member.share_bps,
        empty.clone(),
        None::<Address>,
        true,
    )
        .into_val(&w.env);
    // Buyer and cooperative without the member is not enough.
    refused_with_only(
        &w,
        "mark_member_departed",
        args,
        &[std::vec![&w.buyer, &w.cooperative]],
        || {
            w.contract
                .try_mark_member_departed(
                    &0,
                    &member.member_hash,
                    &member.share_bps,
                    &empty,
                    &None,
                    &true,
                )
                .is_err()
        },
    );
    w.contract.mark_member_departed(
        &0,
        &member.member_hash,
        &member.share_bps,
        &empty,
        &None,
        &true,
    );
    assert!(
        w.contract
            .get_departed_member(&member.member_hash)
            .unwrap()
            .voluntary
    );
}

#[test]
fn the_estate_wallet_must_fit_the_policy() {
    let w = deal(DepartedMemberPolicy::ToEstate, 0);
    let m = with_list(&w);
    w.contract.lock();
    assert_eq!(depart(&w, &m, 0, None), Err(Error::InvalidEstateWallet));
    assert_eq!(
        depart(&w, &m, 0, Some(w.cooperative.clone())),
        Err(Error::InvalidEstateWallet)
    );
    assert_eq!(
        depart(&w, &m, 0, Some(w.contract.address.clone())),
        Err(Error::InvalidEstateWallet)
    );

    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    let m = with_list(&w);
    w.contract.lock();
    assert_eq!(
        depart(&w, &m, 0, Some(Address::generate(&w.env))),
        Err(Error::InvalidEstateWallet)
    );
}

#[test]
fn departures_follow_the_lifecycle_rules() {
    // Not before lock-in.
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    let m = with_list(&w);
    assert_eq!(depart(&w, &m, 0, None), Err(Error::InvalidState));
    w.contract.lock();
    // A wrong share proves nothing; a member departs once.
    let member = m.get(0).unwrap();
    assert_eq!(
        w.contract.try_mark_member_departed(
            &0,
            &member.member_hash,
            &1,
            &Vec::new(&w.env),
            &None,
            &false,
        ),
        Err(Ok(Error::InvalidAllocationProof))
    );
    depart(&w, &m, 0, None).unwrap();
    assert_eq!(depart(&w, &m, 0, None), Err(Error::MemberAlreadyDeparted));

    // After settlement, until the member is paid.
    delivered_after_lock(&w);
    w.contract.settle();
    depart(&w, &m, 1, None).unwrap();
    claim(&w, &m, 2).unwrap();
    assert_eq!(depart(&w, &m, 2, None), Err(Error::MemberAlreadyPaid));

    // `Transparent` pays no member.
    let w = world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
    });
    let m = with_list(&w);
    w.contract.lock();
    assert_eq!(depart(&w, &m, 0, None), Err(Error::DirectPayoutsDisabled));
}

#[test]
fn redistribution_is_fixed_once_settle_opens_member_payouts() {
    let w = deal(DepartedMemberPolicy::RedistributeProRata, 0);
    let m = with_list(&w);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(depart(&w, &m, 0, None), Err(Error::RedistributionFixed));
}

// ===========================================================================
// #382 — the member claim window and the sweep of unclaimed shares
// ===========================================================================

#[test]
fn the_sweep_sends_every_unclaimed_share_to_the_cooperative() {
    let w = deal(DepartedMemberPolicy::ToCooperative, WINDOW);
    let m = with_list(&w);
    let alice = Address::generate(&w.env);
    w.contract.bind_member_wallet(&hash(&w.env, 1), &alice);
    w.drive_to_delivered();
    w.contract.settle();
    let deadline = w.contract.get_member_payouts().claim_deadline;
    assert_eq!(deadline, w.now() + WINDOW);

    assert_eq!(claim(&w, &m, 0), Ok(OWN[0]));
    w.set_time(deadline + 1);
    let coop_before = w.token.balance(&w.cooperative);
    assert_eq!(w.contract.sweep_unclaimed_member_shares(), OWN[1] + OWN[2]);
    // One event per unclaimed member of a stored list, then the total.
    assert_eq!(count_named(&w, "member_share_swept"), 2);
    assert!(emitted(
        &w,
        MemberShareSwept {
            member_hash: hash(&w.env, 2),
            amount: OWN[1],
        }
    ));
    assert!(emitted(
        &w,
        UnclaimedSharesSwept {
            members_unclaimed: 2,
            amount: OWN[1] + OWN[2],
            recipient: w.cooperative.clone(),
        }
    ));
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        OWN[1] + OWN[2]
    );
    // The member who claimed in time keeps what they were paid.
    assert_eq!(w.token.balance(&alice), OWN[0]);
    assert_eq!(w.token.balance(&w.contract.address), 0);

    // After the sweep: no claim, no second sweep.
    assert_eq!(claim(&w, &m, 1), Err(Error::MemberSharesSwept));
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(),
        Err(Ok(Error::MemberSharesSwept))
    );
}

#[test]
fn behind_a_root_the_sweep_reports_only_the_total() {
    let w = deal(DepartedMemberPolicy::ToCooperative, WINDOW);
    let m = members(&w.env);
    let mut leaves = Vec::new(&w.env);
    for member in m.iter() {
        leaves.push_back(leaf_hash(&w.env, &member.member_hash, member.share_bps));
    }
    w.contract
        .set_allocation_root(&root_of(&w.env, &leaves).unwrap(), &3, &9_999);
    w.drive_to_delivered();
    w.contract.settle();
    w.set_time(w.contract.get_member_payouts().claim_deadline + 1);
    let reserve = w.contract.get_member_payouts().members_reserve;
    assert_eq!(w.contract.sweep_unclaimed_member_shares(), reserve);
    assert_eq!(count_named(&w, "member_share_swept"), 0);
    assert!(emitted(
        &w,
        UnclaimedSharesSwept {
            members_unclaimed: 3,
            amount: reserve,
            recipient: w.cooperative.clone(),
        }
    ));
}

#[test]
fn the_sweep_needs_a_closed_window_and_something_left() {
    // No window: claims never close, so nothing is ever swept.
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    let m = with_list(&w);
    w.drive_to_delivered();
    w.contract.settle();
    w.set_time(w.now() + 10 * WINDOW);
    assert_eq!(claim(&w, &m, 0), Ok(OWN[0]));
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(),
        Err(Ok(Error::ClaimWindowOpen))
    );

    // Everyone claimed in time: nothing to sweep.
    let w = deal(DepartedMemberPolicy::ToCooperative, WINDOW);
    let m = with_list(&w);
    w.drive_to_delivered();
    w.contract.settle();
    for i in 0..3 {
        claim(&w, &m, i).unwrap();
    }
    w.set_time(w.contract.get_member_payouts().claim_deadline + 1);
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(),
        Err(Ok(Error::NothingToSweep))
    );
}

#[test]
fn an_unclaimed_departed_share_is_swept_like_any_other() {
    let w = deal(DepartedMemberPolicy::ToEstate, WINDOW);
    let m = with_list(&w);
    let estate = Address::generate(&w.env);
    w.contract.lock();
    depart(&w, &m, 2, Some(estate.clone())).unwrap();
    delivered_after_lock(&w);
    w.contract.settle();
    w.set_time(w.contract.get_member_payouts().claim_deadline + 1);
    w.contract.sweep_unclaimed_member_shares();
    // The estate never claimed in time: the share goes to the cooperative.
    assert!(emitted(
        &w,
        MemberShareSwept {
            member_hash: hash(&w.env, 3),
            amount: OWN[2],
        }
    ));
    assert_eq!(w.token.balance(&estate), 0);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn a_member_without_a_wallet_is_still_paid_via_the_cooperative_in_the_window() {
    let w = deal(DepartedMemberPolicy::ToCooperative, WINDOW);
    let m = with_list(&w);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(claim(&w, &m, 1), Ok(OWN[1]));
    assert!(emitted(
        &w,
        MemberShareClaimed {
            member_hash: hash(&w.env, 2),
            index: 1,
            amount: OWN[1],
        }
    ));
    assert!(emitted(
        &w,
        MemberPaidViaCooperative {
            member_hash: hash(&w.env, 2),
            amount: OWN[1],
        }
    ));
}

mod conservation {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        /// #382: whatever subset of members claims before the window closes,
        /// claims plus the sweep move exactly the cooperative's settlement
        /// share out of the escrow, and leave nothing behind.
        #[test]
        fn claims_and_the_sweep_conserve_the_cooperative_share(
            claimed in proptest::collection::vec(any::<bool>(), 3),
            bound in proptest::collection::vec(any::<bool>(), 3),
        ) {
            let w = deal(DepartedMemberPolicy::ToCooperative, WINDOW);
            let m = with_list(&w);
            let wallets: std::vec::Vec<Address> =
                (0..3).map(|_| Address::generate(&w.env)).collect();
            for i in 0..3 {
                if bound[i] {
                    w.contract.bind_member_wallet(&hash(&w.env, i as u8 + 1), &wallets[i]);
                }
            }
            w.drive_to_delivered();
            let coop_before = w.token.balance(&w.cooperative);
            w.contract.settle();
            let mut paid_out = 0i128;
            for i in 0..3u32 {
                if claimed[i as usize] {
                    paid_out += claim(&w, &m, i).unwrap();
                }
            }
            w.set_time(w.contract.get_member_payouts().claim_deadline + 1);
            let swept = match w.contract.try_sweep_unclaimed_member_shares() {
                Ok(Ok(amount)) => amount,
                Err(Ok(Error::NothingToSweep)) => 0,
                other => panic!("unexpected sweep result: {other:?}"),
            };
            let to_wallets: i128 = wallets.iter().map(|a| w.token.balance(a)).sum();
            let to_coop = w.token.balance(&w.cooperative) - coop_before;
            prop_assert_eq!(to_wallets + to_coop, COOP_SHARE);
            prop_assert_eq!(w.token.balance(&w.contract.address), 0);
            prop_assert!(paid_out + swept <= COOP_SHARE - UNALLOCATED);
        }
    }
}

#[test]
fn oversized_or_over_100_percent_amendments_are_refused() {
    let w = deal(DepartedMemberPolicy::ToCooperative, 0);
    with_list(&w);
    w.contract.lock();
    // 201 members: one past `MAX_ALLOCATION_MEMBERS`.
    let mut too_many = Vec::new(&w.env);
    for i in 0..201u32 {
        let mut bytes = [0u8; 32];
        bytes[..4].copy_from_slice(&i.to_be_bytes());
        too_many.push_back(AllocationMember {
            member_hash: BytesN::from_array(&w.env, &bytes),
            share_bps: 1,
        });
    }
    assert_eq!(
        w.contract.try_amend_allocation(&too_many),
        Err(Ok(Error::AllocationTooLarge))
    );
    let mut over = Vec::new(&w.env);
    for n in [1u8, 2] {
        over.push_back(AllocationMember {
            member_hash: hash(&w.env, n),
            share_bps: 6_000,
        });
    }
    assert_eq!(
        w.contract.try_amend_allocation(&over),
        Err(Ok(Error::InvalidAllocation))
    );
    assert_eq!(
        w.contract.try_amend_allocation_root(
            &hash(&w.env, 9),
            &(harvestlock_escrow::MAX_ALLOCATION_ROOT_MEMBERS + 1),
            &9_999
        ),
        Err(Ok(Error::AllocationTooLarge))
    );
}

#[test]
fn nobody_can_be_marked_departed_after_the_sweep() {
    let w = deal(DepartedMemberPolicy::ToCooperative, WINDOW);
    let m = with_list(&w);
    w.drive_to_delivered();
    w.contract.settle();
    w.set_time(w.contract.get_member_payouts().claim_deadline + 1);
    w.contract.sweep_unclaimed_member_shares();
    assert_eq!(depart(&w, &m, 0, None), Err(Error::MemberSharesSwept));
}

#[test]
fn available_actions_advertise_claims_until_the_deadline_and_the_sweep_after_it() {
    use harvestlock_escrow::ActionDeadline;
    let w = deal(DepartedMemberPolicy::ToCooperative, WINDOW);
    let m = with_list(&w);
    w.drive_to_delivered();
    w.contract.settle();
    let deadline = w.contract.get_member_payouts().claim_deadline;
    let find = |name: &str| {
        w.contract
            .available_actions()
            .iter()
            .find(|a| a.function == soroban_sdk::Symbol::new(&w.env, name))
    };

    let claim_action = find("claim_member_payout").expect("claim advertised in the window");
    assert_eq!(claim_action.deadline, ActionDeadline::Inclusive(deadline));
    assert!(find("sweep_unclaimed_member_shares").is_none());

    w.set_time(deadline + 1);
    assert!(find("claim_member_payout").is_none());
    let sweep_action = find("sweep_unclaimed_member_shares").expect("sweep advertised after it");
    assert_eq!(sweep_action.deadline, ActionDeadline::Exclusive(deadline));

    w.contract.sweep_unclaimed_member_shares();
    assert!(find("claim_member_payout").is_none());
    assert!(find("sweep_unclaimed_member_shares").is_none());
    assert_eq!(claim(&w, &m, 0), Err(Error::MemberSharesSwept));
}
