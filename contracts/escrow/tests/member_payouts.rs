//! Member payouts: the allocation Merkle root (#376), largest-remainder
//! rounding (#377), the Rung 2/3 settlement split (#378) and member wallet
//! binding (#379).
//!
//! Expected amounts are literals computed independently of the contract (see
//! `docs/allocation-rounding.md` for the worked example they come from), not
//! re-derived here with the contract's own formula.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::allocation::{inclusion_proof, leaf_hash, root_of, verify_inclusion};
use harvestlock_escrow::{
    AllocationMember, AllocationRemainder, AllocationRootCommitted, Error, MemberPaid,
    MemberPaidViaCooperative, MemberPayoutsOpened, MemberWalletBound, PayoutRung, Status,
    YieldConfig, YieldRecipient,
};
use soroban_sdk::testutils::{Address as _, AuthorizedFunction, Events as _, MockAuth};
use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, Event as _, IntoVal, Vec};

/// A deal whose remainder is odd, so the per-member split has a remainder.
/// See the module doc: every amount below is derived from this.
const TOTAL: i128 = 1_000_003;
/// What `settle` owes the cooperative on `TOTAL` at full delivery: the total
/// less the two 15% advances already claimed.
const COOP_SHARE: i128 = 700_003;
const SHARE: u32 = 3_333;

/// A contract wallet (`C...`): any contract can hold a member's payout.
#[contract]
pub struct ContractWallet;

#[contractimpl]
impl ContractWallet {
    pub fn ping(_env: Env) {}
}

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn deal(rung: PayoutRung, margin_bps: u32, cooldown: u64) -> World {
    world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new().payout(rung, margin_bps, cooldown)
    })
}

/// Three members of 3,333 bps each (99.99% allocated).
fn three_members(env: &Env) -> Vec<AllocationMember> {
    let mut v = Vec::new(env);
    for n in 1..=3u8 {
        v.push_back(AllocationMember {
            member_hash: hash(env, n),
            share_bps: SHARE,
        });
    }
    v
}

fn leaves_of(env: &Env, members: &Vec<AllocationMember>) -> Vec<BytesN<32>> {
    let mut leaves = Vec::new(env);
    for m in members.iter() {
        leaves.push_back(leaf_hash(env, &m.member_hash, m.share_bps));
    }
    leaves
}

fn commit_root(w: &World, members: &Vec<AllocationMember>) -> Vec<BytesN<32>> {
    let leaves = leaves_of(&w.env, members);
    let root = root_of(&w.env, &leaves).unwrap();
    let total: u32 = members.iter().map(|m| m.share_bps).sum();
    w.contract
        .set_allocation_root(&root, &members.len(), &total);
    leaves
}

fn claim(w: &World, members: &Vec<AllocationMember>, leaves: &Vec<BytesN<32>>, i: u32) -> i128 {
    let m = members.get(i).unwrap();
    let proof = inclusion_proof(&w.env, leaves, i);
    w.contract
        .claim_member_payout(&i, &m.member_hash, &m.share_bps, &proof)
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

fn signers(w: &World) -> std::vec::Vec<Address> {
    w.env
        .auths()
        .into_iter()
        .filter(|(_, inv)| {
            matches!(&inv.function, AuthorizedFunction::Contract((id, _, _)) if *id == w.contract.address)
        })
        .map(|(signer, _)| signer)
        .collect()
}

// ===========================================================================
// #376 — the allocation committed as a Merkle root
// ===========================================================================

fn members_n(env: &Env, n: u32) -> Vec<AllocationMember> {
    let mut v = Vec::new(env);
    for i in 0..n {
        let mut bytes = [0u8; 32];
        bytes[..4].copy_from_slice(&i.to_be_bytes());
        bytes[31] = 0xAA;
        v.push_back(AllocationMember {
            member_hash: BytesN::from_array(env, &bytes),
            // Any shares: membership, not the split, is under test here.
            share_bps: 1 + (i % 7),
        });
    }
    v
}

#[test]
fn proofs_verify_for_1_2_3_200_and_1000_members() {
    let env = Env::default();
    env.cost_estimate().budget().reset_unlimited();
    for n in [1u32, 2, 3, 200, 1_000] {
        let members = members_n(&env, n);
        let leaves = leaves_of(&env, &members);
        let root = root_of(&env, &leaves).unwrap();
        for i in 0..n {
            let m = members.get(i).unwrap();
            let proof = inclusion_proof(&env, &leaves, i);
            // RFC 9162: an audit path is at most ceil(log2(n)) hashes long.
            assert!(
                proof.len() <= 32 - (n - 1).leading_zeros().min(32),
                "n={n} i={i}"
            );
            assert!(
                verify_inclusion(
                    &env,
                    i,
                    n,
                    leaf_hash(&env, &m.member_hash, m.share_bps),
                    &proof,
                    &root
                ),
                "n={n}: member {i} does not verify"
            );
        }
    }
}

#[test]
fn tampered_proofs_and_wrong_shares_fail() {
    let env = Env::default();
    env.cost_estimate().budget().reset_unlimited();
    for n in [2u32, 3, 200, 1_000] {
        let members = members_n(&env, n);
        let leaves = leaves_of(&env, &members);
        let root = root_of(&env, &leaves).unwrap();
        for i in [0, n / 2, n - 1] {
            let m = members.get(i).unwrap();
            let leaf = leaf_hash(&env, &m.member_hash, m.share_bps);
            let proof = inclusion_proof(&env, &leaves, i);

            // A flipped bit in any sibling.
            for j in 0..proof.len() {
                let mut bytes = proof.get(j).unwrap().to_array();
                bytes[0] ^= 1;
                let mut bad = proof.clone();
                bad.set(j, BytesN::from_array(&env, &bytes));
                assert!(!verify_inclusion(&env, i, n, leaf.clone(), &bad, &root));
            }
            // A wrong share, a wrong member, the wrong position.
            let wrong_share = leaf_hash(&env, &m.member_hash, m.share_bps + 1);
            assert!(!verify_inclusion(&env, i, n, wrong_share, &proof, &root));
            let wrong_member = leaf_hash(&env, &hash(&env, 0xEE), m.share_bps);
            assert!(!verify_inclusion(&env, i, n, wrong_member, &proof, &root));
            assert!(!verify_inclusion(
                &env,
                (i + 1) % n,
                n,
                leaf.clone(),
                &proof,
                &root
            ));
            // An index past the tree, a different tree size.
            // (The tree size is the committed `member_count`, never the
            // caller's: RFC 9162 verifies against a size the verifier trusts.)
            assert!(!verify_inclusion(&env, n, n, leaf.clone(), &proof, &root));
            // A truncated and an extended proof.
            let mut short = proof.clone();
            short.pop_back();
            assert!(!verify_inclusion(&env, i, n, leaf.clone(), &short, &root));
            let mut long = proof.clone();
            long.push_back(root.clone());
            assert!(!verify_inclusion(&env, i, n, leaf.clone(), &long, &root));
        }
    }
}

/// The leaf and node preimages differ in their first byte (`0x00` / `0x01`),
/// so an interior node can never be passed off as a leaf: presenting the node
/// above two leaves, as if it were one member at a shallower position, fails.
#[test]
fn an_interior_node_cannot_be_presented_as_a_leaf() {
    let env = Env::default();
    let members = members_n(&env, 4);
    let leaves = leaves_of(&env, &members);
    let root = root_of(&env, &leaves).unwrap();
    // The 2-leaf subtree [0, 1] as a "leaf" of a 2-leaf tree whose other
    // leaf is the subtree [2, 3]: the right shape, the wrong domain.
    let right = root_of(
        &env,
        &soroban_sdk::vec![&env, leaves.get(2).unwrap(), leaves.get(3).unwrap()],
    )
    .unwrap();
    let left = root_of(
        &env,
        &soroban_sdk::vec![&env, leaves.get(0).unwrap(), leaves.get(1).unwrap()],
    )
    .unwrap();
    let proof = soroban_sdk::vec![&env, right];
    // As a raw hash it does reproduce the root…
    assert!(verify_inclusion(&env, 0, 2, left.clone(), &proof, &root));
    // …but the contract only ever verifies `leaf_hash(member, share)`, and no
    // (member, share) hashes to an interior node: the claim path cannot
    // express it. Against the real tree size the shortcut fails outright.
    assert!(!verify_inclusion(&env, 0, 4, left, &proof, &root));
}

#[test]
fn set_allocation_root_records_the_root_and_follows_set_allocations_rules() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let members = three_members(&w.env);
    let leaves = leaves_of(&w.env, &members);
    let root = root_of(&w.env, &leaves).unwrap();

    assert_eq!(
        w.contract.try_set_allocation_root(&root, &0, &9_999),
        Err(Ok(Error::InvalidAllocation))
    );
    assert_eq!(
        w.contract.try_set_allocation_root(&root, &3, &10_001),
        Err(Ok(Error::InvalidAllocation))
    );
    assert_eq!(
        w.contract.try_set_allocation_root(&root, &100_001, &9_999),
        Err(Ok(Error::AllocationTooLarge))
    );
    assert_eq!(
        w.contract.try_get_allocation_root(),
        Err(Ok(Error::AllocationNotSet))
    );

    let _ = w.env.auths();
    w.contract.set_allocation_root(&root, &3, &9_999);
    assert_eq!(signers(&w), std::vec![w.cooperative.clone()]);
    assert!(emitted(
        &w,
        AllocationRootCommitted {
            root: root.clone(),
            member_count: 3,
            total_share_bps: 9_999,
        }
    ));
    let stored = w.contract.get_allocation_root();
    assert_eq!(
        (stored.root, stored.member_count, stored.total_share_bps),
        (root.clone(), 3, 9_999)
    );

    // One-time, and exclusive with the stored list (in both orders).
    assert_eq!(
        w.contract.try_set_allocation_root(&root, &3, &9_999),
        Err(Ok(Error::AllocationAlreadySet))
    );
    assert_eq!(
        w.contract.try_set_allocation(&members),
        Err(Ok(Error::AllocationAlreadySet))
    );
    let w2 = deal(PayoutRung::OptInDirect, 0, 0);
    let members2 = three_members(&w2.env);
    let root2 = root_of(&w2.env, &leaves_of(&w2.env, &members2)).unwrap();
    w2.contract.set_allocation(&members2);
    assert_eq!(
        w2.contract.try_set_allocation_root(&root2, &3, &9_999),
        Err(Ok(Error::AllocationAlreadySet))
    );

    // Draft only.
    let w3 = deal(PayoutRung::Transparent, 0, 0);
    let root3 = root_of(&w3.env, &leaves_of(&w3.env, &three_members(&w3.env))).unwrap();
    w3.contract.lock();
    assert_eq!(
        w3.contract.try_set_allocation_root(&root3, &3, &9_999),
        Err(Ok(Error::InvalidState))
    );
}

// ===========================================================================
// #378 — the split each rung produces on the same deal
// ===========================================================================

/// Rung 1: settlement pays the cooperative its whole share; there is nothing
/// to claim, even with an allocation on record.
#[test]
fn rung_1_pays_the_cooperative_its_whole_share() {
    let w = deal(PayoutRung::Transparent, 0, 0);
    let members = three_members(&w.env);
    let leaves = commit_root(&w, &members);
    w.drive_to_delivered();
    let before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(w.token.balance(&w.cooperative) - before, COOP_SHARE);
    assert_eq!(w.token.balance(&w.contract.address), 0);

    let m = members.get(0).unwrap();
    let proof = inclusion_proof(&w.env, &leaves, 0);
    assert_eq!(
        w.contract
            .try_claim_member_payout(&0, &m.member_hash, &m.share_bps, &proof),
        Err(Ok(Error::MemberPayoutsNotOpen))
    );
    assert_eq!(
        w.contract.try_get_member_payouts(),
        Err(Ok(Error::MemberPayoutsNotOpen))
    );
}

/// Rung 2: members with a bound wallet are paid directly, the rest through
/// the cooperative; the cooperative keeps no margin.
#[test]
fn rung_2_pays_bound_members_directly_and_the_rest_via_the_cooperative() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let members = three_members(&w.env);
    let leaves = commit_root(&w, &members);
    let alice = Address::generate(&w.env);
    let carol = Address::generate(&w.env);
    w.contract.bind_member_wallet(&hash(&w.env, 1), &alice);
    w.contract.bind_member_wallet(&hash(&w.env, 3), &carol);
    w.drive_to_delivered();

    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    // Events are read from the last invocation, so before any balance call.
    assert!(emitted(
        &w,
        MemberPayoutsOpened {
            coop_margin: 0,
            members_pool: 700_003,
            members_reserve: 699_932,
        }
    ));
    // Unallocated 0.01% of the pool, paid at settlement.
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 71);
    assert_eq!(w.token.balance(&w.contract.address), 699_932);

    assert_eq!(claim(&w, &members, &leaves, 0), 233_310);
    assert!(emitted(
        &w,
        MemberPaid {
            member_hash: hash(&w.env, 1),
            wallet: alice.clone(),
            amount: 233_310,
        }
    ));
    assert_eq!(claim(&w, &members, &leaves, 1), 233_310);
    assert!(emitted(
        &w,
        MemberPaidViaCooperative {
            member_hash: hash(&w.env, 2),
            amount: 233_310,
        }
    ));
    assert_eq!(claim(&w, &members, &leaves, 2), 233_310);
    // The last claim closes the distribution and discloses the remainder.
    assert!(emitted(
        &w,
        AllocationRemainder {
            amount: 2,
            recipient: w.cooperative.clone(),
        }
    ));

    assert_eq!(w.token.balance(&alice), 233_310);
    assert_eq!(w.token.balance(&carol), 233_310);
    // 71 unallocated + 233,310 for the unbound member + 2 remainder.
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        71 + 233_310 + 2
    );
    // Nothing created, nothing stranded.
    assert_eq!(w.token.balance(&w.contract.address), 0);
    let st = w.contract.get_member_payouts();
    assert_eq!(
        (st.members_paid, st.paid, st.shares_paid_bps),
        (3, 699_930, 9_999)
    );
}

/// Rung 3: direct by default; the cooperative receives only its margin (plus
/// the unallocated part and the remainder, both disclosed). A member with no
/// bound wallet falls back to the cooperative, with an event saying so.
#[test]
fn rung_3_pays_members_directly_and_the_cooperative_only_its_margin() {
    let w = deal(PayoutRung::DirectByDefault, 500, 0);
    let members = three_members(&w.env);
    let leaves = commit_root(&w, &members);
    let wallets: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(&w.env)).collect();
    for (i, wallet) in wallets.iter().enumerate() {
        w.contract
            .bind_member_wallet(&hash(&w.env, i as u8 + 1), wallet);
    }
    w.drive_to_delivered();

    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert!(emitted(
        &w,
        MemberPayoutsOpened {
            coop_margin: 35_000,
            members_pool: 665_003,
            members_reserve: 664_936,
        }
    ));
    // 35,000 margin + 67 unallocated.
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 35_067);
    // Claims in reverse order: order changes nothing.
    for i in [2u32, 1, 0] {
        assert_eq!(claim(&w, &members, &leaves, i), 221_645);
    }
    // The last claim closes the distribution and discloses the remainder.
    assert!(emitted(
        &w,
        AllocationRemainder {
            amount: 1,
            recipient: w.cooperative.clone(),
        }
    ));
    for wallet in &wallets {
        assert_eq!(w.token.balance(wallet), 221_645);
    }
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 35_068);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn rung_3_falls_back_to_the_cooperative_for_a_member_without_a_wallet() {
    let w = deal(PayoutRung::DirectByDefault, 500, 0);
    let members = three_members(&w.env);
    let leaves = commit_root(&w, &members);
    w.drive_to_delivered();
    w.contract.settle();

    let coop_before = w.token.balance(&w.cooperative);
    assert_eq!(claim(&w, &members, &leaves, 1), 221_645);
    assert!(emitted(
        &w,
        MemberPaidViaCooperative {
            member_hash: hash(&w.env, 2),
            amount: 221_645,
        }
    ));
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 221_645);
}

/// The stored-list allocation pays the same way, with an empty proof.
#[test]
fn a_stored_list_allocation_pays_members_with_an_empty_proof() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let members = three_members(&w.env);
    w.contract.set_allocation(&members);
    w.drive_to_delivered();
    w.contract.settle();

    let m = members.get(0).unwrap();
    let empty = Vec::new(&w.env);
    let not_empty = soroban_sdk::vec![&w.env, hash(&w.env, 9)];
    assert_eq!(
        w.contract
            .try_claim_member_payout(&0, &m.member_hash, &m.share_bps, &not_empty),
        Err(Ok(Error::InvalidAllocationProof))
    );
    assert_eq!(
        w.contract
            .try_claim_member_payout(&3, &m.member_hash, &m.share_bps, &empty),
        Err(Ok(Error::InvalidAllocationProof))
    );
    assert_eq!(
        w.contract
            .claim_member_payout(&0, &m.member_hash, &m.share_bps, &empty),
        233_310
    );
}

#[test]
fn a_member_is_paid_once_and_only_with_their_own_share() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let members = three_members(&w.env);
    let leaves = commit_root(&w, &members);

    // Before settlement there is nothing to claim.
    let m = members.get(0).unwrap();
    let proof = inclusion_proof(&w.env, &leaves, 0);
    assert_eq!(
        w.contract
            .try_claim_member_payout(&0, &m.member_hash, &m.share_bps, &proof),
        Err(Ok(Error::InvalidState))
    );

    w.drive_to_delivered();
    w.contract.settle();
    // A bigger share than the member's leaf commits to.
    assert_eq!(
        w.contract
            .try_claim_member_payout(&0, &m.member_hash, &(m.share_bps + 1), &proof),
        Err(Ok(Error::InvalidAllocationProof))
    );
    let _ = w.env.auths();
    w.contract
        .claim_member_payout(&0, &m.member_hash, &m.share_bps, &proof);
    // Permissionless: nobody signs.
    assert!(signers(&w).is_empty());
    assert_eq!(
        w.contract
            .try_claim_member_payout(&0, &m.member_hash, &m.share_bps, &proof),
        Err(Ok(Error::MemberAlreadyPaid))
    );
}

/// The contract cannot sum the shares behind a root; a tree whose leaves
/// claim more than the declared total is stopped before it overdraws the
/// reserve held for members.
#[test]
fn a_malformed_tree_cannot_overdraw_the_reserve() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let mut members = Vec::new(&w.env);
    for n in 1..=2u8 {
        members.push_back(AllocationMember {
            member_hash: hash(&w.env, n),
            share_bps: 6_000,
        });
    }
    let leaves = leaves_of(&w.env, &members);
    let root = root_of(&w.env, &leaves).unwrap();
    // Declared as 6,000 bps in total, though the leaves sum to 12,000.
    w.contract.set_allocation_root(&root, &2, &6_000);
    w.drive_to_delivered();
    w.contract.settle();

    assert_eq!(claim(&w, &members, &leaves, 0), 420_001);
    let m = members.get(1).unwrap();
    let proof = inclusion_proof(&w.env, &leaves, 1);
    assert_eq!(
        w.contract
            .try_claim_member_payout(&1, &m.member_hash, &m.share_bps, &proof),
        Err(Ok(Error::InvalidAllocationProof))
    );
    // The reserve is intact for what the declared total covers.
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn payout_terms_are_validated_at_initialize() {
    for (rung, margin) in [
        (PayoutRung::DirectByDefault, 10_001),
        (PayoutRung::OptInDirect, 1),
        (PayoutRung::Transparent, 500),
    ] {
        let env = Env::default();
        env.mock_all_auths();
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token = create_token(&env, &Address::generate(&env)).0;
        let id = env.register(harvestlock_escrow::EscrowContract, ());
        let client = harvestlock_escrow::EscrowContractClient::new(&env, &id);
        let terms = commitment_terms(&env, &Terms::new().payout(rung, margin, 0));
        assert_eq!(
            client.try_initialize(
                &buyer,
                &cooperative,
                &warehouse,
                &token,
                &terms,
                &test_meta(&env),
                &None,
                &None
            ),
            Err(Ok(Error::InvalidCoopMargin)),
            "{rung:?} with {margin} bps"
        );
    }
}

#[test]
fn the_view_reports_the_rung_margin_and_cooldown() {
    let w = deal(PayoutRung::DirectByDefault, 750, 3_600);
    let view = w.contract.get_commitment_view();
    assert_eq!(view.schema_version, 4);
    assert_eq!(view.terms.payout_rung, PayoutRung::DirectByDefault);
    assert_eq!(view.terms.coop_margin_bps, 750);
    assert_eq!(view.terms.wallet_rebind_cooldown_secs, 3_600);

    let plain = deal(PayoutRung::Transparent, 0, 0);
    let view = plain.contract.get_commitment_view();
    assert_eq!(view.terms.payout_rung, PayoutRung::Transparent);
    assert_eq!(
        (
            view.terms.coop_margin_bps,
            view.terms.wallet_rebind_cooldown_secs
        ),
        (0, 0)
    );
}

#[test]
fn a_direct_rung_cannot_lock_without_an_allocation() {
    let w = deal(PayoutRung::DirectByDefault, 500, 0);
    assert_eq!(w.contract.try_lock(), Err(Ok(Error::AllocationRequired)));
    commit_root(&w, &three_members(&w.env));
    w.contract.lock();
    assert_eq!(w.status(), Status::Locked);
}

#[test]
fn a_direct_rung_refuses_a_yield_strategy() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let config = YieldConfig {
        pool: Address::generate(&w.env),
        recipient: YieldRecipient::Buyer,
        loss_bearer: harvestlock_escrow::LossBearer::Buyer,
        max_utilisation_bps: 10_000,
    };
    assert_eq!(
        w.contract.try_configure_yield(&config),
        Err(Ok(Error::YieldWithDirectPayouts))
    );
}

#[test]
fn available_actions_advertise_binding_and_claiming_only_when_they_apply() {
    let names = |w: &World| -> std::vec::Vec<soroban_sdk::Symbol> {
        w.contract
            .available_actions()
            .iter()
            .map(|a| a.function)
            .collect()
    };
    let sym = |w: &World, s: &str| soroban_sdk::Symbol::new(&w.env, s);

    let plain = deal(PayoutRung::Transparent, 0, 0);
    assert!(names(&plain).contains(&sym(&plain, "set_allocation_root")));
    assert!(!names(&plain).contains(&sym(&plain, "bind_member_wallet")));

    let w = deal(PayoutRung::OptInDirect, 0, 0);
    assert!(names(&w).contains(&sym(&w, "bind_member_wallet")));
    let members = three_members(&w.env);
    let leaves = commit_root(&w, &members);
    assert!(!names(&w).contains(&sym(&w, "set_allocation_root")));
    w.drive_to_delivered();
    w.contract.settle();
    assert!(names(&w).contains(&sym(&w, "claim_member_payout")));
    assert!(!names(&w).contains(&sym(&w, "bind_member_wallet")));
    for i in 0..3 {
        claim(&w, &members, &leaves, i);
    }
    // Every member paid: nothing left to claim.
    assert!(!names(&w).contains(&sym(&w, "claim_member_payout")));
}

// ===========================================================================
// #377 — order independence on the contract
// ===========================================================================

/// Reordering the member list never changes any member's payout.
#[test]
fn reordering_the_member_list_changes_no_payout() {
    let shares = [1_234u32, 5_001, 3_765];
    let pay = |order: [usize; 3]| -> std::vec::Vec<(u8, i128)> {
        let w = deal(PayoutRung::OptInDirect, 0, 0);
        let mut members = Vec::new(&w.env);
        for &k in &order {
            members.push_back(AllocationMember {
                member_hash: hash(&w.env, k as u8 + 1),
                share_bps: shares[k],
            });
        }
        let leaves = commit_root(&w, &members);
        w.drive_to_delivered();
        w.contract.settle();
        let mut out: std::vec::Vec<(u8, i128)> = (0..3u32)
            .map(|i| (order[i as usize] as u8, claim(&w, &members, &leaves, i)))
            .collect();
        out.sort();
        out
    };
    let a = pay([0, 1, 2]);
    assert_eq!(a, pay([2, 0, 1]));
    assert_eq!(a, pay([1, 2, 0]));
    assert_eq!(a, std::vec![(0, 86_380), (1, 350_071), (2, 263_551)]);
}

// ===========================================================================
// #379 — member wallet binding
// ===========================================================================

#[test]
fn binding_needs_a_direct_rung() {
    let w = deal(PayoutRung::Transparent, 0, 0);
    assert_eq!(
        w.contract
            .try_bind_member_wallet(&hash(&w.env, 1), &Address::generate(&w.env)),
        Err(Ok(Error::DirectPayoutsDisabled))
    );
}

#[test]
fn binding_takes_exactly_the_wallet_and_the_cooperative() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let wallet = Address::generate(&w.env);
    let _ = w.env.auths();
    w.contract.bind_member_wallet(&hash(&w.env, 1), &wallet);
    let mut got = signers(&w);
    got.sort();
    let mut want = std::vec![wallet.clone(), w.cooperative.clone()];
    want.sort();
    assert_eq!(got, want);
    assert!(emitted(
        &w,
        MemberWalletBound {
            member_hash: hash(&w.env, 1),
            wallet: wallet.clone(),
        }
    ));
    let bound = w.contract.get_member_wallet(&hash(&w.env, 1)).unwrap();
    assert_eq!(
        (bound.wallet, bound.bound_at),
        (wallet, w.env.ledger().timestamp())
    );
    assert_eq!(w.contract.get_member_wallet(&hash(&w.env, 2)), None);
}

/// The auth matrix: the member alone, the cooperative alone and a third
/// party are all refused.
#[test]
fn binding_by_the_member_alone_the_cooperative_alone_or_a_stranger_is_refused() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let member_hash = hash(&w.env, 1);
    let wallet = Address::generate(&w.env);
    let stranger = Address::generate(&w.env);
    let args = (member_hash.clone(), wallet.clone()).into_val(&w.env);
    let invoke = mock_invoke(&w.contract.address, "bind_member_wallet", args);

    for signers in [
        std::vec![&wallet],
        std::vec![&w.cooperative],
        std::vec![&stranger],
        std::vec![&stranger, &wallet],
    ] {
        let auths: std::vec::Vec<MockAuth> = signers
            .iter()
            .map(|a| MockAuth {
                address: a,
                invoke: &invoke,
            })
            .collect();
        w.env.mock_auths(&auths);
        assert!(
            w.contract
                .try_bind_member_wallet(&member_hash, &wallet)
                .is_err(),
            "bound with only {} signer(s)",
            signers.len()
        );
    }
    w.env.mock_auths(&[
        MockAuth {
            address: &wallet,
            invoke: &invoke,
        },
        MockAuth {
            address: &w.cooperative,
            invoke: &invoke,
        },
    ]);
    w.contract.bind_member_wallet(&member_hash, &wallet);
    assert!(w.contract.get_member_wallet(&member_hash).is_some());
}

#[test]
fn the_cooperative_or_this_contract_cannot_be_a_member_wallet() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    for wallet in [w.cooperative.clone(), w.contract.address.clone()] {
        assert_eq!(
            w.contract.try_bind_member_wallet(&hash(&w.env, 1), &wallet),
            Err(Ok(Error::InvalidMemberWallet))
        );
    }
}

#[test]
fn re_binding_inside_the_cooldown_fails_and_after_it_succeeds() {
    const COOLDOWN: u64 = 7 * 24 * 60 * 60;
    let w = deal(PayoutRung::OptInDirect, 0, COOLDOWN);
    let member = hash(&w.env, 1);
    let first = Address::generate(&w.env);
    let second = Address::generate(&w.env);
    w.contract.bind_member_wallet(&member, &first);

    w.advance(COOLDOWN - 1);
    assert_eq!(
        w.contract.try_bind_member_wallet(&member, &second),
        Err(Ok(Error::WalletRebindTooSoon))
    );
    assert_eq!(w.contract.get_member_wallet(&member).unwrap().wallet, first);

    w.advance(1);
    w.contract.bind_member_wallet(&member, &second);
    assert_eq!(
        w.contract.get_member_wallet(&member).unwrap().wallet,
        second
    );
    // The cooldown restarts from the new binding.
    assert_eq!(
        w.contract.try_bind_member_wallet(&member, &first),
        Err(Ok(Error::WalletRebindTooSoon))
    );
}

#[test]
fn without_a_cooldown_re_binding_is_immediate_but_still_two_party() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    let member = hash(&w.env, 1);
    w.contract
        .bind_member_wallet(&member, &Address::generate(&w.env));
    let next = Address::generate(&w.env);
    let _ = w.env.auths();
    w.contract.bind_member_wallet(&member, &next);
    assert_eq!(signers(&w).len(), 2);
    assert_eq!(w.contract.get_member_wallet(&member).unwrap().wallet, next);
}

#[test]
fn a_contract_wallet_can_be_bound_and_paid() {
    let w = deal(PayoutRung::DirectByDefault, 500, 0);
    let wallet = w.env.register(ContractWallet, ());
    assert!(wallet.to_string().to_string().starts_with('C'));
    let members = three_members(&w.env);
    let leaves = commit_root(&w, &members);
    let _ = w.env.auths();
    w.contract.bind_member_wallet(&hash(&w.env, 1), &wallet);
    assert!(signers(&w).contains(&wallet));
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(claim(&w, &members, &leaves, 0), 221_645);
    assert_eq!(w.token.balance(&wallet), 221_645);
}

#[test]
fn settlement_fixes_where_members_are_paid() {
    let w = deal(PayoutRung::OptInDirect, 0, 0);
    commit_root(&w, &three_members(&w.env));
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(
        w.contract
            .try_bind_member_wallet(&hash(&w.env, 1), &Address::generate(&w.env)),
        Err(Ok(Error::InvalidState))
    );
}
