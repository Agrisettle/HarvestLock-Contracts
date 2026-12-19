/**
 * Golden fixtures for the allocation tree (#376), shared with the contract's
 * Rust tests: `contracts/escrow/tests/allocation_merkle_fixtures.rs` reads the
 * same files and checks the contract's own `allocation_leaf` /
 * `allocation_node` / `allocation_root_from_proof` reach the same leaves, root
 * and proofs. If the two languages ever disagree about one byte, one of the
 * two suites fails here, not at a member's claim.
 *
 *   node fixtures.ts           # rewrite the fixtures (only when §5 changes)
 *   node --test merkle.test.ts # checks this code still reproduces them
 *
 * Everything is derived from fixed seeds, so a rewrite is byte-identical
 * unless the encoding changed.
 */
import { createHash } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Keypair, StrKey } from '@stellar/stellar-sdk';
import { buildAllocationTree, leafHash, type Member } from './merkle.ts';

export const SIZES = [1, 2, 3, 7, 200, 1000];

export const FIXTURE_DIR = join(
  dirname(fileURLToPath(import.meta.url)),
  '../../../contracts/escrow/tests/fixtures/allocation-merkle',
);

export type Fixture = {
  format: string;
  member_count: number;
  total_share_bps: number;
  members: { member_hash: string; share_bps: number; wallet: string; leaf: string }[];
  root: string;
  proofs: { member_hash: string; proof: string[] }[];
};

function seed(label: string): Buffer {
  return createHash('sha256').update(label).digest();
}

/** Every fourth member's wallet is a contract (`C...`), the rest accounts. */
function wallet(i: number): string {
  return i % 4 === 3
    ? StrKey.encodeContract(seed(`harvestlock-fixture-contract-${i}`))
    : Keypair.fromRawEd25519Seed(seed(`harvestlock-fixture-wallet-${i}`)).publicKey();
}

/** `n` members sharing 10,000 bps as evenly as integers allow. */
export function fixtureMembers(n: number): Member[] {
  const base = Math.floor(10_000 / n);
  const extra = 10_000 - base * n;
  return Array.from({ length: n }, (_, i) => ({
    memberHash: seed(`harvestlock-fixture-member-${i}`),
    shareBps: base + (i < extra ? 1 : 0),
    wallet: wallet(i),
  }));
}

function provedIndices(n: number): number[] {
  if (n <= 7) return Array.from({ length: n }, (_, i) => i);
  const picks = [0, 1, 2, 3, 63, 64, 127, 128, n / 2, n - 2, n - 1, 511, 512, 777];
  return [...new Set(picks.filter((i) => i >= 0 && i < n))].sort((a, b) => a - b);
}

export function fixture(n: number): Fixture {
  const members = fixtureMembers(n);
  const { root, proofs } = buildAllocationTree(members);
  return {
    format: 'sha256(0x00 || member_hash || be32(share_bps) || xdr(wallet)); node sha256(0x01 || lo || hi)',
    member_count: n,
    total_share_bps: members.reduce((s, m) => s + m.shareBps, 0),
    members: members.map((m) => ({
      member_hash: m.memberHash.toString('hex'),
      share_bps: m.shareBps,
      wallet: m.wallet,
      leaf: leafHash(m).toString('hex'),
    })),
    root: root.toString('hex'),
    proofs: provedIndices(n).map((i) => ({
      member_hash: members[i].memberHash.toString('hex'),
      proof: proofs[i].proof.map((p) => p.toString('hex')),
    })),
  };
}

export function fileName(n: number): string {
  return `members-${n}.json`;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  for (const n of SIZES) {
    writeFileSync(join(FIXTURE_DIR, fileName(n)), JSON.stringify(fixture(n), null, 2) + '\n');
  }
  console.log(`wrote ${SIZES.length} fixtures to ${FIXTURE_DIR}`);
}
