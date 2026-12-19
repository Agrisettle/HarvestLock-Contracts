# A member claims their share with a Merkle proof

This is the Transparency Ladder **Rung 2** pull path, end to end, from the
member's own wallet: the cooperative commits to its member list on chain, the
commitment settles with the members' part held back, and each member claims
what the list says they are owed.

Written for someone who has not worked with Stellar before. If you have, skip
to [Run it](#run-it).

The specification this implements is
[`docs/transparency-ladder.md`](../../../docs/transparency-ladder.md) — §5 for
the tree, §7 for the arithmetic, §12 for the sequence this script follows.

## What a claim actually is

A cooperative has, say, 40 member farmers. When the buyer settles, the contract
does **not** pay 40 transfers — that would not fit in one Stellar transaction,
and most members may not even have a wallet
([§3](../../../docs/transparency-ladder.md#3-push-versus-pull--the-decision)).
Instead the contract keeps the members' part of the payment and each member
takes their own share out of it.

For that to be safe, the contract has to know what each member is owed without
storing 40 entries. So the cooperative publishes a single 32-byte fingerprint —
a **Merkle root** — over the whole member list. A member then proves "I am in
that list, for this amount, to this wallet" with a handful of hashes. The
contract checks the proof against the root it already holds and pays.

Three terms you will see below:

| Term | What it is |
|---|---|
| **`member_hash`** | A salted hash of the member's phone number, computed by the API. It is how a member is identified on chain without putting a phone number there. Never a bare phone number |
| **Leaf** | One member's row, hashed: `sha256(0x00 ‖ member_hash ‖ share_bps ‖ wallet)`. The wallet is *inside* the leaf, which is why nobody can redirect someone else's share |
| **Proof** | The sibling hashes needed to walk from a leaf up to the root. A few hashes, not the whole list |

`share_bps` is basis points — hundredths of a percent, so `3000` is 30%.

## The step this example exists to show

The member list comes from the **API**. The root comes from the **chain**. This
script rebuilds the tree from the API's list and compares it against the chain's
root, and **stops hard** if they differ:

```
the member list does not match the committed root
  rebuilt:   8f3a...
  on chain:  b204...
Do not sign anything. Report this to the cooperative.
```

That check is the whole point. Without it, whoever serves the API decides what
a member claims. With it, the API can only serve a list whose root matches what
the cooperative committed to before the buyer agreed the terms — and anything
else is detected before the member signs.

## What the script does

1. **Read the committed root** — `get_allocation_root()`. No root means the
   commitment settles Rung 1 (lump sum to the cooperative) and there is nothing
   to claim.
2. **Fetch the member list** — from `MEMBER_LIST_URL`, or inline via
   `MEMBER_LIST_JSON` for a local run.
3. **Rebuild and verify** — build the tree in [`merkle.ts`](./merkle.ts) and
   compare roots. Hard stop on mismatch.
4. **Build this member's proof** — and check it locally, so a broken proof
   costs nothing instead of a failed transaction.
5. **Simulate** — the amount the contract will pay is returned by simulation,
   so the member sees the number *before* signing rather than after.
6. **Sign and submit** — `claim_share` calls `require_auth()` on the wallet in
   the leaf, so only that member's key can make their claim.

## Run it

### Prerequisites

- **Node.js 20+** and npm.
- A **running network**. Either the
  [quickstart container](https://github.com/stellar/quickstart) locally, or
  testnet.
- A **settled Rung 2 commitment**: one where the cooperative called
  `set_allocation` and `set_allocation_root`, and the buyer has settled.
  `scripts/e2e.sh` drives a commitment through its lifecycle; add the two
  allocation calls before `lock`.
- The **member's secret key**, funded enough to pay one transaction fee.

### Install

```sh
cd examples/ts/member-claim
npm install
```

### Offline tests — no network needed

```sh
npm test          # or: just member-claim-test
```

Eleven tests over the tree builder: every member proves at every tree size,
the root is independent of list order, changing any committed field changes
the root, a proof does not transfer to another member or another share,
duplicates are rejected — and the shared golden fixtures (#376) are exactly
what this code builds.

The fixtures, `contracts/escrow/tests/fixtures/allocation-merkle/members-N.json`
for N = 1, 2, 3, 7, 200 and 1,000 (account and contract wallets), are written
by `node fixtures.ts` and checked from both sides: here, and by the contract's
`tests/allocation_merkle_fixtures.rs`, which recomputes every leaf, root and
proof with the contract's own hashing and pays claims made with them. Rewrite
them only when §5 changes.

One of them is a **cross-language vector**: it asserts the exact digest that
`contracts/escrow/src/test.rs::allocation_leaf_cross_language_vector` asserts
for the same input. The two implementations cannot drift apart without one of
the two tests failing. That test earned its place immediately — it caught this
example hashing the 40-byte `ScAddress` where the contract hashes the 44-byte
`ScVal`, which would have made every proof fail at claim time against a real
member's money.

### Against a local network

```sh
export RPC_URL=http://localhost:8000/soroban/rpc
export NETWORK_PASSPHRASE="Standalone Network ; February 2017"
export CONTRACT_ID=C...              # the settled commitment
export MEMBER_SECRET=S...            # the claiming member's key
export MEMBER_LIST_JSON='[
  {"member_hash":"0101...32 bytes of hex...","share_bps":3000,"wallet":"G..."},
  {"member_hash":"0202...","share_bps":2000,"wallet":"G..."}
]'

npm start          # or: just member-claim-e2e
```

Against testnet, set `NETWORK_PASSPHRASE="Test SDF Network ; September 2015"`
and `RPC_URL=https://soroban-testnet.stellar.org`.

Expected output:

```
contract:      CB...
committed root: 8f3a...
members:        2
allocated bps:  5000
list verified: rebuilt root matches the chain
proof built:   1 sibling(s) for 0101...
simulated:     195000 (what signing will pay)
claimed:       195000
tx:            4d2f...
```

### Environment variables

| Variable | Required | What it is |
|---|---|---|
| `CONTRACT_ID` | yes | The settled commitment to claim from |
| `RPC_URL` | yes | Soroban RPC endpoint |
| `MEMBER_SECRET` | yes | The claiming member's secret key (`S…`) |
| `NETWORK_PASSPHRASE` | no | Defaults to the standalone/quickstart passphrase |
| `MEMBER_LIST_JSON` | one of | The member list inline |
| `MEMBER_LIST_URL` | one of | An endpoint serving the same list as JSON |

## Why the client is built from the contract's spec

`contract.Client.from()` fetches the deployed contract's own spec and builds
the typed client from it — the same spec
`stellar contract bindings typescript` writes into
[`../bindings`](../bindings). Reading it from the network keeps this example in
step with whatever WASM is actually deployed, including one newer than the
committed bindings. `scripts/gen-bindings.sh --check` stays the guard on the
committed copy.

## Errors you may hit

| Message | Meaning |
|---|---|
| `has no allocation root` | A Rung 1 commitment. Nothing to claim; the cooperative distributes off chain |
| `does not match the committed root` | The API's list is not the committed one. **Stop.** Do not sign |
| `is not in this allocation` | This wallet was not committed. The member claims through the cooperative (Rung 1) |
| `InvalidProof` from the contract | The proof, share or wallet does not match the committed leaf |
| `MemberAlreadyClaimed` | This member has already been paid |
| `ClaimWindowClosed` | The window closed, or the pool was swept to the cooperative ([§8](../../../docs/transparency-ladder.md#8-departed-members-and-members-who-never-claim)) |

## Files

| File | What it is |
|---|---|
| [`member-claim.ts`](./member-claim.ts) | The six steps above |
| [`merkle.ts`](./merkle.ts) | The tree, written from §5 rather than translated from the Rust |
| [`merkle.test.ts`](./merkle.test.ts) | Offline tests, including the cross-language vector and the golden fixtures |
| [`fixtures.ts`](./fixtures.ts) | Writes the golden fixtures shared with the Rust suite (#376) |
