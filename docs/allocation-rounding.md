# Member payout rounding (#377)

When a commitment settles in a direct-payout rung (Rung 2 `OptInDirect` or
Rung 3 `DirectByDefault`, #378), the cooperative's settlement share is split
across its members by `share_bps`. Token amounts are integers, so the exact
shares almost never are. This document fixes what happens to the fractions.

## The rule: floor per member, remainder to the cooperative, disclosed

```text
coop_share       = what settle owes the cooperative (after advances, grade, FX, floor)
coop_margin      = floor(coop_share × coop_margin_bps / 10_000)          Rung 3 only; 0 in Rung 2
members_pool     = coop_share − coop_margin
members_reserve  = floor(members_pool × total_share_bps / 10_000)         held in escrow for claims
unallocated      = members_pool − members_reserve                          paid to the cooperative at settle
member_i         = floor(members_pool × share_bps_i / 10_000)              paid by claim_member_payout
remainder        = members_reserve − Σ member_i                            paid with the last claim
```

- `settle` pays `coop_margin + unallocated` to the cooperative and emits
  `member_payouts_opened { coop_margin, members_pool, members_reserve }`.
- Each `claim_member_payout` pays exactly `member_i`, to the member's bound
  wallet or, if none, to the cooperative.
- The claim that pays the last member also pays `remainder` to the
  cooperative and emits `allocation_remainder { amount, recipient }` — always,
  even when `amount` is `0`, so every distribution closes with one disclosure.

## Why this rule and not Hamilton's

The issue offered two policies. Both conserve every unit; they differ in who
gets the leftover units.

| | Floor + remainder to cooperative (**chosen**) | Hamilton / largest remainder per member |
| --- | --- | --- |
| Each member receives | `floor(exact share)` | `floor` or `floor + 1` |
| Who gets the leftover units | the cooperative, disclosed in one event | the members with the largest fractional parts |
| Independent of member order | **yes**, by construction: `member_i` depends only on the member's own share and the pool | only with a total tie-break order (fractions tie whenever shares are equal, as in the example below) |
| Computable per claim, without the other members | **yes** | **no**: knowing whether member *i* gets `+1` needs every member's fractional part, ranked |
| Works with a Merkle-committed allocation (#376) | **yes** | **no**: the contract never sees the whole list, only the leaves that are claimed |
| Leftover per deal | `< member_count` smallest units (plus `< 1` unit in `members_reserve`) | `0` |

The deciding row is the fourth. Since #376 commits the allocation as a
Merkle root, the contract only ever sees the member it is paying. Hamilton
needs the complete ranked list of fractional parts at the moment of the first
payment; the only way to give the contract that is to put the whole list on
chain, which is what the root exists to avoid (and the stored `Vec` is capped
at 200 members). Floor-per-member needs nothing but the claimant's own leaf.

It is also the policy the product already wrote down: PRD §16.3 specifies
"largest-remainder to the cooperative account, disclosed". The cooperative is
the natural holder of sub-unit dust — it already receives the unallocated
part and, in Rung 3, its margin — and with a 6- or 7-decimal token the
leftover is less than one smallest unit per member: at most 999 stroops of
USDC (0.0000999 USDC) on a 1,000-member deal.

Order independence is not a property we test for and hope holds; it follows
from the formula: `member_i = floor(members_pool × share_bps_i / 10_000)`
reads no other member, no index, no claim order. `members_reserve` and the
remainder depend only on the pool and the *sum* of shares, which is
order-free too. `tests/allocation_rounding.rs` checks it anyway (property
tests over random pools, share vectors and permutations).

## Guarantees, and where they are tested

| Guarantee | Test |
| --- | --- |
| No unit is created or lost: `coop_margin + unallocated + Σ member_i + remainder == coop_share` | `tests/allocation_rounding.rs` (proptest), `tests/member_payouts.rs` (end to end: escrow balance returns to exactly `0`) |
| Each member gets `floor` of their exact share (so `floor` or `floor + 1` trivially holds), never more | `tests/allocation_rounding.rs` |
| The remainder is `< member_count` and never negative | `tests/allocation_rounding.rs` |
| Reordering the member list changes no payout | `tests/allocation_rounding.rs` (proptest over permutations), `tests/member_payouts.rs::reordering_the_member_list_changes_no_payout` (on chain, both trees) |
| A malformed tree (shares summing past the declared total) cannot overdraw the reserve | `tests/member_payouts.rs::a_malformed_tree_cannot_overdraw_the_reserve` |

## Worked example

The deal `tests/member_payouts.rs` settles: `total_amount = 1,000,003`, two
15% advances (`150,000` each, both claimed), full delivery at full grade, so
`settle` owes the cooperative `coop_share = 700,003`. Three members hold
`3,333` bps each (`total_share_bps = 9,999`: 0.01% is unallocated).

**Rung 2 (`coop_margin_bps = 0`):**

| Quantity | Exact | Paid |
| --- | ---: | ---: |
| `members_pool` | 700,003 | 700,003 |
| `members_reserve` = pool × 9,999 / 10,000 | 699,932.9997 | **699,932** |
| `unallocated` → cooperative at `settle` | | **71** |
| each member = pool × 3,333 / 10,000 | 233,310.9999 | **233,310** (× 3 = 699,930) |
| `remainder` → cooperative with the third claim | | **2** |
| total | | 71 + 699,930 + 2 = **700,003** ✓ |

**Rung 3 (`coop_margin_bps = 500`):**

| Quantity | Exact | Paid |
| --- | ---: | ---: |
| `coop_margin` = 700,003 × 500 / 10,000 | 35,000.15 | **35,000** |
| `members_pool` | | 665,003 |
| `members_reserve` = 665,003 × 9,999 / 10,000 | 664,936.4997 | **664,936** |
| `unallocated` | | **67** |
| each member = 665,003 × 3,333 / 10,000 | 221,645.4999 | **221,645** (× 3 = 664,935) |
| `remainder` | | **1** |
| total | | 35,000 + 67 + 664,935 + 1 = **700,003** ✓ |

Under Hamilton the three members' fractional parts (`.9999` each) tie, so
which two of them got the extra unit would depend on a tie-break — exactly
the order dependence the issue asks to rule out.
