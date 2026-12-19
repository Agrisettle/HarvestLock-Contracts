//! The member lifecycle on top of the Rung 2/3 member pool (#380–#383,
//! `docs/allocation-amendments.md`).
//!
//! - #380: joint allocation amendment — two signatures, same total, never
//!   after settlement or while disputed, a new root behind a root.
//! - #381: departed members — each `departed_member_policy` end to end,
//!   rounding included, before and after settlement.
//! - #382: the member claim window and the per-member sweep, with a
//!   conservation property over claims, departures and the sweep.
//! - #383: the member events each path emits (their shapes are pinned in
//!   `tests/events_snapshot.rs` and their cost in `tests/event_cost.rs`).
//!
//! Expected amounts are literals worked out by hand from the deal below, not
//! re-derived with the contract's own formulas.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::{
    AllocationAmended, AllocationMember, DepartedMemberPolicy, Error, MemberConsent,
    MemberDeparted, MemberShare, MemberShareRedirected, MemberShareSwept, PayoutRung,
    MAX_DEPARTED_MEMBERS, MAX_MEMBER_CLAIM_WINDOW_SECS, MAX_SWEEP_DISCLOSURES,
};
use soroban_sdk::testutils::{Address as _, Events as _, IssuerFlags, MockAuth};
use soroban_sdk::token::StellarAssetClient;
use soroban_sdk::xdr::{ContractEventBody, ScVal};
use soroban_sdk::{Address, BytesN, Env, IntoVal, Vec};

/// A deal whose settlement payment is odd, so every split has a remainder.
const TOTAL: i128 = 1_000_003;
/// What `settle` owes the cooperative at full delivery: `TOTAL` less the two
/// 15% advances (`150,000` each, floored).
const SETTLEMENT: i128 = 700_003;
/// Three members of 3,333 bps each: 9,999 bps allocated. The Rung 2 pool is
/// floor(700,003 × 9,999 / 10,000) = 699,932; the cooperative keeps 71.
const SHARE: u32 = 3_333;
const POOL: i128 = 699_932;
const UNALLOCATED: i128 = 71;
/// Each member's share: floor(699,932 × 3,333 / 9,999) = 233,310.
const EACH: i128 = 233_310;
/// What flooring three shares leaves: 699,932 − 3 × 233,310.
const REMAINDER: i128 = 2;

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn deal(rung: PayoutRung, policy: DepartedMemberPolicy, member_window: u64) -> World {
    world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
            .payout(rung, 0, 0)
            .members(policy, member_window)
    })
}

fn rung2(policy: DepartedMemberPolicy) -> World {
    deal(PayoutRung::MemberClaims, policy, 0)
}

fn leaves_of(w: &World, shares: &[u32]) -> std::vec::Vec<MemberLeaf> {
    shares
        .iter()
        .enumerate()
        .map(|(i, share_bps)| MemberLeaf {
            member_hash: hash(&w.env, i as u8 + 1),
            share_bps: *share_bps,
            wallet: Address::generate(&w.env),
        })
        .collect()
}

fn three(w: &World) -> std::vec::Vec<MemberLeaf> {
    leaves_of(w, &[SHARE, SHARE, SHARE])
}

fn list(env: &Env, leaves: &[MemberLeaf]) -> Vec<AllocationMember> {
    let mut v = Vec::new(env);
    for l in leaves {
        v.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    v
}

/// Record `leaves` and, behind a Rung 2/3 deal, commit their root.
fn commit(w: &World, leaves: &[MemberLeaf]) -> std::vec::Vec<Vec<BytesN<32>>> {
    w.contract.set_allocation(&list(&w.env, leaves));
    let (root, proofs) = allocation_tree(&w.env, leaves);
    w.contract.set_allocation_root(&root);
    proofs
}

fn claim(w: &World, leaf: &MemberLeaf, proof: &Vec<BytesN<32>>) -> Result<i128, Error> {
    match w
        .contract
        .try_claim_share(&leaf.member_hash, &leaf.share_bps, &leaf.wallet, proof)
    {
        Ok(Ok(amount)) => Ok(amount),
        Err(Ok(e)) => Err(e),
        other => panic!("unexpected claim result: {other:?}"),
    }
}

fn depart(w: &World, leaf: &MemberLeaf, estate: Option<&Address>) -> Result<(), Error> {
    match w
        .contract
        .try_mark_member_departed(&leaf.member_hash, &estate.cloned(), &None)
    {
        Ok(Ok(())) => Ok(()),
        Err(Ok(e)) => Err(e),
        other => panic!("unexpected departure result: {other:?}"),
    }
}

fn close_window(w: &World) {
    let deadline = w.contract.get_member_pool().unwrap().claim_deadline;
    w.set_time(deadline + 1);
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

/// How many events named `name` the last invocation emitted.
fn count_named(w: &World, name: &str) -> usize {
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

/// Asserts that `call` fails for every proper subset of signers given.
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
// #380 — joint allocation amendment
// ===========================================================================

/// The same 9,999 bps, divided differently, with a fourth member.
fn reweighted(w: &World) -> std::vec::Vec<MemberLeaf> {
    leaves_of(w, &[3_000, 3_500, 2_499, 1_000])
}

#[test]
fn an_amendment_needs_both_the_buyer_and_the_cooperative() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    commit(&w, &three(&w));
    w.contract.lock();
    let amended = reweighted(&w);
    let members = list(&w.env, &amended);
    let (root, _) = allocation_tree(&w.env, &amended);
    let new_root = Some(root);
    let stranger = Address::generate(&w.env);
    refused_with_only(
        &w,
        "amend_allocation",
        (members.clone(), new_root.clone()).into_val(&w.env),
        &[
            std::vec![&w.buyer],
            std::vec![&w.cooperative],
            std::vec![&stranger, &w.cooperative],
        ],
        || {
            w.contract
                .try_amend_allocation(&members, &new_root)
                .is_err()
        },
    );
    assert_eq!(w.contract.get_allocation_version(), 1);

    let invoke = mock_invoke(
        &w.contract.address,
        "amend_allocation",
        (members.clone(), new_root.clone()).into_val(&w.env),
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
    assert_eq!(w.contract.amend_allocation(&members, &new_root), 2);
    assert!(emitted(
        &w,
        AllocationAmended {
            version: 2,
            member_count: 4,
            total_share_bps: 9_999,
            root: new_root.clone(),
        }
    ));
    w.env.mock_all_auths();
    assert_eq!(w.contract.get_allocation(), members);
    let commitment = w.contract.get_allocation_root().unwrap();
    assert_eq!(Some(commitment.root), new_root);
    assert_eq!(commitment.member_count, 4);
    assert_eq!(commitment.total_share_bps, 9_999);
}

#[test]
fn an_amendment_is_refused_after_settlement_and_while_disputed() {
    let w = world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
    });
    let leaves = three(&w);
    w.contract.set_allocation(&list(&w.env, &leaves));
    let amended = list(&w.env, &reweighted(&w));
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);
    assert_eq!(
        w.contract.try_amend_allocation(&amended, &None),
        Err(Ok(Error::InvalidState))
    );

    let w = world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
    });
    w.contract
        .set_allocation(&list(&w.env, &leaves_of(&w, &[SHARE; 3])));
    w.drive_to_delivered();
    // Delivered is the last status an amendment is accepted from.
    let amended = list(&w.env, &reweighted(&w));
    assert_eq!(w.contract.amend_allocation(&amended, &None), 2);
    w.contract.settle();
    assert_eq!(
        w.contract.try_amend_allocation(&amended, &None),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(w.contract.get_allocation_version(), 2);
}

#[test]
fn an_amendment_may_only_re_divide_the_same_total() {
    let w = world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
    });
    assert_eq!(w.contract.get_allocation_version(), 0);
    let some = list(&w.env, &reweighted(&w));
    assert_eq!(
        w.contract.try_amend_allocation(&some, &None),
        Err(Ok(Error::AllocationNotSet))
    );
    w.contract.set_allocation(&list(&w.env, &three(&w)));
    assert_eq!(w.contract.get_allocation_version(), 1);

    // 9,999 → 10,000: resizing the share is not an amendment.
    let bigger = list(&w.env, &leaves_of(&w, &[5_000, 5_000]));
    assert_eq!(
        w.contract.try_amend_allocation(&bigger, &None),
        Err(Ok(Error::AllocationTotalChanged))
    );
    let smaller = list(&w.env, &leaves_of(&w, &[5_000, 4_998]));
    assert_eq!(
        w.contract.try_amend_allocation(&smaller, &None),
        Err(Ok(Error::AllocationTotalChanged))
    );
    let over = list(&w.env, &leaves_of(&w, &[9_999, 1]));
    assert_eq!(
        w.contract.try_amend_allocation(&over, &None),
        Err(Ok(Error::AllocationTotalChanged))
    );
    let way_over = list(&w.env, &leaves_of(&w, &[10_000, 1]));
    assert_eq!(
        w.contract.try_amend_allocation(&way_over, &None),
        Err(Ok(Error::InvalidAllocation))
    );
    assert_eq!(
        w.contract.try_amend_allocation(&Vec::new(&w.env), &None),
        Err(Ok(Error::InvalidAllocation))
    );
    let mut too_many = Vec::new(&w.env);
    for i in 0..201u32 {
        let mut h = [0u8; 32];
        h[..4].copy_from_slice(&i.to_be_bytes());
        too_many.push_back(AllocationMember {
            member_hash: BytesN::from_array(&w.env, &h),
            share_bps: 0,
        });
    }
    assert_eq!(
        w.contract.try_amend_allocation(&too_many, &None),
        Err(Ok(Error::AllocationTooLarge))
    );
    // Nothing above changed anything.
    assert_eq!(w.contract.get_allocation_version(), 1);
    assert_eq!(w.contract.get_allocation().len(), 3);
}

#[test]
fn the_root_must_move_with_the_list() {
    // Rung 1 has no root to give.
    let w = world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
    });
    let leaves = three(&w);
    w.contract.set_allocation(&list(&w.env, &leaves));
    let (root, _) = allocation_tree(&w.env, &leaves);
    assert_eq!(
        w.contract
            .try_amend_allocation(&list(&w.env, &leaves), &Some(root.clone())),
        Err(Ok(Error::PayoutRungMismatch))
    );

    // Rung 2 before its root is committed: commit it instead.
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    w.contract.set_allocation(&list(&w.env, &leaves));
    let (root, _) = allocation_tree(&w.env, &leaves);
    assert_eq!(
        w.contract
            .try_amend_allocation(&list(&w.env, &leaves), &Some(root)),
        Err(Ok(Error::AllocationRootNotSet))
    );

    // Behind a root, an amendment without a new one would leave the old
    // root committing to the old list.
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    commit(&w, &three(&w));
    assert_eq!(
        w.contract
            .try_amend_allocation(&list(&w.env, &reweighted(&w)), &None),
        Err(Ok(Error::AmendmentRootRequired))
    );
}

#[test]
fn settlement_pays_the_latest_version_and_old_proofs_stop_working() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let old = three(&w);
    let old_proofs = commit(&w, &old);
    w.drive_to_delivered();
    let amended = reweighted(&w);
    let (root, proofs) = allocation_tree(&w.env, &amended);
    assert_eq!(
        w.contract
            .amend_allocation(&list(&w.env, &amended), &Some(root)),
        2
    );
    w.contract.settle();
    assert_eq!(w.contract.get_member_pool().unwrap().remaining, POOL);

    // An old leaf no longer reconstructs the committed root.
    assert_eq!(claim(&w, &old[0], &old_proofs[0]), Err(Error::InvalidProof));
    // floor(699,932 × share / 9,999) for 3,000 / 3,500 / 2,499 / 1,000.
    let expected = [210_000i128, 245_000, 174_930, 70_000];
    for (i, l) in amended.iter().enumerate() {
        assert_eq!(claim(&w, l, &proofs[i]), Ok(expected[i]));
    }
    close_window(&w);
    // 699,932 − 699,930.
    assert_eq!(w.contract.sweep_member_pool(), 2);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn an_amendment_is_refused_once_a_member_has_departed() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    commit(&w, &leaves);
    w.contract.lock();
    depart(&w, &leaves[1], None).unwrap();
    let amended = reweighted(&w);
    let (root, _) = allocation_tree(&w.env, &amended);
    assert_eq!(
        w.contract
            .try_amend_allocation(&list(&w.env, &amended), &Some(root)),
        Err(Ok(Error::AllocationHasDepartures))
    );
}

// ===========================================================================
// #381 — departed members, each policy end to end
// ===========================================================================

#[test]
fn to_cooperative_adds_the_departed_share_to_the_cooperatives_settlement() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    depart(&w, &leaves[1], None).unwrap();
    assert!(emitted(
        &w,
        MemberDeparted {
            member_hash: leaves[1].member_hash.clone(),
            share_bps: SHARE,
            voluntary: false,
            policy: DepartedMemberPolicy::ToCooperative,
        }
    ));
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert!(emitted(
        &w,
        MemberShareRedirected {
            member_hash: leaves[1].member_hash.clone(),
            recipient: w.cooperative.clone(),
            amount: EACH,
            policy: DepartedMemberPolicy::ToCooperative,
        }
    ));
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        UNALLOCATED + EACH
    );
    let pool = w.contract.get_member_pool().unwrap();
    assert_eq!(pool.remaining, POOL - EACH);
    assert_eq!(pool.claimed_count, 1);
    assert!(w.contract.get_departed_members().get(0).unwrap().resolved);

    // The departed member cannot also claim; the others are unaffected.
    assert_eq!(
        claim(&w, &leaves[1], &proofs[1]),
        Err(Error::MemberAlreadyDeparted)
    );
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), Ok(EACH));
    assert_eq!(claim(&w, &leaves[2], &proofs[2]), Ok(EACH));
    close_window(&w);
    assert_eq!(w.contract.sweep_member_pool(), REMAINDER);
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        SETTLEMENT - 2 * EACH
    );
}

#[test]
fn to_estate_pays_the_estate_wallet_the_members_own_share() {
    let w = rung2(DepartedMemberPolicy::ToEstate);
    let leaves = three(&w);
    let proofs = commit(&w, &leaves);
    let estate = Address::generate(&w.env);
    w.drive_to_delivered();
    depart(&w, &leaves[0], Some(&estate)).unwrap();
    let record = w.contract.get_departed_members().get(0).unwrap();
    assert_eq!(record.estate_wallet, Some(estate.clone()));
    assert_eq!(record.share_bps, SHARE);
    assert!(!record.voluntary);
    assert!(!record.resolved);

    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert!(emitted(
        &w,
        MemberShareRedirected {
            member_hash: leaves[0].member_hash.clone(),
            recipient: estate.clone(),
            amount: EACH,
            policy: DepartedMemberPolicy::ToEstate,
        }
    ));
    assert_eq!(w.token.balance(&estate), EACH);
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, UNALLOCATED);
    assert_eq!(
        claim(&w, &leaves[0], &proofs[0]),
        Err(Error::MemberAlreadyDeparted)
    );
    assert_eq!(claim(&w, &leaves[1], &proofs[1]), Ok(EACH));
    assert_eq!(claim(&w, &leaves[2], &proofs[2]), Ok(EACH));
    close_window(&w);
    assert_eq!(w.contract.sweep_member_pool(), REMAINDER);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

/// An estate wallet that cannot receive must not block settlement: its share
/// stays in the pool, unresolved, and is swept to the cooperative.
#[test]
fn an_estate_that_cannot_receive_falls_back_to_the_sweep() {
    let w = rung2(DepartedMemberPolicy::ToEstate);
    let leaves = three(&w);
    commit(&w, &leaves);
    let estate = Address::generate(&w.env);
    w.issuer
        .as_ref()
        .expect("SAC-backed world")
        .set_flag(IssuerFlags::RevocableFlag);
    let admin = StellarAssetClient::new(&w.env, &w.token.address);
    admin.mint(&estate, &1);
    admin.set_authorized(&estate, &false);
    w.drive_to_delivered();
    depart(&w, &leaves[2], Some(&estate)).unwrap();

    w.contract.settle();
    assert_eq!(count_named(&w, "member_share_redirected"), 0);
    assert_eq!(w.token.balance(&estate), 1);
    assert!(!w.contract.get_departed_members().get(0).unwrap().resolved);
    assert_eq!(w.contract.get_member_pool().unwrap().remaining, POOL);

    close_window(&w);
    let coop_before = w.token.balance(&w.cooperative);
    assert_eq!(w.contract.sweep_unclaimed_member_shares(&0), POOL);
    // Every member, the unreachable estate's included, is disclosed.
    assert_eq!(count_named(&w, "member_share_swept"), 3);
    assert!(emitted(
        &w,
        MemberShareSwept {
            member_hash: leaves[2].member_hash.clone(),
            amount: EACH,
        }
    ));
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, POOL);
}

#[test]
fn redistribute_pro_rata_divides_the_departed_share_among_the_rest() {
    let w = rung2(DepartedMemberPolicy::RedistributeProRata);
    // 2,000 + 3,333 + 4,666 = 9,999 bps: the same pool of 699,932.
    let leaves = leaves_of(&w, &[2_000, 3_333, 4_666]);
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    depart(&w, &leaves[1], None).unwrap();
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert!(emitted(
        &w,
        MemberShareRedirected {
            member_hash: leaves[1].member_hash.clone(),
            recipient: w.contract.address.clone(),
            amount: EACH,
            policy: DepartedMemberPolicy::RedistributeProRata,
        }
    ));
    // The cooperative is paid only its unallocated part: the departed share
    // stays with the members.
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, UNALLOCATED);
    assert_eq!(w.contract.get_member_pool().unwrap().remaining, POOL);
    // Divided by the remaining 6,666 bps:
    // floor(699,932 × 2,000 / 6,666) = floor(210,000.6) = 210,000;
    // floor(699,932 × 4,666 / 6,666) = floor(489,931.9) = 489,931.
    assert_eq!(w.contract.quote_share(&2_000), 210_000);
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), Ok(210_000));
    assert_eq!(claim(&w, &leaves[2], &proofs[2]), Ok(489_931));
    assert_eq!(
        claim(&w, &leaves[1], &proofs[1]),
        Err(Error::MemberAlreadyDeparted)
    );
    close_window(&w);
    // 699,932 − 699,931: rounding only, and disclosed as such.
    assert_eq!(w.contract.sweep_unclaimed_member_shares(&0), 1);
    assert!(emitted(
        &w,
        harvestlock_escrow::AllocationRemainder {
            amount: 1,
            recipient: w.cooperative.clone(),
        }
    ));
    assert_eq!(count_named(&w, "member_share_swept"), 0);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn redistribute_pro_rata_with_nobody_left_pays_the_cooperative() {
    let w = rung2(DepartedMemberPolicy::RedistributeProRata);
    let leaves = three(&w);
    commit(&w, &leaves);
    w.drive_to_delivered();
    for l in &leaves {
        depart(&w, l, None).unwrap();
    }
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, SETTLEMENT);
    assert_eq!(w.contract.get_member_pool(), None);
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(&0),
        Err(Ok(Error::NothingToSweep))
    );
}

#[test]
fn a_departure_after_settlement_pays_at_once_or_is_refused() {
    // ToCooperative: an unclaimed member's share goes to the cooperative now.
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), Ok(EACH));
    assert_eq!(
        depart(&w, &leaves[0], None),
        Err(Error::MemberAlreadyClaimed)
    );
    let coop_before = w.token.balance(&w.cooperative);
    depart(&w, &leaves[1], None).unwrap();
    assert!(emitted(
        &w,
        MemberShareRedirected {
            member_hash: leaves[1].member_hash.clone(),
            recipient: w.cooperative.clone(),
            amount: EACH,
            policy: DepartedMemberPolicy::ToCooperative,
        }
    ));
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, EACH);
    assert!(w.contract.has_claimed(&leaves[1].member_hash));
    assert_eq!(
        claim(&w, &leaves[1], &proofs[1]),
        Err(Error::MemberAlreadyClaimed)
    );
    let pool = w.contract.get_member_pool().unwrap();
    assert_eq!(pool.remaining, POOL - 2 * EACH);
    assert_eq!(pool.claimed_count, 2);
    // Once the window has closed, the sweep owns what is left.
    close_window(&w);
    assert_eq!(depart(&w, &leaves[2], None), Err(Error::ClaimWindowClosed));
    w.contract.sweep_member_pool();
    assert_eq!(depart(&w, &leaves[2], None), Err(Error::ClaimWindowClosed));

    // ToEstate: paid straight to the estate.
    let w = rung2(DepartedMemberPolicy::ToEstate);
    let leaves = three(&w);
    commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    let estate = Address::generate(&w.env);
    depart(&w, &leaves[2], Some(&estate)).unwrap();
    assert_eq!(w.token.balance(&estate), EACH);

    // RedistributeProRata: the others' shares were fixed at funding.
    let w = rung2(DepartedMemberPolicy::RedistributeProRata);
    let leaves = three(&w);
    commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(
        depart(&w, &leaves[2], None),
        Err(Error::RedistributionFixed)
    );
}

#[test]
fn a_departure_on_rung_1_is_recorded_only() {
    let w = world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new()
    });
    let leaves = three(&w);
    w.contract.set_allocation(&list(&w.env, &leaves));
    w.drive_to_delivered();
    w.contract.settle();
    // Settled, with no member pool: the cooperative distributes off chain.
    let coop_before = w.token.balance(&w.cooperative);
    depart(&w, &leaves[0], None).unwrap();
    assert_eq!(w.token.balance(&w.cooperative), coop_before);
    assert_eq!(w.contract.get_departed_members().len(), 1);
    assert!(!w.contract.get_departed_members().get(0).unwrap().resolved);
}

#[test]
fn push_shares_skips_a_departed_member() {
    let w = deal(
        PayoutRung::DirectByDefault,
        DepartedMemberPolicy::RedistributeProRata,
        0,
    );
    let leaves = three(&w);
    let proofs = commit(&w, &leaves);
    for l in &leaves {
        w.contract.bind_member_wallet(&l.member_hash, &l.wallet);
    }
    w.drive_to_delivered();
    depart(&w, &leaves[0], None).unwrap();
    w.contract.settle();
    // Rung 3, no margin: the pool is the whole 700,003, divided by the
    // remaining 6,666 bps: floor(700,003 × 3,333 / 6,666) = 350,001.
    let mut page = Vec::new(&w.env);
    for (i, l) in leaves.iter().enumerate() {
        page.push_back(MemberShare {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
            wallet: l.wallet.clone(),
            proof: proofs[i].clone(),
        });
    }
    assert_eq!(w.contract.push_shares(&page), 2);
    assert_eq!(w.token.balance(&leaves[0].wallet), 0);
    assert_eq!(w.token.balance(&leaves[1].wallet), 350_001);
    assert_eq!(w.token.balance(&leaves[2].wallet), 350_001);
}

#[test]
fn the_policy_and_window_are_fixed_at_initialize_and_validated() {
    let w = deal(
        PayoutRung::MemberClaims,
        DepartedMemberPolicy::ToEstate,
        3 * 24 * 60 * 60,
    );
    let view = w.contract.get_commitment_view();
    assert_eq!(view.schema_version, 5);
    assert_eq!(
        view.terms.departed_member_policy,
        DepartedMemberPolicy::ToEstate
    );
    assert_eq!(view.terms.member_claim_window_secs, 3 * 24 * 60 * 60);

    // The defaults read back as the behaviour before these terms existed.
    let w = world_with_terms(Terms::new());
    let view = w.contract.get_commitment_view();
    assert_eq!(
        view.terms.departed_member_policy,
        DepartedMemberPolicy::ToCooperative
    );
    assert_eq!(view.terms.member_claim_window_secs, 0);

    assert_eq!(
        try_initialize(Terms::new().members(
            DepartedMemberPolicy::ToCooperative,
            MAX_MEMBER_CLAIM_WINDOW_SECS + 1
        )),
        Err(Ok(Error::InvalidMemberClaimWindow))
    );
    assert_eq!(
        try_initialize(Terms::new().members(
            DepartedMemberPolicy::RedistributeProRata,
            MAX_MEMBER_CLAIM_WINDOW_SECS
        )),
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
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    commit(&w, &leaves);
    w.contract.lock();
    let member = leaves[1].member_hash.clone();
    let stranger = Address::generate(&w.env);
    refused_with_only(
        &w,
        "mark_member_departed",
        (member.clone(), None::<Address>, None::<MemberConsent>).into_val(&w.env),
        &[
            std::vec![&w.buyer],
            std::vec![&w.cooperative],
            std::vec![&stranger, &w.buyer],
        ],
        || {
            w.contract
                .try_mark_member_departed(&member, &None, &None)
                .is_err()
        },
    );
    assert!(w.contract.get_departed_members().is_empty());
    depart(&w, &leaves[1], None).unwrap();
    assert_eq!(w.contract.get_departed_members().len(), 1);
}

#[test]
fn a_voluntary_departure_also_needs_the_members_own_wallet() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    let proofs = commit(&w, &leaves);
    w.contract.lock();
    let member = leaves[0].member_hash.clone();
    let consent = Some(MemberConsent {
        wallet: leaves[0].wallet.clone(),
        proof: proofs[0].clone(),
    });
    refused_with_only(
        &w,
        "mark_member_departed",
        (member.clone(), None::<Address>, consent.clone()).into_val(&w.env),
        &[std::vec![&w.buyer, &w.cooperative]],
        || {
            w.contract
                .try_mark_member_departed(&member, &None, &consent)
                .is_err()
        },
    );
    // A wallet the root does not commit to is refused, signed or not.
    let impostor = Some(MemberConsent {
        wallet: leaves[1].wallet.clone(),
        proof: proofs[0].clone(),
    });
    assert_eq!(
        w.contract
            .try_mark_member_departed(&member, &None, &impostor),
        Err(Ok(Error::InvalidProof))
    );

    let invoke = mock_invoke(
        &w.contract.address,
        "mark_member_departed",
        (member.clone(), None::<Address>, consent.clone()).into_val(&w.env),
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
        MockAuth {
            address: &leaves[0].wallet,
            invoke: &invoke,
        },
    ]);
    w.contract.mark_member_departed(&member, &None, &consent);
    w.env.mock_all_auths();
    assert!(w.contract.get_departed_members().get(0).unwrap().voluntary);

    // Without a root there is no committed wallet to check against.
    let w = world_with_terms(Terms::new());
    let leaves = three(&w);
    w.contract.set_allocation(&list(&w.env, &leaves));
    assert_eq!(
        w.contract.try_mark_member_departed(
            &leaves[0].member_hash,
            &None,
            &Some(MemberConsent {
                wallet: leaves[0].wallet.clone(),
                proof: Vec::new(&w.env),
            })
        ),
        Err(Ok(Error::MemberConsentUnverifiable))
    );
}

#[test]
fn the_estate_wallet_must_fit_the_policy() {
    let w = rung2(DepartedMemberPolicy::ToEstate);
    let leaves = three(&w);
    commit(&w, &leaves);
    assert_eq!(
        depart(&w, &leaves[0], None),
        Err(Error::InvalidEstateWallet)
    );
    let coop = w.cooperative.clone();
    assert_eq!(
        depart(&w, &leaves[0], Some(&coop)),
        Err(Error::InvalidEstateWallet)
    );
    let this = w.contract.address.clone();
    assert_eq!(
        depart(&w, &leaves[0], Some(&this)),
        Err(Error::InvalidEstateWallet)
    );

    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    commit(&w, &leaves);
    let estate = Address::generate(&w.env);
    assert_eq!(
        depart(&w, &leaves[0], Some(&estate)),
        Err(Error::InvalidEstateWallet)
    );
}

#[test]
fn departures_follow_the_lifecycle_rules() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    assert_eq!(depart(&w, &leaves[0], None), Err(Error::AllocationNotSet));
    commit(&w, &leaves);
    let outsider = MemberLeaf {
        member_hash: hash(&w.env, 99),
        share_bps: SHARE,
        wallet: Address::generate(&w.env),
    };
    assert_eq!(
        depart(&w, &outsider, None),
        Err(Error::MemberNotInAllocation)
    );
    depart(&w, &leaves[0], None).unwrap();
    assert_eq!(
        depart(&w, &leaves[0], None),
        Err(Error::MemberAlreadyDeparted)
    );
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);
    assert_eq!(depart(&w, &leaves[1], None), Err(Error::InvalidState));

    // The list is bounded.
    let w = world_with_terms(Terms::new());
    let many = leaves_of(&w, &[100; 21]);
    w.contract.set_allocation(&list(&w.env, &many));
    for l in many.iter().take(MAX_DEPARTED_MEMBERS as usize) {
        depart(&w, l, None).unwrap();
    }
    assert_eq!(
        depart(&w, &many[20], None),
        Err(Error::TooManyDepartedMembers)
    );
}

// ===========================================================================
// #382 — the member claim window and the sweep
// ===========================================================================

#[test]
fn the_member_claim_window_sets_the_pool_deadline() {
    let window = 3 * 24 * 60 * 60;
    let w = deal(
        PayoutRung::MemberClaims,
        DepartedMemberPolicy::ToCooperative,
        window,
    );
    commit(&w, &three(&w));
    w.drive_to_delivered();
    let now = w.now();
    w.contract.settle();
    assert_eq!(
        w.contract.get_member_pool().unwrap().claim_deadline,
        now + window
    );

    // `0` keeps the tranche claim window every commitment used before.
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    commit(&w, &three(&w));
    w.drive_to_delivered();
    let now = w.now();
    w.contract.settle();
    assert_eq!(
        w.contract.get_member_pool().unwrap().claim_deadline,
        now + WINDOW
    );
}

#[test]
fn the_sweep_names_every_unclaimed_member_once() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), Ok(EACH));
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(&0),
        Err(Ok(Error::ClaimWindowOpen))
    );
    close_window(&w);
    let coop_before = w.token.balance(&w.cooperative);
    assert_eq!(
        w.contract.sweep_unclaimed_member_shares(&0),
        2 * EACH + REMAINDER
    );
    assert_eq!(count_named(&w, "member_share_swept"), 2);
    for l in &leaves[1..] {
        assert!(emitted(
            &w,
            MemberShareSwept {
                member_hash: l.member_hash.clone(),
                amount: EACH,
            }
        ));
    }
    assert_eq!(count_named(&w, "member_pool_swept"), 1);
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        2 * EACH + REMAINDER
    );
    // Members who claimed are unaffected; claims after the sweep fail.
    assert_eq!(w.token.balance(&leaves[0].wallet), EACH);
    assert_eq!(
        claim(&w, &leaves[1], &proofs[1]),
        Err(Error::ClaimWindowClosed)
    );
    // Each member is disclosed once.
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(&0),
        Err(Ok(Error::NothingToSweep))
    );
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn the_sweep_pages_through_a_large_allocation() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    // 45 members of 222 bps: 9,990 bps. Pool floor(700,003 × 9,990 /
    // 10,000) = 699,302; each floor(699,302 × 222 / 9,990) = 15,540.
    let leaves = leaves_of(&w, &[222; 45]);
    commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    close_window(&w);
    assert_eq!(w.contract.sweep_unclaimed_member_shares(&0), 699_302);
    assert_eq!(
        count_named(&w, "member_share_swept"),
        MAX_SWEEP_DISCLOSURES as usize
    );
    // A disclosure-only page moves nothing.
    assert_eq!(w.contract.sweep_unclaimed_member_shares(&7), 0);
    assert_eq!(count_named(&w, "member_share_swept"), 7);
    assert!(emitted(
        &w,
        MemberShareSwept {
            member_hash: leaves[26].member_hash.clone(),
            amount: 15_540,
        }
    ));
    assert_eq!(w.contract.sweep_unclaimed_member_shares(&500), 0);
    assert_eq!(count_named(&w, "member_share_swept"), 18);
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(&0),
        Err(Ok(Error::NothingToSweep))
    );
}

#[test]
fn the_sweep_discloses_after_a_plain_sweep_too() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    close_window(&w);
    assert_eq!(w.contract.sweep_member_pool(), POOL);
    // The money has moved; the disclosure has not.
    assert_eq!(w.contract.sweep_unclaimed_member_shares(&0), 0);
    assert_eq!(count_named(&w, "member_share_swept"), 3);
}

#[test]
fn the_sweep_needs_a_settled_pool_and_a_closed_window() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    commit(&w, &three(&w));
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(&0),
        Err(Ok(Error::InvalidState))
    );
    let w = world_with_terms(Terms::new());
    w.contract.set_allocation(&list(&w.env, &three(&w)));
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(&0),
        Err(Ok(Error::AllocationRootNotSet))
    );
}

#[test]
fn a_departed_share_resolved_by_its_policy_is_not_swept() {
    let w = rung2(DepartedMemberPolicy::ToCooperative);
    let leaves = three(&w);
    commit(&w, &leaves);
    w.drive_to_delivered();
    depart(&w, &leaves[2], None).unwrap();
    w.contract.settle();
    close_window(&w);
    assert_eq!(
        w.contract.sweep_unclaimed_member_shares(&0),
        2 * EACH + REMAINDER
    );
    assert_eq!(count_named(&w, "member_share_swept"), 2);
    assert!(!emitted(
        &w,
        MemberShareSwept {
            member_hash: leaves[2].member_hash.clone(),
            amount: EACH,
        }
    ));
    assert_eq!(count_named(&w, "member_pool_swept"), 1);
}

mod conservation {
    use super::*;
    use proptest::prelude::*;

    fn policy(n: u8) -> DepartedMemberPolicy {
        match n % 3 {
            0 => DepartedMemberPolicy::ToCooperative,
            1 => DepartedMemberPolicy::ToEstate,
            _ => DepartedMemberPolicy::RedistributeProRata,
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        /// #382: whichever members depart and whichever claim, under every
        /// policy, settlement plus claims plus the sweep move exactly the
        /// cooperative's settlement payment out of the escrow and leave
        /// nothing behind.
        #[test]
        fn claims_departures_and_the_sweep_conserve_the_settlement(
            which in 0u8..3,
            departed in proptest::collection::vec(any::<bool>(), 3),
            claimed in proptest::collection::vec(any::<bool>(), 3),
            shares in proptest::collection::vec(1u32..3_000, 3),
        ) {
            let w = rung2(policy(which));
            let leaves = leaves_of(&w, &shares);
            let proofs = commit(&w, &leaves);
            let estates: std::vec::Vec<Address> =
                (0..3).map(|_| Address::generate(&w.env)).collect();
            w.drive_to_delivered();
            for i in 0..3 {
                if departed[i] {
                    let estate = (policy(which) == DepartedMemberPolicy::ToEstate)
                        .then(|| estates[i].clone());
                    depart(&w, &leaves[i], estate.as_ref()).unwrap();
                }
            }
            let coop_before = w.token.balance(&w.cooperative);
            w.contract.settle();
            for i in 0..3 {
                if claimed[i] {
                    let r = claim(&w, &leaves[i], &proofs[i]);
                    if departed[i] {
                        prop_assert_eq!(r, Err(Error::MemberAlreadyDeparted));
                    } else {
                        prop_assert!(r.is_ok());
                    }
                }
            }
            if let Some(pool) = w.contract.get_member_pool() {
                w.set_time(pool.claim_deadline + 1);
                w.contract.sweep_unclaimed_member_shares(&0);
            }
            let to_members: i128 = leaves.iter().map(|l| w.token.balance(&l.wallet)).sum();
            let to_estates: i128 = estates.iter().map(|a| w.token.balance(a)).sum();
            let to_coop = w.token.balance(&w.cooperative) - coop_before;
            prop_assert_eq!(to_members + to_estates + to_coop, SETTLEMENT);
            prop_assert_eq!(w.token.balance(&w.contract.address), 0);
        }
    }
}
