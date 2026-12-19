// The golden fixtures shared with the Rust tests (#376): deterministic member
// lists of 1, 2, 3, 7, 200 and 1,000 members, their roots, and proofs for a
// spread of positions. `generate.ts` writes them; both test suites read them.

import { createHash } from "node:crypto";
import { bytesToHex, inclusionProof, root, type Member, LEAF_TAG } from "./merkle.ts";

export const SIZES = [1, 2, 3, 7, 200, 1000];

export interface Fixture {
  format: string;
  member_count: number;
  total_share_bps: number;
  members: Member[];
  root: string;
  proofs: { index: number; proof: string[] }[];
}

/** A member hash that looks like a real salted hash and is reproducible. */
function memberHash(i: number): string {
  return createHash("sha256").update(`harvestlock-fixture-member-${i}`).digest("hex");
}

/** 10_000 bps split as evenly as integers allow, the extra units first. */
export function members(n: number): Member[] {
  const base = Math.floor(10_000 / n);
  const extra = 10_000 - base * n;
  return Array.from({ length: n }, (_, i) => ({
    member_hash: memberHash(i),
    share_bps: base + (i < extra ? 1 : 0),
  }));
}

function provedIndices(n: number): number[] {
  if (n <= 7) return Array.from({ length: n }, (_, i) => i);
  const picks = [0, 1, n / 2 - 1, n / 2, n - 2, n - 1, 63, 64, 127, 128, 511, 512, 777];
  return [...new Set(picks.filter((i) => Number.isInteger(i) && i >= 0 && i < n))].sort((a, b) => a - b);
}

export function fixture(n: number): Fixture {
  const ms = members(n);
  return {
    format: LEAF_TAG,
    member_count: n,
    total_share_bps: ms.reduce((s, m) => s + m.share_bps, 0),
    members: ms,
    root: bytesToHex(root(ms)),
    proofs: provedIndices(n).map((index) => ({
      index,
      proof: inclusionProof(ms, index).map(bytesToHex),
    })),
  };
}

export function fileName(n: number): string {
  return `members-${n}.json`;
}
