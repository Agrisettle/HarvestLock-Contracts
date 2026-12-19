# The transparency ladder — Rung 1 → 2 → 3 (#388)

PRD §4.9 describes a ladder: how much of a member farmer's entitlement is
*visible* on chain, and how much of it is actually *paid* on chain. Rung 1 ships
today, and Rung 2 landed with it (#389). Rung 3 does not, and the ladder spans
the contract, the API (SDP, SMS, vouchers) and three frontends — which is
exactly why this document exists alongside the code rather than after it. Without one spec, each contributor picks their own payout
model, rounding rule and event shapes, and the three sides disagree in
production rather than in review.

This is the specification every Rung 2/3 implementation issue references by
section. Where it disagrees with shipped code, the code is right and this
document is wrong — say so in the PR and fix it here.

## Contents

- [1. The three rungs](#1-the-three-rungs)
- [2. What each party sees, by rung](#2-what-each-party-sees-by-rung)
- [3. Push versus pull — the decision](#3-push-versus-pull--the-decision)
- [4. Storage layout](#4-storage-layout)
- [5. The allocation commitment: leaves, root and proofs](#5-the-allocation-commitment-leaves-root-and-proofs)
- [6. Member wallet binding](#6-member-wallet-binding)
- [7. Rounding policy](#7-rounding-policy)
- [8. Departed members, and members who never claim](#8-departed-members-and-members-who-never-claim)
- [9. Events](#9-events)
- [10. Failure modes](#10-failure-modes)
- [11. Sequence: a Rung 2 settlement](#11-sequence-a-rung-2-settlement)
- [12. Sequence: a member claim](#12-sequence-a-member-claim)
- [13. What this does not specify](#13-what-this-does-not-specify)

## 1. The three rungs

| Rung | Entitlement visible on chain | Payment path | Status |
|---|---|---|---|
| **1** | Yes — `set_allocation` records `(member_hash, share_bps)` per member | `settle` pays the cooperative wallet one lump sum; the cooperative distributes off chain and the API sends each member an SMS | **Shipped.** The v1 default by PRD §4.9's own wording, not a deferral |
| **2** | Yes, plus a commitment to the member wallet list | The member's share is held by the contract and the member **pulls** it with a Merkle proof | **Shipped** (#389): `set_allocation_root`, `claim_share`, `sweep_member_pool` |
| **3** | As Rung 2 | The contract **pushes** to bound member wallets in bounded pages at settlement; anything unpushed stays pullable | Specified here, not built |

Rung 2 is not a replacement for Rung 1, and Rung 3 is not a replacement for
Rung 2. A commitment opts in to a rung at `Draft` and a commitment that opts in
to nothing behaves exactly as it does today — that constraint is what keeps the
ladder from being a breaking change to every commitment already on the network.
Rung 3 is Rung 2 plus a push crank; the pull path stays live underneath it,
because a push that cannot reach a member must not strand that member's money.

## 2. What each party sees, by rung

| | Rung 1 | Rung 2 | Rung 3 |
|---|---|---|---|
| **Member** | An SMS stating their share. On chain, their hash and bps, which they cannot act on | The same, plus a claim they can make themselves from a phone wallet. Their payment is their own transaction, settled when they choose | Their share arrives without them doing anything, if they bound a wallet; otherwise exactly Rung 2 |
| **Cooperative** | Receives the whole payout and owes each member off chain | Receives only its own residual. Sees who has claimed and who has not | The same, plus it (or a keeper) pays the gas for the push |
| **Buyer** | Pays once, sees a lump-sum transfer | Pays once. Sees the member pool as a separate transfer the contract holds | The same |
| **Auditor / public** | Can read entitlements but cannot check that any member was paid | Can check every claim against the committed root, and see exactly which members remain unpaid | The same, with most payments visible as contract-initiated transfers |

The step that matters is Rung 1 → 2: it is the first rung at which *a member can
be shown to have been paid* rather than *shown to be owed*. That is the whole
point of the ladder, and the reason pull comes before push.

## 3. Push versus pull — the decision

**Rung 2 is pull. Push is Rung 3, and is an optimisation on top of pull, never
a replacement for it.**

The deciding constraint is a hard one. `MAX_ALLOCATION_MEMBERS` is 200, and a
push pays each member with a token transfer. A Stellar transaction allows one
`InvokeHostFunctionOp`, so all 200 transfers would have to fit inside one
`settle` invocation, against the pinned host's per-transaction limits — the same
limits `docs/gas-costs.md §Worst-case inputs` already measures the current
settlement against. Settlement is the one call in this contract that must not
become unlandable: a commitment that cannot settle is a commitment whose funds
are stuck. Making its cost scale with cooperative size trades a solved problem
for an unsolved one.

The other three reasons, in order of weight:

1. **A member without a wallet cannot be pushed to.** Rung 1 exists because
   many members are reachable by SMS and not by Stellar address. A push-only
   design has to decide what to do with their share inside `settle`, and every
   answer is bad: hold it (so push did not actually finish), send it to the
   cooperative (Rung 1 with extra steps), or burn it.
2. **Fee incidence.** Pull makes each member pay for their own claim — a
   fraction of a cent — instead of the cooperative paying 200 fees at
   settlement, including for members who never needed the transfer.
3. **Failure isolation.** One member's frozen trustline fails one claim. In a
   push, the same trustline fails the settlement of the whole cooperative,
   because the transfers share an invocation that either commits or does not.

What pull costs, stated plainly: a member who never claims is not paid, and the
contract holds their money until the sweep in §8. Rung 3 exists precisely to
shrink that population, and the push-with-pull-underneath shape means it can do
so without inheriting any of the four problems above.

## 4. Storage layout

Rung 2 adds four entries to the escrow and changes none that exist.

| Key | Storage | Type | Written by | Lifetime |
|---|---|---|---|---|
| `AllocationRoot` | instance | `AllocationCommitment { root, member_count, total_share_bps }` | `set_allocation_root`, `Draft` only, cooperative-gated | For the commitment's life |
| `MemberPoolFunded` | instance | `i128` | `settle` | For the commitment's life — it is the denominator every claim divides by |
| `MemberPool` | instance | `MemberPool { remaining, claim_deadline, claimed_count }` | `settle`, each `claim_share` | Removed by `sweep_member_pool` |
| `MemberClaimed(member_hash)` | persistent | `bool` | `claim_share` | One entry per member who has claimed |

Rung 3 adds one more:

| Key | Storage | Type | Written by | Lifetime |
|---|---|---|---|---|
| `PushCursor` | instance | `u32` | `push_shares` | Until the push has walked the whole member list |

Four deliberate choices:

- **The funded total is stored separately from what is left.** A claim is a
  share of `MemberPoolFunded`, not of `MemberPool.remaining`, so the amount a
  member receives does not depend on how many others claimed first. Deriving it
  from the remaining balance would make the same member's share change
  depending on when they showed up, which is exactly the property §7 is written
  to prevent.

- **`Claimed` is one entry per claimant, not a bitmap in the instance entry.**
  A bitmap would be a single hot value every claim rewrites, which serialises
  claims against each other and grows the instance entry every commitment loads
  on every call. One entry per claimant is written once, by the claimant, and
  read by nobody else.
- **The member pool is a number, not a second escrow.** `settle` already holds
  the settlement balance; Rung 2 records how much of it is spoken for rather
  than moving it anywhere. One balance, one accounting entry.
- **The root does not replace the allocation list.** `set_allocation` keeps
  recording `(member_hash, share_bps)` and keeps being readable. The root is a
  commitment to the *wallet* list, which the list alone does not carry (§5), and
  having both is what lets an auditor check a proof against a published list.

TTL follows `docs/storage-ttl.md`: each entry is extended to the network maximum
once it has run down to half, on write and on read. A `Claimed` entry is write-
once and read-once, so it is the one entry here that genuinely depends on the
keeper rather than on its own traffic.

## 5. The allocation commitment: leaves, root and proofs

A leaf commits to one member's whole claim:

```
leaf_i = sha256( 0x00 || member_hash_i || be32(share_bps_i) || xdr(wallet_i) )
```

- `member_hash_i` — the same 32-byte salted reference the allocation ledger
  already stores, stable across commitments (see
  [`allocation-salt-analysis.md`](./allocation-salt-analysis.md#cross-commitment-stability--reviewed-for-the-uniqueness-registry-391)).
- `share_bps_i` — big-endian `u32`, the same value as in the allocation ledger.
- `wallet_i` — the member's address, as its XDR encoding (`Address::to_xdr`)
  rather than raw key bytes, so a contract address (a smart wallet) commits as
  cleanly as a plain account.

Interior nodes:

```
node = sha256( 0x01 || left || right )
```

Three rules that exist to close known Merkle attacks, and which an
implementation must not relax:

1. **Domain separation.** Leaves are prefixed `0x00` and interior nodes `0x01`,
   so no leaf preimage can be presented as an interior node. Without it, a
   64-byte "member" can be forged as an internal node — the second-preimage
   attack every Merkle airdrop has to defend against.
2. **Sorted leaves.** Leaves are sorted by `member_hash` ascending before the
   tree is built. The order is therefore a function of the data, so two honest
   builders produce the same root and a verifier can reject a duplicate
   `member_hash` by construction.
3. **Odd nodes are promoted, not duplicated.** A level with an odd count carries
   the last node up unchanged. Duplicating it instead makes two distinct trees
   share a root, which is the classic CVE-2012-2459 shape.

Proofs are a `Vec<BytesN<32>>` of siblings, bottom-up. The verifier recomputes
the root and compares; it does not need the leaf index, because the sibling at
each level is combined in the order the two hashes sort. Sorted-pair hashing
costs nothing here and removes the index from the proof entirely.

The root is set in `Draft`, by the cooperative, and is immutable once set — the
same rule and the same reasoning as `set_allocation`: a root that can change
after `lock` is a root the buyer did not agree to.

## 6. Member wallet binding

**The wallet is in the leaf. There is no separate binding registry.**

The alternative — a `member_hash → wallet` map the cooperative writes — was
rejected for two reasons. It is N more ledger entries for data the root already
has to commit to, and more importantly it lets the cooperative repoint a
member's wallet *after* the buyer agreed the terms, which is precisely the
capability the immutable root exists to deny.

Consequences an implementer must handle:

- **A member with no wallet at `Draft` has no leaf.** The cooperative publishes
  a root over the members who have one. The rest stay Rung 1: their share is
  part of the cooperative's residual and is settled off chain. This is a
  property of the design, not a bug to fix — the ladder is per member, not only
  per commitment.
- **A lost key is a lost claim.** The share stays in the pool and is swept per
  §8. Recovery is an off-chain matter between the member and the cooperative,
  and the contract must not offer a cooperative-signed re-route, because that is
  indistinguishable from the cooperative taking the share.
- **The claim is authorized by the wallet in the leaf**, and by nothing else.
  `claim_share` calls `wallet.require_auth()`; a correct proof from the wrong
  signer is refused.

## 7. Rounding policy

Shares are basis points, payouts are integers, and `sum(share_bps) <= 10_000`
rather than `== 10_000` (the current `set_allocation` already allows a
cooperative to keep a residual). So:

```
member_pool   = settlement_payment * sum(share_bps) / 10_000     // floor
claim_i       = member_pool * share_bps_i / sum(share_bps)       // floor
cooperative   = settlement_payment - member_pool                 // exact
```

`settlement_payment` is what `settle` pays the cooperative — the remainder
after the advance tranches, not the commitment's `total_amount`. The advances
were disbursed cycles earlier and have already left escrow, so `settle` could
not re-allocate them even if the policy wanted to. A cooperative that wants
members to share in the advances pays them from its own advance receipts,
off chain, exactly as at Rung 1.

**Every division floors, and the remainder stays in the pool.** Three
properties follow, and all three are required:

1. `sum(claim_i) <= member_pool` always, so the last claimant can never find the
   pool short. A policy that rounded any claim up would make the final claim of
   a 200-member cooperative fail for a reason the member could not understand or
   fix.
2. The dust — at most 199 stroops for a 200-member allocation, bounded by
   `members - 1` — is never paid twice and never destroyed. It sits in the pool
   and is swept per §8.
3. `claim_i` depends only on `member_pool` and the committed `share_bps`, not on
   claim order. Two members claiming in either order get the same amounts, which
   is what makes a claim independently checkable from the published list.

Note the second division is by `sum(share_bps)`, not by `10_000`: a cooperative
keeping a residual must not also dilute its members' shares of what it did
allocate.

## 8. Departed members, and members who never claim

The root is fixed at `Draft`. A member who leaves the cooperative afterwards
still has a valid leaf, and **their claim stays valid**. That is deliberate: the
share was earned against a season the member was part of at agreement time, and
letting a cooperative invalidate a leaf post-hoc would hand it exactly the
power the immutable root denies. A cooperative that needs a different member set
publishes a different root — before `lock`, like every other term.

Unclaimed shares are therefore inevitable: departed members, lost keys, members
who simply never act. The policy:

- **A claim window of `claim_window_secs` from `settle`**, reusing the window
  the commitment already carries rather than introducing a fourth duration.
- **After it closes, `sweep_member_pool` pays the remainder to the cooperative
  wallet.** Permissionless, because the recipient is fixed and anyone may
  finish the commitment's accounting. The cooperative then owes those members
  off chain — which is Rung 1, correctly, for the members the ladder could not
  reach.
- **The sweep emits `MemberPoolSwept` with the amount and the number of members
  who never claimed.** An auditor needs both to tell "everyone was paid" from
  "the window closed on forty people".

The alternative of holding unclaimed shares forever was rejected: it leaves a
commitment permanently unfinished, keeps its entries alive against the keeper
indefinitely, and gives the member nothing a sweep does not — after the window
their recourse is the cooperative either way.

## 9. Events

| Event | Topics | Data | Emitted by |
|---|---|---|---|
| `AllocationRootSet` | — | `root: BytesN<32>`, `member_count: u32` | `set_allocation_root` |
| `MemberPoolFunded` | — | `amount: i128`, `total_share_bps: u32` | `settle`, when a root is set |
| `ShareClaimed` | `member_hash`, `wallet` | `amount: i128`, `pool_remaining: i128` | `claim_share` |
| `SharePushed` | `member_hash`, `wallet` | `amount: i128` | `push_shares` (Rung 3) |
| `MemberPoolSwept` | — | `amount: i128`, `unclaimed_members: u32` | `sweep_member_pool` |

Conventions, following [`events.md`](./events.md): `#[contractevent]`, never the
deprecated tuple form; the member's hash and wallet are topics because an
indexer filters on them, amounts are data because nobody filters on an amount.
`ShareClaimed` carries `pool_remaining` so an indexer can reconcile without
replaying every prior claim, and `MemberPoolSwept` carries the unclaimed count
because the alternative is for every consumer to recompute it.

`AllocationRecorded` is unchanged. Rung 2 adds events; it renames and removes
none, so a Rung 1 indexer keeps working against a Rung 2 commitment.

## 10. Failure modes

| Condition | Result | Why that result |
|---|---|---|
| Proof does not reconstruct the root | `InvalidProof` | The only safe answer; the contract cannot tell a wrong proof from a wrong leaf |
| Correct proof, signer is not `wallet` | auth failure (host) | Refused before any state is read, by `wallet.require_auth()` |
| Member claims twice | `AlreadyClaimed` | `Claimed(member_hash)` is checked before the transfer, not after |
| Claim before `settle` | `InvalidState` | There is no pool to draw on; `claim_share` accepts `Settled` only |
| Claim after the window | `ClaimWindowClosed` | Distinct from `AlreadyClaimed` so a member's wallet can tell them which happened |
| Claim after the sweep | `ClaimWindowClosed` | The pool entry is gone; the same error rather than a confusing `InvalidState` |
| `settle` with no root set | Rung 1 behaviour, no error | Opting out is the default, not a mistake |
| Root set, zero members | rejected at `set_allocation_root` | A root over nothing is a mistake every time |
| Rounding leaves dust | no error, dust swept | §7 |
| Member's trustline is missing or frozen | that one claim fails; others unaffected | §3, failure isolation |
| Push cannot reach a member (Rung 3) | skipped, stays claimable | A push that strands a member is worse than a push that skips one |

Every error above is a new variant appended to the escrow's `Error` enum.
Error codes are append-only (`docs/versioning.md`): the frontend maps codes to
messages, so a renumbering is a silent mistranslation in three UIs.

## 11. Sequence: a Rung 2 settlement

```mermaid
sequenceDiagram
    autonumber
    actor Coop as Cooperative
    actor Buyer
    participant Escrow
    participant Token
    participant API

    Note over Coop,Escrow: Draft — before lock
    Coop->>API: member list (hash, bps, wallet)
    API-->>Coop: sorted leaves + root
    Coop->>Escrow: set_allocation(members)
    Escrow-->>Coop: AllocationRecorded
    Coop->>Escrow: set_allocation_root(root, member_count)
    Escrow-->>Coop: AllocationRootSet
    Note over Escrow: root is now immutable

    Note over Buyer,Token: ... lock, advances, delivery ...

    Buyer->>Escrow: settle()
    activate Escrow
    Escrow->>Escrow: member_pool = amount * sum(bps) / 10_000
    Escrow->>Token: transfer(escrow, cooperative, residual)
    Note right of Escrow: the member pool stays in the contract
    Escrow-->>Buyer: MemberPoolFunded, Settled
    deactivate Escrow

    API->>API: index MemberPoolFunded
    API->>Coop: "members may claim for claim_window_secs"
```

The settlement itself does exactly one transfer, as it does today. The only
change is that the amount is the cooperative's residual rather than the whole
settlement, and that an accounting entry records the difference.

## 12. Sequence: a member claim

```mermaid
sequenceDiagram
    autonumber
    actor Member
    participant Wallet as Phone wallet
    participant API
    participant RPC as Soroban RPC
    participant Escrow
    participant Token

    Member->>Wallet: open claim
    Wallet->>Escrow: get_allocation_root()
    Escrow-->>Wallet: root
    Wallet->>API: GET /allocation/{commitment}
    API-->>Wallet: full member list (hash, bps, wallet)
    Note over Wallet: rebuild the tree locally,<br/>check the root matches
    Wallet->>Wallet: build proof for this member

    Wallet->>RPC: simulate claim_share(hash, bps, wallet, proof)
    RPC-->>Wallet: amount, auth entry, fee
    Note over Member,Wallet: the member sees the amount<br/>before signing
    Member->>Wallet: sign
    Wallet->>RPC: send
    RPC->>Escrow: claim_share(...)
    activate Escrow
    Escrow->>Escrow: verify proof against root
    Escrow->>Escrow: Claimed(hash)? -> AlreadyClaimed
    Escrow->>Token: transfer(escrow, wallet, amount)
    Escrow-->>RPC: ShareClaimed
    deactivate Escrow
    RPC-->>Wallet: success
```

Two things this diagram is making a point of:

- **The wallet verifies the API before trusting it.** It rebuilds the tree from
  the list the API served and checks the root against the chain. A compromised
  or mistaken API cannot make a member claim the wrong amount; the worst it can
  do is serve a list whose root does not match, which the wallet detects.
- **Simulation shows the amount before the member signs.** The claim amount is
  derived on chain from the committed bps, so the number in the signing prompt
  is the number the contract will pay.

[`examples/ts/member-claim`](../examples/ts/member-claim/README.md) is this
diagram as runnable code.

## 13. What this does not specify

Deliberately out of scope, so that an implementation issue does not assume
these are decided:

- **SDP, SMS and voucher mechanics.** The API's delivery of claim links and
  notifications is the API's design; this document specifies only the data it
  must serve (§12) and the events it indexes (§9).
- **Who pays the member's transaction fee.** A sponsored reserve or fee-bump
  path is a real product question (`scripts/fee-bump-submit.mjs` exists), and
  Rung 2 works without it.
- **Rung 3's push scheduling.** Page size, who cranks it and how often are
  operational choices that depend on measured cost, which cannot be measured
  until Rung 2 exists.
- **Anything about the uniqueness registry.** Cross-commitment member
  uniqueness is `contracts/member-registry` and
  [`allocation-salt-analysis.md`](./allocation-salt-analysis.md); it shares the
  `member_hash` and nothing else.
