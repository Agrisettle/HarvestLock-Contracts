import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { SIZES, fixture, fileName, type Fixture } from "../src/fixtures.ts";
import {
  bytesToHex,
  hexToBytes,
  inclusionProof,
  leafHash,
  nodeHash,
  root,
  verifyInclusion,
  type Member,
} from "../src/merkle.ts";

const dir = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../../contracts/escrow/tests/fixtures/allocation-merkle",
);

function load(n: number): Fixture {
  return JSON.parse(readFileSync(join(dir, fileName(n)), "utf8"));
}

test("the committed fixtures are exactly what this implementation produces", () => {
  for (const n of SIZES) {
    assert.deepEqual(load(n), fixture(n), `members-${n}.json drifted; run npm run fixtures`);
  }
});

test("every proof in the fixtures verifies, and every position of the small trees", () => {
  for (const n of SIZES) {
    const f = load(n);
    const r = hexToBytes(f.root);
    for (const { index, proof } of f.proofs) {
      const leaf = leafHash(f.members[index]);
      assert.ok(verifyInclusion(index, n, leaf, proof.map(hexToBytes), r), `n=${n} i=${index}`);
    }
  }
});

test("tampered proofs, wrong shares and wrong positions fail", () => {
  for (const n of [2, 3, 7, 200, 1000]) {
    const f = load(n);
    const r = hexToBytes(f.root);
    for (const { index, proof } of f.proofs) {
      const m = f.members[index];
      const p = proof.map(hexToBytes);
      const leaf = leafHash(m);
      for (let j = 0; j < p.length; j++) {
        const bad = p.map((x) => Uint8Array.from(x));
        bad[j][0] ^= 1;
        assert.equal(verifyInclusion(index, n, leaf, bad, r), false);
      }
      assert.equal(verifyInclusion(index, n, leafHash({ ...m, share_bps: m.share_bps + 1 }), p, r), false);
      assert.equal(verifyInclusion((index + 1) % n, n, leaf, p, r), false);
      assert.equal(verifyInclusion(n, n, leaf, p, r), false);
      assert.equal(verifyInclusion(index, n, leaf, p.slice(0, -1), r), false);
      assert.equal(verifyInclusion(index, n, leaf, [...p, r], r), false);
    }
  }
});

test("leaves and nodes are domain-separated", () => {
  const m: Member = { member_hash: "11".repeat(32), share_bps: 10_000 };
  const leaf = leafHash(m);
  // One member is its own root, with an empty proof.
  assert.equal(bytesToHex(root([m])), bytesToHex(leaf));
  assert.deepEqual(inclusionProof([m], 0), []);
  // A node over the same bytes hashes differently from the leaf.
  assert.notEqual(bytesToHex(nodeHash(leaf, leaf)), bytesToHex(leafHash(m)));
});

test("an odd node is promoted, not duplicated", () => {
  const ms = fixture(3).members;
  const [a, b, c] = ms.map(leafHash);
  assert.equal(bytesToHex(root(ms)), bytesToHex(nodeHash(nodeHash(a, b), c)));
  // Repeating the last member gives a different root.
  assert.notEqual(bytesToHex(root([...ms, ms[2]])), bytesToHex(root(ms)));
});
