/**
 * Offline tests for the allocation tree. These need no network and no
 * contract: they pin the three §5 rules and the round trip from leaf to root,
 * which is what a broken proof in production would come down to.
 *
 *   node --test examples/ts/member-claim/merkle.test.ts
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { Keypair } from '@stellar/stellar-sdk';
import {
  buildAllocationTree,
  leafHash,
  nodeHash,
  proofFor,
  rootFromProof,
  type Member,
} from './merkle.ts';

// Real keypairs rather than hard-coded strkeys: the leaf commits to the
// address's XDR, so an address that does not parse is not a test fixture, it
// is a test that never ran.
const WALLETS = Array.from({ length: 5 }, () => Keypair.random().publicKey());

function member(n: number, shareBps = 1_000): Member {
  return {
    memberHash: Buffer.alloc(32, n),
    shareBps,
    wallet: WALLETS[n % WALLETS.length],
  };
}

function members(count: number): Member[] {
  return Array.from({ length: count }, (_, i) => member(i + 1));
}

test('every member proves against the root, at every tree size', () => {
  // Odd sizes are the interesting ones: they exercise the promoted-node rule.
  for (const size of [1, 2, 3, 4, 5, 7, 8, 9, 16, 17]) {
    const list = members(size);
    const { root, proofs } = buildAllocationTree(list);
    assert.equal(proofs.length, size);
    for (const { member: m, proof } of proofs) {
      assert.ok(
        rootFromProof(leafHash(m), proof).equals(root),
        `size ${size}: member ${m.memberHash[0]} failed to prove`,
      );
    }
  }
});

test('the root does not depend on the order members are listed in', () => {
  const list = members(6);
  const reversed = [...list].reverse();
  assert.ok(
    buildAllocationTree(list).root.equals(buildAllocationTree(reversed).root),
    'sorted leaves must make the root a function of the data alone',
  );
});

test('changing any committed field changes the root', () => {
  const base = buildAllocationTree(members(4)).root;
  const differentShare = members(4);
  differentShare[2] = { ...differentShare[2], shareBps: 9_999 };
  const differentWallet = members(4);
  differentWallet[2] = { ...differentWallet[2], wallet: WALLETS[4] };

  assert.ok(!buildAllocationTree(differentShare).root.equals(base), 'share_bps');
  assert.ok(!buildAllocationTree(differentWallet).root.equals(base), 'wallet');
});

test('a proof does not transfer to another member or another share', () => {
  const list = members(5);
  const { root, proofs } = buildAllocationTree(list);
  const victim = proofs[0];

  // Someone else's path.
  assert.ok(!rootFromProof(leafHash(victim.member), proofs[1].proof).equals(root));
  // The right path, an inflated share — the attack the leaf commits against.
  const inflated = { ...victim.member, shareBps: 9_000 };
  assert.ok(!rootFromProof(leafHash(inflated), victim.proof).equals(root));
  // The right path, someone else's wallet.
  const rerouted = { ...victim.member, wallet: WALLETS[4] };
  assert.ok(!rootFromProof(leafHash(rerouted), victim.proof).equals(root));
});

test('leaves and interior nodes are domain separated', () => {
  const a = Buffer.alloc(32, 1);
  const b = Buffer.alloc(32, 2);
  const asNode = nodeHash(a, b);
  const asLeaf = leafHash({ memberHash: a, shareBps: 1_000, wallet: WALLETS[0] });
  assert.ok(!asNode.equals(asLeaf));
  // And the node hash is order independent, which is what lets the proof omit
  // the leaf index.
  assert.ok(nodeHash(a, b).equals(nodeHash(b, a)));
});

test('a duplicate member is rejected rather than silently committed', () => {
  const list = [member(1), member(1, 2_000)];
  assert.throws(() => buildAllocationTree(list), /duplicate member_hash/);
});

test('an empty allocation is rejected', () => {
  assert.throws(() => buildAllocationTree([]), /at least one member/);
});

test('proofFor finds a member and refuses an unknown one', () => {
  const list = members(4);
  const found = proofFor(list, list[2].memberHash);
  assert.equal(found.member.wallet, list[2].wallet);
  assert.throws(
    () => proofFor(list, Buffer.alloc(32, 99)),
    /is not in this allocation/,
  );
});

/**
 * The cross-language vector. `contracts/escrow/src/test.rs`'s
 * `allocation_leaf_cross_language_vector` asserts the same digest for the same
 * input, so the two implementations cannot drift apart without one of the two
 * tests failing. Change the preimage and you must change both.
 */
test('the leaf hash matches the contract for a fixed input', () => {
  const leaf = leafHash({
    memberHash: Buffer.alloc(32, 1),
    shareBps: 1_000,
    wallet: 'GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7',
  });
  assert.equal(
    leaf.toString('hex'),
    'ee1c58a76e2b41bb964f9fc7fb0dae5e88982e96a8ae9b4b4820a4f61df2f1c1',
    'leaf preimage drifted from contracts/escrow/src/test.rs',
  );
});

test('a one-member tree has an empty proof and the leaf as its root', () => {
  const list = [member(1)];
  const { root, proofs } = buildAllocationTree(list);
  assert.equal(proofs[0].proof.length, 0);
  assert.ok(root.equals(leafHash(list[0])));
});

// #376: the golden fixtures shared with the contract's Rust suite
// (`contracts/escrow/tests/allocation_merkle_fixtures.rs`). This side checks
// the TypeScript implementation still produces them byte for byte; the Rust
// side checks the contract reaches the same leaves, roots and proofs.
test('the shared golden fixtures are exactly what this implementation builds', async () => {
  const { readFileSync } = await import('node:fs');
  const { join } = await import('node:path');
  const { SIZES, FIXTURE_DIR, fileName, fixture } = await import('./fixtures.ts');
  for (const n of SIZES) {
    const onDisk = JSON.parse(readFileSync(join(FIXTURE_DIR, fileName(n)), 'utf8'));
    assert.deepEqual(onDisk, fixture(n), `${fileName(n)} drifted; run node fixtures.ts`);
    const root = Buffer.from(onDisk.root, 'hex');
    for (const { member_hash, proof } of onDisk.proofs) {
      const m = onDisk.members.find((x: { member_hash: string }) => x.member_hash === member_hash);
      const leaf = leafHash({
        memberHash: Buffer.from(m.member_hash, 'hex'),
        shareBps: m.share_bps,
        wallet: m.wallet,
      });
      assert.ok(rootFromProof(leaf, proof.map((p: string) => Buffer.from(p, 'hex'))).equals(root));
    }
  }
});
