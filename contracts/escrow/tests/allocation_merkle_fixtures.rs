//! Cross-language golden fixtures for the allocation tree (#376).
//!
//! `examples/ts/member-claim/fixtures.ts` writes
//! `tests/fixtures/allocation-merkle/members-{1,2,3,7,200,1000}.json` with the
//! TypeScript implementation members build their claims with, and its test
//! checks it still reproduces them. This suite checks the contract's own
//! `allocation_leaf`, `allocation_node` (through the shared tree builder) and
//! `allocation_root_from_proof` reach the same leaves, roots and proofs from
//! the same member lists — and that a deployed escrow pays claims made with
//! the TypeScript proofs. Together: Rust and TS produce identical roots.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::{
    allocation_leaf, allocation_root_from_proof, member_share, AllocationMember, PayoutRung,
};
use serde_json::Value;
use soroban_sdk::{Address, BytesN, Env, String, Vec};

const SIZES: [u32; 6] = [1, 2, 3, 7, 200, 1_000];

struct Fixture {
    member_count: u32,
    total_share_bps: u32,
    members: std::vec::Vec<([u8; 32], u32, std::string::String, [u8; 32])>,
    root: [u8; 32],
    proofs: std::vec::Vec<([u8; 32], std::vec::Vec<[u8; 32]>)>,
}

fn hex32(v: &Value) -> [u8; 32] {
    let s = v.as_str().expect("hex string");
    assert_eq!(s.len(), 64, "a 32-byte hash is 64 hex digits: {s}");
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex digit");
    }
    out
}

fn as_u32(v: &Value) -> u32 {
    u32::try_from(v.as_u64().expect("unsigned integer")).expect("fits u32")
}

fn load(n: u32) -> Fixture {
    let path = std::format!(
        "{}/tests/fixtures/allocation-merkle/members-{n}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
    Fixture {
        member_count: as_u32(&v["member_count"]),
        total_share_bps: as_u32(&v["total_share_bps"]),
        members: v["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    hex32(&m["member_hash"]),
                    as_u32(&m["share_bps"]),
                    m["wallet"].as_str().unwrap().to_owned(),
                    hex32(&m["leaf"]),
                )
            })
            .collect(),
        root: hex32(&v["root"]),
        proofs: v["proofs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    hex32(&p["member_hash"]),
                    p["proof"].as_array().unwrap().iter().map(hex32).collect(),
                )
            })
            .collect(),
    }
}

fn leaves(env: &Env, f: &Fixture) -> std::vec::Vec<MemberLeaf> {
    f.members
        .iter()
        .map(|(hash, share, wallet, _)| MemberLeaf {
            member_hash: BytesN::from_array(env, hash),
            share_bps: *share,
            wallet: Address::from_string(&String::from_str(env, wallet)),
        })
        .collect()
}

fn proof_vec(env: &Env, proof: &[[u8; 32]]) -> Vec<BytesN<32>> {
    let mut out = Vec::new(env);
    for p in proof {
        out.push_back(BytesN::from_array(env, p));
    }
    out
}

#[test]
fn rust_and_typescript_produce_identical_leaves_roots_and_proofs() {
    let env = Env::default();
    env.cost_estimate().budget().reset_unlimited();
    for n in SIZES {
        let f = load(n);
        assert_eq!(f.member_count, n);
        assert_eq!(f.members.len() as u32, n);
        let leaves = leaves(&env, &f);
        for (l, (_, _, wallet, leaf)) in leaves.iter().zip(&f.members) {
            assert_eq!(
                allocation_leaf(&env, &l.member_hash, l.share_bps, &l.wallet).to_array(),
                *leaf,
                "leaf differs for wallet {wallet}"
            );
        }
        let (root, proofs) = allocation_tree(&env, &leaves);
        assert_eq!(root.to_array(), f.root, "root differs for {n} members");

        assert!(!f.proofs.is_empty());
        for (hash, ts_proof) in &f.proofs {
            let i = f.members.iter().position(|m| &m.0 == hash).unwrap();
            let ts_proof = proof_vec(&env, ts_proof);
            assert_eq!(proofs[i], ts_proof, "proof differs: n={n} member {i}");
            let leaf = BytesN::from_array(&env, &f.members[i].3);
            assert_eq!(allocation_root_from_proof(&env, &leaf, &ts_proof), root);
        }
    }
}

/// The deployed entry points, not only the library: commit the 200-member
/// fixture (the most `set_allocation` records) and pay claims made with the
/// proofs the TypeScript tool produced.
#[test]
fn the_contract_pays_claims_made_with_off_chain_proofs() {
    let w = world_with_terms(Terms::new().payout(PayoutRung::MemberClaims, 0, 0));
    w.env.cost_estimate().budget().reset_unlimited();
    let f = load(200);
    let leaves = leaves(&w.env, &f);
    let mut allocation = Vec::new(&w.env);
    for l in &leaves {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
    w.contract
        .set_allocation_root(&BytesN::from_array(&w.env, &f.root));
    w.drive_to_delivered();
    w.contract.settle();

    let funded = w.contract.get_member_pool().unwrap().remaining;
    let mut paid_members = 0;
    for (hash, proof) in &f.proofs {
        let i = f.members.iter().position(|m| &m.0 == hash).unwrap();
        let l = &leaves[i];
        // The fixture's `G...` wallets are accounts that do not exist in this
        // test ledger, so the settlement token has no trustline to pay them
        // (the SAC refuses, error #13). A contract wallet needs none, and
        // every fourth fixture wallet is one.
        if !f.members[i].2.starts_with('C') {
            continue;
        }
        paid_members += 1;
        let paid = w.contract.claim_share(
            &l.member_hash,
            &l.share_bps,
            &l.wallet,
            &proof_vec(&w.env, proof),
        );
        assert_eq!(paid, member_share(funded, l.share_bps, f.total_share_bps));
        assert_eq!(w.token.balance(&l.wallet), paid);
    }
    assert!(
        paid_members >= 3,
        "the fixture should prove several contract wallets"
    );
}
