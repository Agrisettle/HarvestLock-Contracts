//! Cross-language golden fixtures for the allocation Merkle tree (#376).
//!
//! `tools/allocation-merkle` (the TypeScript reference implementation) writes
//! `tests/fixtures/allocation-merkle/members-{1,2,3,7,200,1000}.json` and
//! checks it reproduces them; this suite checks the contract's own code
//! reaches the same roots and proofs from the same member lists, and that the
//! deployed entry points accept those off-chain proofs. Together: Rust and TS
//! produce identical roots, byte for byte.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::allocation::{
    inclusion_proof, leaf_hash, root_of, verify_inclusion, ALLOCATION_LEAF_TAG,
};
use harvestlock_escrow::PayoutRung;
use serde_json::Value;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::{Address, BytesN, Env, Vec};

const SIZES: [u32; 6] = [1, 2, 3, 7, 200, 1_000];

struct Fixture {
    member_count: u32,
    total_share_bps: u32,
    members: std::vec::Vec<([u8; 32], u32)>,
    root: [u8; 32],
    proofs: std::vec::Vec<(u32, std::vec::Vec<[u8; 32]>)>,
}

fn hex32(v: &Value) -> [u8; 32] {
    let s = v.as_str().expect("hex string");
    assert_eq!(s.len(), 64, "a 32-byte hash is 64 hex digits: {s}");
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex digit");
    }
    out
}

fn as_u32(v: &Value) -> u32 {
    u32::try_from(v.as_u64().expect("unsigned integer")).expect("fits u32")
}

fn load(n: u32) -> Fixture {
    let path = format!(
        "{}/tests/fixtures/allocation-merkle/members-{n}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(
        v["format"].as_str(),
        Some(std::str::from_utf8(ALLOCATION_LEAF_TAG).unwrap()),
        "{path}: fixture leaf format differs from the contract's"
    );
    Fixture {
        member_count: as_u32(&v["member_count"]),
        total_share_bps: as_u32(&v["total_share_bps"]),
        members: v["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (hex32(&m["member_hash"]), as_u32(&m["share_bps"])))
            .collect(),
        root: hex32(&v["root"]),
        proofs: v["proofs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    as_u32(&p["index"]),
                    p["proof"].as_array().unwrap().iter().map(hex32).collect(),
                )
            })
            .collect(),
    }
}

fn leaves(env: &Env, f: &Fixture) -> Vec<BytesN<32>> {
    let mut out = Vec::new(env);
    for (hash, share) in &f.members {
        out.push_back(leaf_hash(env, &BytesN::from_array(env, hash), *share));
    }
    out
}

fn proof_vec(env: &Env, proof: &[[u8; 32]]) -> Vec<BytesN<32>> {
    let mut out = Vec::new(env);
    for p in proof {
        out.push_back(BytesN::from_array(env, p));
    }
    out
}

#[test]
fn rust_and_typescript_produce_identical_roots_and_proofs() {
    let env = Env::default();
    env.cost_estimate().budget().reset_unlimited();
    for n in SIZES {
        let f = load(n);
        assert_eq!(f.member_count, n);
        assert_eq!(f.members.len() as u32, n);
        assert_eq!(
            f.total_share_bps,
            f.members.iter().map(|m| m.1).sum::<u32>()
        );

        let leaves = leaves(&env, &f);
        let root = root_of(&env, &leaves).unwrap();
        assert_eq!(root.to_array(), f.root, "root differs for {n} members");

        assert!(!f.proofs.is_empty());
        for (index, proof) in &f.proofs {
            let ours = inclusion_proof(&env, &leaves, *index);
            assert_eq!(
                ours,
                proof_vec(&env, proof),
                "proof differs: n={n} i={index}"
            );
            assert!(verify_inclusion(
                &env,
                *index,
                n,
                leaves.get(*index).unwrap(),
                &ours,
                &root
            ));
        }
    }
}

/// The deployed entry points, not only the library: commit the 1,000-member
/// fixture's root and claim with proofs produced off-chain by the TS tool.
#[test]
fn the_contract_pays_claims_made_with_off_chain_proofs() {
    let w = world_with_terms(Terms::new().payout(PayoutRung::DirectByDefault, 0, 0));
    let f = load(1_000);
    let env = &w.env;
    w.contract.set_allocation_root(
        &BytesN::from_array(env, &f.root),
        &f.member_count,
        &f.total_share_bps,
    );
    let (first_index, _) = f.proofs[0];
    let wallet = Address::generate(env);
    let first_hash = BytesN::from_array(env, &f.members[first_index as usize].0);
    w.contract.bind_member_wallet(&first_hash, &wallet);
    w.drive_to_delivered();
    w.contract.settle();

    let pool = w.contract.get_member_payouts().members_pool;
    for (index, proof) in &f.proofs {
        let (hash, share) = f.members[*index as usize];
        let paid = w.contract.claim_member_payout(
            index,
            &BytesN::from_array(env, &hash),
            &share,
            &proof_vec(env, proof),
        );
        assert_eq!(paid, pool * i128::from(share) / 10_000);
    }
    assert_eq!(
        w.token.balance(&wallet),
        pool * i128::from(f.members[first_index as usize].1) / 10_000
    );
    assert_eq!(
        w.contract.get_member_payouts().members_paid,
        f.proofs.len() as u32
    );
}
