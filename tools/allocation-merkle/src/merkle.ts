// Reference implementation of the escrow's allocation Merkle tree (#376).
//
// Byte-for-byte the encoding in contracts/escrow/src/allocation.rs and
// docs/allocation-merkle.md:
//
//   leaf(member)  = SHA-256(0x00 || "harvestlock.allocation.v1" || member_hash (32 bytes) || share_bps (u32, big-endian))
//   node(l, r)    = SHA-256(0x01 || l || r)
//   MTH([d])      = leaf(d)
//   MTH(D[0..n])  = node(MTH(D[0..k]), MTH(D[k..n]))   k = largest power of two < n
//
// with RFC 9162 audit paths as inclusion proofs. No dependencies beyond Node.

import { createHash } from "node:crypto";

export const LEAF_TAG = "harvestlock.allocation.v1";

export interface Member {
  /** 32-byte salted member hash, hex. */
  member_hash: string;
  share_bps: number;
}

function sha256(...parts: Uint8Array[]): Uint8Array {
  const h = createHash("sha256");
  for (const p of parts) h.update(p);
  return new Uint8Array(h.digest());
}

export function hexToBytes(hex: string): Uint8Array {
  if (!/^[0-9a-f]*$/.test(hex) || hex.length % 2 !== 0) throw new Error(`not hex: ${hex}`);
  return Uint8Array.from(hex.match(/../g) ?? [], (b) => parseInt(b, 16));
}

export function bytesToHex(bytes: Uint8Array): string {
  return Buffer.from(bytes).toString("hex");
}

function u32be(n: number): Uint8Array {
  if (!Number.isInteger(n) || n < 0 || n > 0xffffffff) throw new Error(`not a u32: ${n}`);
  const b = new Uint8Array(4);
  new DataView(b.buffer).setUint32(0, n, false);
  return b;
}

export function leafHash(m: Member): Uint8Array {
  const hash = hexToBytes(m.member_hash);
  if (hash.length !== 32) throw new Error("member_hash must be 32 bytes");
  return sha256(Uint8Array.of(0x00), new TextEncoder().encode(LEAF_TAG), hash, u32be(m.share_bps));
}

export function nodeHash(left: Uint8Array, right: Uint8Array): Uint8Array {
  return sha256(Uint8Array.of(0x01), left, right);
}

function largestPowerOfTwoBelow(n: number): number {
  let k = 1;
  while (k * 2 < n) k *= 2;
  return k;
}

function mth(leaves: Uint8Array[], start: number, end: number): Uint8Array {
  const n = end - start;
  if (n === 1) return leaves[start];
  const k = largestPowerOfTwoBelow(n);
  return nodeHash(mth(leaves, start, start + k), mth(leaves, start + k, end));
}

/** The allocation root a cooperative passes to `set_allocation_root`. */
export function root(members: Member[]): Uint8Array {
  if (members.length === 0) throw new Error("an allocation has at least one member");
  return mth(members.map(leafHash), 0, members.length);
}

function path(leaves: Uint8Array[], m: number, start: number, end: number, out: Uint8Array[]): void {
  const n = end - start;
  if (n <= 1) return;
  const k = largestPowerOfTwoBelow(n);
  if (m < k) {
    path(leaves, m, start, start + k, out);
    out.push(mth(leaves, start + k, end));
  } else {
    path(leaves, m - k, start + k, end, out);
    out.push(mth(leaves, start, start + k));
  }
}

/** The proof member `index` passes to `claim_member_payout`. */
export function inclusionProof(members: Member[], index: number): Uint8Array[] {
  if (index < 0 || index >= members.length) throw new Error(`index ${index} out of range`);
  const out: Uint8Array[] = [];
  path(members.map(leafHash), index, 0, members.length, out);
  return out;
}

/** RFC 9162 §2.1.3.2, as `allocation::verify_inclusion` runs it on chain. */
export function verifyInclusion(
  index: number,
  treeSize: number,
  leaf: Uint8Array,
  proof: Uint8Array[],
  expectedRoot: Uint8Array,
): boolean {
  if (index >= treeSize) return false;
  let fn = index;
  let sn = treeSize - 1;
  let r = leaf;
  for (const p of proof) {
    if (sn === 0) return false;
    if ((fn & 1) === 1 || fn === sn) {
      r = nodeHash(p, r);
      if ((fn & 1) === 0) {
        while ((fn & 1) === 0 && fn !== 0) {
          fn >>>= 1;
          sn >>>= 1;
        }
      }
    } else {
      r = nodeHash(r, p);
    }
    fn >>>= 1;
    sn >>>= 1;
  }
  return sn === 0 && Buffer.from(r).equals(Buffer.from(expectedRoot));
}
