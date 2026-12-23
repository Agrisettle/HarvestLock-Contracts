/**
 * The client half of the allocation commitment — `docs/transparency-ladder.md`
 * §5, in TypeScript.
 *
 * The contract only ever *verifies*: it rebuilds one leaf and walks one
 * sibling path. Building the tree, and therefore proving a member's share, is
 * a client job, and it has to agree with the contract's hashing byte for byte
 * or every proof fails. This module is that half, written from the spec rather
 * than translated from the Rust, so the two agreeing is evidence rather than
 * tautology.
 *
 * Three rules from §5 that are load-bearing and easy to get subtly wrong:
 *
 *   1. Leaves are prefixed 0x00, interior nodes 0x01 — domain separation, so
 *      no 64-byte leaf preimage can be passed off as an internal node.
 *   2. Leaves are sorted by hash, so the tree is a function of the data and
 *      two honest builders produce the same root.
 *   3. An odd node is promoted unchanged, never duplicated against itself.
 */
import { createHash } from 'node:crypto';
import { Address, xdr } from '@stellar/stellar-sdk';

/** One member of a cooperative's allocation, as the API serves it. */
export type Member = {
  /** 32-byte salted reference, hex or a Buffer. Never a bare phone number. */
  memberHash: Buffer;
  /** Basis points of the allocated payout. */
  shareBps: number;
  /** The member's Stellar address — what the claim is paid to. */
  wallet: string;
};

export type MemberProof = {
  member: Member;
  /** Bottom-up sibling path. Empty for a one-member tree. */
  proof: Buffer[];
};

const LEAF_PREFIX = Buffer.from([0x00]);
const NODE_PREFIX = Buffer.from([0x01]);

function sha256(...parts: Buffer[]): Buffer {
  const hash = createHash('sha256');
  for (const part of parts) hash.update(part);
  return hash.digest();
}

function be32(value: number): Buffer {
  if (!Number.isInteger(value) || value < 0 || value > 0xffffffff) {
    throw new Error(`share_bps must be a u32, got ${value}`);
  }
  const out = Buffer.alloc(4);
  out.writeUInt32BE(value);
  return out;
}

/**
 * The XDR encoding of an address, which is what the contract hashes.
 *
 * Specifically the **`ScVal`** encoding, not the bare `ScAddress`: soroban-sdk's
 * `Address::to_xdr` serialises the host value, so the bytes carry the four-byte
 * `SCV_ADDRESS` discriminant in front of the address itself. Using
 * `toScAddress()` here instead produces a 40-byte preimage against the
 * contract's 44, and every proof built from it fails verification — silently,
 * at claim time, against a real member's money. The cross-language vector in
 * `merkle.test.ts` exists to catch exactly that, and did.
 *
 * Encoding the whole value rather than raw key bytes is also what lets a
 * contract address — a smart wallet — commit as cleanly as a plain account.
 */
export function addressXdr(wallet: string): Buffer {
  return Buffer.from(
    new Address(wallet).toScVal().toXDR('raw') as unknown as Uint8Array,
  );
}

/** `sha256(0x00 || member_hash || be32(share_bps) || xdr(wallet))`. */
export function leafHash(member: Member): Buffer {
  if (member.memberHash.length !== 32) {
    throw new Error(`member_hash must be 32 bytes, got ${member.memberHash.length}`);
  }
  return sha256(
    LEAF_PREFIX,
    member.memberHash,
    be32(member.shareBps),
    addressXdr(member.wallet),
  );
}

/** `sha256(0x01 || lo || hi)` with the pair in ascending byte order. */
export function nodeHash(a: Buffer, b: Buffer): Buffer {
  const [lo, hi] = Buffer.compare(a, b) <= 0 ? [a, b] : [b, a];
  return sha256(NODE_PREFIX, lo, hi);
}

/** Recompute a root from a leaf and its sibling path, as the contract does. */
export function rootFromProof(leaf: Buffer, proof: Buffer[]): Buffer {
  return proof.reduce((node, sibling) => nodeHash(node, sibling), leaf);
}

/**
 * Build the tree over `members` and return the root plus every member's proof.
 *
 * Rejects a duplicate `member_hash`: two leaves for one member is either a
 * mistake in the cooperative's list or an attempt to claim twice, and the
 * sorted-leaf rule means a verifier could not tell them apart afterwards.
 */
export function buildAllocationTree(members: Member[]): {
  root: Buffer;
  proofs: MemberProof[];
} {
  if (members.length === 0) {
    throw new Error('an allocation tree needs at least one member');
  }
  const seen = new Set(members.map((m) => m.memberHash.toString('hex')));
  if (seen.size !== members.length) {
    throw new Error('duplicate member_hash in the allocation');
  }

  // Rule 2: sort by leaf hash, keeping each member's original index so the
  // caller gets proofs back in the order they passed members in.
  const sorted = members
    .map((member, index) => ({ member, index, hash: leafHash(member) }))
    .sort((a, b) => Buffer.compare(a.hash, b.hash));

  let level = sorted.map((entry) => entry.hash);
  const paths: Buffer[][] = sorted.map(() => []);
  let positions = sorted.map((_, i) => i);

  while (level.length > 1) {
    const next: Buffer[] = [];
    for (let i = 0; i < level.length; i += 2) {
      // Rule 3: an odd tail is promoted, not paired with itself.
      next.push(i + 1 < level.length ? nodeHash(level[i], level[i + 1]) : level[i]);
    }
    positions = positions.map((position, leafIndex) => {
      const sibling = position % 2 === 0 ? position + 1 : position - 1;
      if (sibling < level.length) paths[leafIndex].push(level[sibling]);
      return Math.floor(position / 2);
    });
    level = next;
  }

  const proofs: MemberProof[] = new Array(members.length);
  sorted.forEach((entry, sortedIndex) => {
    proofs[entry.index] = { member: entry.member, proof: paths[sortedIndex] };
  });
  return { root: level[0], proofs };
}

/** The proof for one member, by their `member_hash`. */
export function proofFor(members: Member[], memberHash: Buffer): MemberProof {
  const { proofs } = buildAllocationTree(members);
  const found = proofs.find((p) => p.member.memberHash.equals(memberHash));
  if (!found) {
    throw new Error(`member ${memberHash.toString('hex')} is not in this allocation`);
  }
  return found;
}

/** `Buffer` → the 32-byte `BytesN<32>` the bindings expect. */
export function toBytesN(value: Buffer): Buffer {
  if (value.length !== 32) throw new Error(`expected 32 bytes, got ${value.length}`);
  return value;
}

export { xdr };
