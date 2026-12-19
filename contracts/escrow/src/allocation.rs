//! Allocation commitments and member payout arithmetic (#376, #377).
//!
//! Pure helpers with no storage access, so the tree encoding and the rounding
//! rule can be tested and mirrored off-chain (`tools/allocation-merkle`)
//! independently of the contract.
//!
//! # Merkle tree encoding (#376)
//!
//! The allocation is committed as the root of a binary Merkle tree over its
//! members, in list order, built exactly as RFC 9162 §2.1.1 (Certificate
//! Transparency v2) builds a Merkle Tree Hash:
//!
//! ```text
//! leaf(member)  = SHA-256(0x00 || "harvestlock.allocation.v1" || member_hash (32 bytes) || share_bps (u32, big-endian))
//! node(l, r)    = SHA-256(0x01 || l || r)
//! MTH([d])      = leaf(d)
//! MTH(D[0..n])  = node(MTH(D[0..k]), MTH(D[k..n]))   where k is the largest power of two < n
//! ```
//!
//! - The `0x00` / `0x01` prefixes separate leaves from interior nodes, so no
//!   interior node can be presented as a leaf (the second-preimage ambiguity
//!   between a 65-byte node preimage and a leaf preimage cannot arise: they
//!   differ in their first byte).
//! - The ASCII tag binds a leaf to this contract's allocation format and its
//!   version, so a tree built for another purpose over the same 36 bytes
//!   cannot be replayed as an allocation.
//! - An odd node is promoted, never duplicated (the RFC 9162 split rather than
//!   Bitcoin's duplicate-last-node rule), so two different member lists can
//!   never share a root by repeating their final member.
//!
//! An inclusion proof is the RFC 9162 audit path: sibling hashes from the leaf
//! upward. Verification (§2.1.3.2) uses the leaf's index and the tree size, so
//! a proof binds a member to exactly one position; the contract marks each
//! position paid at most once.

use soroban_sdk::{Bytes, BytesN, Env, Vec};

/// Domain tag hashed into every allocation leaf. Changing it is a new leaf
/// format: bump the version suffix and the off-chain mirror together.
pub const ALLOCATION_LEAF_TAG: &[u8] = b"harvestlock.allocation.v1";

const LEAF_PREFIX: u8 = 0x00;
const NODE_PREFIX: u8 = 0x01;

/// `leaf(member_hash, share_bps)` as specified in the module docs.
pub fn leaf_hash(env: &Env, member_hash: &BytesN<32>, share_bps: u32) -> BytesN<32> {
    let mut preimage = Bytes::new(env);
    preimage.push_back(LEAF_PREFIX);
    preimage.extend_from_slice(ALLOCATION_LEAF_TAG);
    preimage.append(&Bytes::from(member_hash.clone()));
    preimage.extend_from_array(&share_bps.to_be_bytes());
    env.crypto().sha256(&preimage).into()
}

/// `node(left, right)` as specified in the module docs.
pub fn node_hash(env: &Env, left: &BytesN<32>, right: &BytesN<32>) -> BytesN<32> {
    let mut preimage = Bytes::new(env);
    preimage.push_back(NODE_PREFIX);
    preimage.append(&Bytes::from(left.clone()));
    preimage.append(&Bytes::from(right.clone()));
    env.crypto().sha256(&preimage).into()
}

/// RFC 9162 §2.1.3.2: whether `proof` places `leaf` at `index` in a tree of
/// `tree_size` leaves whose root is `root`.
///
/// Every failure mode (index out of range, a proof that is too short or too
/// long for the position, a wrong sibling) returns `false`; callers map that
/// to one error.
pub fn verify_inclusion(
    env: &Env,
    index: u32,
    tree_size: u32,
    leaf: BytesN<32>,
    proof: &Vec<BytesN<32>>,
    root: &BytesN<32>,
) -> bool {
    if index >= tree_size {
        return false;
    }
    let mut fn_ = index;
    let mut sn = tree_size - 1;
    let mut r = leaf;
    for p in proof.iter() {
        if sn == 0 {
            return false;
        }
        if fn_ & 1 == 1 || fn_ == sn {
            r = node_hash(env, &p, &r);
            if fn_ & 1 == 0 {
                while fn_ & 1 == 0 && fn_ != 0 {
                    fn_ >>= 1;
                    sn >>= 1;
                }
            }
        } else {
            r = node_hash(env, &r, &p);
        }
        fn_ >>= 1;
        sn >>= 1;
    }
    sn == 0 && r == *root
}

/// The root of a tree over `leaves`, in order (RFC 9162 §2.1.1). Test and
/// off-chain tooling only: the contract never builds a tree, it only verifies.
#[cfg(any(test, feature = "testutils"))]
pub fn root_of(env: &Env, leaves: &Vec<BytesN<32>>) -> Option<BytesN<32>> {
    root_of_range(env, leaves, 0, leaves.len())
}

/// The RFC 9162 §2.1.3.1 inclusion proof (audit path) for `leaves[index]`.
/// Test and off-chain tooling only, like [`root_of`].
#[cfg(any(test, feature = "testutils"))]
pub fn inclusion_proof(env: &Env, leaves: &Vec<BytesN<32>>, index: u32) -> Vec<BytesN<32>> {
    let mut proof = Vec::new(env);
    path(env, leaves, index, 0, leaves.len(), &mut proof);
    proof
}

#[cfg(any(test, feature = "testutils"))]
fn path(
    env: &Env,
    leaves: &Vec<BytesN<32>>,
    m: u32,
    start: u32,
    end: u32,
    out: &mut Vec<BytesN<32>>,
) {
    let n = end - start;
    if n <= 1 {
        return;
    }
    let k = largest_power_of_two_below(n);
    if m < k {
        path(env, leaves, m, start, start + k, out);
        if let Some(right) = root_of_range(env, leaves, start + k, end) {
            out.push_back(right);
        }
    } else {
        path(env, leaves, m - k, start + k, end, out);
        if let Some(left) = root_of_range(env, leaves, start, start + k) {
            out.push_back(left);
        }
    }
}

#[cfg(any(test, feature = "testutils"))]
fn root_of_range(env: &Env, leaves: &Vec<BytesN<32>>, start: u32, end: u32) -> Option<BytesN<32>> {
    let n = end - start;
    match n {
        0 => None,
        1 => leaves.get(start),
        _ => {
            let k = largest_power_of_two_below(n);
            let left = root_of_range(env, leaves, start, start + k)?;
            let right = root_of_range(env, leaves, start + k, end)?;
            Some(node_hash(env, &left, &right))
        }
    }
}

/// The largest power of two strictly less than `n` (`n >= 2`).
#[cfg(any(test, feature = "testutils"))]
fn largest_power_of_two_below(n: u32) -> u32 {
    let mut k = 1;
    while k << 1 < n {
        k <<= 1;
    }
    k
}

/// One member's payout from a members' pool (#377): the floor of their exact
/// share, `members_pool * share_bps / 10_000`.
///
/// Flooring per member, with everything the floors leave behind paid to the
/// cooperative and disclosed (`AllocationRemainder`), is the policy PRD §16.3
/// names. It depends on nothing but the member's own share, so it is the
/// same whatever order the members are listed or paid in, and no member ever
/// receives more than their exact share. See `docs/allocation-rounding.md`.
pub fn member_amount(members_pool: i128, share_bps: u32) -> i128 {
    members_pool * i128::from(share_bps) / 10_000
}

/// The part of `members_pool` held back for members whose shares sum to
/// `total_share_bps`: `floor(members_pool * total_share_bps / 10_000)`.
///
/// Because `floor(a) + floor(b) <= floor(a + b)`, the members' individual
/// floors never sum to more than this, so paying every member can never
/// overdraw it. What is left once every member is paid is the rounding
/// remainder, strictly less than the number of members.
pub fn members_reserve(members_pool: i128, total_share_bps: u32) -> i128 {
    members_pool * i128::from(total_share_bps) / 10_000
}
