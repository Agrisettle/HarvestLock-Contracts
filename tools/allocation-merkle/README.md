# Allocation Merkle tree — reference implementation (#376)

The off-chain half of `set_allocation_root` / `claim_member_payout`: it builds
the root a cooperative commits and the inclusion proof each member claims
with. The encoding is specified in
[docs/allocation-merkle.md](../../docs/allocation-merkle.md) and implemented
on chain in [contracts/escrow/src/allocation.rs](../../contracts/escrow/src/allocation.rs).

```sh
cd tools/allocation-merkle
npm test            # node --test "test/**/*.ts" — no install needed
npm run fixtures    # rewrite the golden fixtures (only when the encoding changes)
```

The golden fixtures live in
[contracts/escrow/tests/fixtures/allocation-merkle](../../contracts/escrow/tests/fixtures/allocation-merkle):
member lists of 1, 2, 3, 7, 200 and 1,000 members, their roots and proofs.
`test/merkle.test.ts` checks this implementation reproduces them, and the
Rust suite `contracts/escrow/tests/allocation_merkle_fixtures.rs` checks the
contract's code produces the same roots and accepts the same proofs.
