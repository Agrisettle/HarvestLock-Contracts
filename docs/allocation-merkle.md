# Allocation committed as a Merkle root (#376)

`set_allocation` stores the cooperative's member list on chain: up to 200
`(member_hash, share_bps)` entries, read back whole by every call that needs
one member. `set_allocation_root` instead stores one 32-byte Merkle root over
the list plus two counters, and each member proves their own entry when their
payout is claimed. Committing 1,000 members costs what committing 200 costs,
and the list itself never goes on chain.

## Entry points

| Function | Auth | Status | Effect |
| --- | --- | --- | --- |
| `set_allocation_root(root, member_count, total_share_bps)` | cooperative | `Draft` only (same as `set_allocation`), once, and not if a `Vec` allocation exists | stores `AllocationRoot`, emits `allocation_root_committed` |
| `get_allocation_root()` | none | any | the stored `AllocationRoot`, or `None` |
| `claim_member_payout(index, member_hash, share_bps, proof)` | none (permissionless) | `Settled`, Rungs 2/3 | verifies the leaf against the root, pays the member once |

Validation is `set_allocation`'s: `1 <= member_count <= 100,000`
(`MAX_ALLOCATION_ROOT_MEMBERS`), `total_share_bps <= 10,000`, and a
commitment holds at most one allocation of either kind (`AllocationAlreadySet`).
The contract cannot check the shares inside the tree sum to
`total_share_bps`; instead every claim adds its share to a running total and
is refused (`InvalidAllocationProof`) once it would pass `total_share_bps` or
the funds reserved for members, so a malformed tree cannot overdraw anything.

## Encoding

The tree is RFC 9162's Merkle Tree Hash (Certificate Transparency v2, §2.1.1),
over the members in list order, with a domain-separated leaf:

```text
leaf(member)  = SHA-256(0x00 || "harvestlock.allocation.v1" || member_hash || share_bps)
node(l, r)    = SHA-256(0x01 || l || r)
MTH([d])      = leaf(d)
MTH(D[0..n])  = node(MTH(D[0..k]), MTH(D[k..n]))     k = largest power of two < n
```

| Part | Bytes | Encoding |
| --- | ---: | --- |
| leaf prefix | 1 | `0x00` |
| domain tag | 25 | ASCII `harvestlock.allocation.v1`, no terminator |
| `member_hash` | 32 | the salted member hash, raw (see [allocation-salt-analysis.md](./allocation-salt-analysis.md)) |
| `share_bps` | 4 | `u32`, big-endian |
| node prefix | 1 | `0x01`, followed by the two 32-byte children |

Why each choice:

- **`0x00` / `0x01` prefixes** separate leaves from interior nodes, so an
  interior node can never be presented as a leaf (the classic second-preimage
  attack on unprefixed trees). `tests/member_payouts.rs::an_interior_node_cannot_be_presented_as_a_leaf`.
- **The domain tag** binds a leaf to this contract's allocation format and its
  version. A tree built for anything else over the same 36 bytes cannot be
  replayed here, and a future format change bumps the suffix (`.v2`) so old
  and new proofs can never be confused.
- **Promote, don't duplicate.** An odd node moves up unchanged (RFC 9162),
  rather than being paired with itself (Bitcoin). Duplication lets two
  different lists — `[a, b, c]` and `[a, b, c, c]` — share a root.
- **`share_bps` big-endian** is the network byte order RFC 9162 uses, and
  what a reader expects in a hex dump.
- **SHA-256** because it is a Soroban host function (`env.crypto().sha256`),
  metered and cheap, and what every off-chain toolkit already has.

A one-member allocation's root is that member's leaf; its proof is empty.

## Proofs

A proof is the RFC 9162 audit path: the sibling hashes from the leaf up to the
root, `⌈log₂ n⌉` of them at most (8 for 200 members, 10 for 1,000, 17 for
100,000 — `MAX_ALLOCATION_PROOF_LEN`; a longer proof is refused before any
hashing). The contract verifies it with RFC 9162 §2.1.3.2, which uses the
claimed `index` and the **stored** `member_count` as the tree size: a proof is
valid for exactly one position, and each position is marked paid in a bitmap
the first time it is claimed (`MemberAlreadyPaid` after that). A wrong
sibling, a wrong share, a wrong index, a proof that is too short or too long,
or a member not in the tree all fail with the one error
`InvalidAllocationProof`.

## Off-chain: reference implementation and golden fixtures

[`tools/allocation-merkle`](../tools/allocation-merkle) is the TypeScript
reference implementation a cooperative (or its indexer) uses to build the
root it commits and the proof each member claims with. It needs no packages:
`node --test` with Node ≥ 22.18.

Shared golden fixtures pin the two implementations to each other:
[`contracts/escrow/tests/fixtures/allocation-merkle/members-N.json`](../contracts/escrow/tests/fixtures/allocation-merkle)
for N = 1, 2, 3, 7, 200 and 1,000, each with the member list, root and proofs.

```json
{
  "format": "harvestlock.allocation.v1",
  "member_count": 3,
  "total_share_bps": 10000,
  "members": [{ "member_hash": "<64 hex>", "share_bps": 3334 }, "…"],
  "root": "<64 hex>",
  "proofs": [{ "index": 0, "proof": ["<64 hex>", "…"] }, "…"]
}
```

- The TS suite fails if its output drifts from the files.
- `contracts/escrow/tests/allocation_merkle_fixtures.rs` fails if the
  contract's `allocation` module computes a different root or proof, and
  commits the 1,000-member root to a real escrow instance and pays claims made
  with the TS proofs.

## `set_allocation` is kept, not deprecated

The stored `Vec` remains the right tool for a small cooperative that wants its
member list readable on chain (`get_allocation`), which a root deliberately
is not. Nothing about it changes. The two are mutually exclusive on one
commitment, and `claim_member_payout` works with either: with a `Vec`
allocation it looks the member up by `index` and expects an empty proof.
Choose the root for more than ~50 members, for any member count above 200, or
whenever the list should stay off chain. Costs:
[gas-costs.md](./gas-costs.md#allocation-as-a-merkle-root-vs-the-stored-vec-376).
