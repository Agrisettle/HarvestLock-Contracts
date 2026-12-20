# The member lifecycle: amendments, departures and the unclaimed-share sweep (#380–#383)

The allocation a cooperative records with `set_allocation` (and, in Rungs 2
and 3, commits to with `set_allocation_root`) can still meet real life after
lock-in: a share was mistyped, a member leaves or dies, a member never
claims. This page explains the three tools for those cases and when to use
each instead of a dispute. The member pool itself (`claim_share`,
`push_shares`, `sweep_member_pool`) is described in
[transparency-ladder.md](./transparency-ladder.md).

## 1. Joint amendment (#380)

The PRD's "Member list disputed" edge case says the allocation is
"immutable post-lock-in except by joint amendment". `amend_allocation(members,
root)` is that amendment. It:

- **needs both the buyer's and the cooperative's auth.** Neither can change
  how the members' money is divided on their own;
- **keeps the total share exactly the same** (`AllocationTotalChanged`
  otherwise). An amendment changes how the cooperative's share is divided
  among members, never how much of it the members hold, so it cannot move
  value between the members and the cooperative;
- **is allowed from `Draft` through `Delivered`.** Never while `Disputed`,
  and never after `settle`, when the member pool's shares are fixed;
- **moves the root with the list.** Behind an allocation root (Rungs 2/3) a
  new `root` over the amended leaves is required (`AmendmentRootRequired`) —
  otherwise the old root would keep paying the old list. Proofs against the
  old root stop working at once. With no root, `root` must be `None`;
- **moves the registry with the list.** With a member registry configured
  (#391), members the amendment drops are released and members it adds are
  registered, with the same cross-commitment uniqueness check as
  `set_allocation`. A conflict refuses the whole amendment;
- **is refused once any member has been marked departed**
  (`AllocationHasDepartures`), because a departure is recorded against the
  list as it stood;
- **is refused once any member has claimed an advance share**
  (`AmendmentAfterClaims`). Since #384 each advance the cooperative claims
  funds the member pool and members may claim their share of it before
  settlement; a member already paid under one division must not be paid
  again under another. An advance in the pool that nobody has claimed yet
  does not block an amendment — shares are computed at claim time;
- **increments the allocation version** (`get_allocation_version`) and emits
  `AllocationAmended { version, member_count, total_share_bps, root }`.

### Reading the history from events

`AllocationRecorded` is version 1. Each amendment is one `AllocationAmended`,
with `version` (a topic) counting up from 2 without gaps, so a gap means an
indexer missed an event. `tests/event_sourcing.rs`
(`path_allocation_amended_history_rebuilds_from_events`) rebuilds the whole
history from events alone and checks it against the contract's own state.
Events carry counts, totals and roots — never member hashes or PII. The
members of a given version are the list the parties agreed off chain,
checkable against `get_allocation` / `get_allocation_root` while it is
current.

### Why the total cannot change

The total share is the part of the cooperative's settlement the members are
promised. Letting an amendment change it would let the buyer and the
cooperative jointly shrink the members' part in the cooperative's favour,
with no member signature. Keeping the total fixed means an amendment can only
re-divide what the members were already promised.

## 2. Departed members (#381)

PRD §16.3: "Member dies or leaves between lock-in and settlement… No rule
exists for whether it goes to an estate, reverts to the cooperative, or is
redistributed." `CommitmentTerms::departed_member_policy` is that rule,
agreed at `initialize` and fixed from then on — no call can change it, so
neither party can pick the outcome after a member has left:

| Policy | Where the departed member's share goes |
| --- | --- |
| `ToCooperative` (default) | Added to the cooperative's settlement payment; the cooperative owes the member or their family off chain — the Rung 1 fallback. |
| `ToEstate` | Transferred to the estate wallet named when the member was marked departed. |
| `RedistributeProRata` | Left in the pool and divided among the remaining members by their shares: every remaining share is divided by the remaining total instead of the full one. |

`mark_member_departed(member_hash, estate_wallet, consent)` records the
departure. It needs the buyer's and the cooperative's auth; for a voluntary
departure, `consent` carries the member's own wallet and its proof against
the allocation root, and that wallet must sign too. The share is looked up in
the recorded allocation, never taken from the caller. At most
`MAX_DEPARTED_MEMBERS` (20) departures, because settlement resolves all of
them in one transaction.

**When the share moves** is deterministic. A departed member can claim no
more from the moment they are marked, including advance shares (#384).

- **Marked before settlement** — `settle` resolves every departure once it
  has paid the last of the season into the member pool. Each departed share
  is what the member's final claim would have paid: their floored share of
  everything funded (both advances and the settlement), less any advance
  share they claimed before leaving, so rounding is the same as for everyone
  else. An estate wallet that cannot
  receive (no trustline, deauthorized) does not block settlement: its share
  stays in the pool and is swept to the cooperative with the unclaimed
  shares. Under `RedistributeProRata` a member who has already claimed an
  advance share cannot be marked departed (`MemberAlreadyClaimed`): their
  share could no longer go back to the others in full. With every member
  departed there is nobody to redistribute to, and `settle` pays the
  cooperative the whole settlement plus whatever the advances put in the
  pool.
- **Marked after settlement** — what an unclaimed member is still owed is
  paid at once under `ToCooperative` / `ToEstate`. `RedistributeProRata` is refused
  (`RedistributionFixed`): the remaining members' shares were fixed when the
  pool was funded, and some may already have claimed.
- **Rung 1** (no allocation root) — the departure is recorded and
  disclosed, nothing more: the cooperative is paid one lump sum and
  distributes off chain.
- **A commitment that ends another way** (cancelled, defaulted, forfeited
  with advance shares still in the pool, #384) — departures are not
  resolved; the departed shares are swept to the cooperative with the
  unclaimed ones and disclosed member by member.

A departed member can neither claim (`MemberAlreadyDeparted`) nor be pushed a
share. See [terminal-outcomes.md](./terminal-outcomes.md) §3.6 for the
branches.

## 3. The member claim window and the sweep (#382)

`CommitmentTerms::member_claim_window_secs` is how long members have to
claim once settlement funds the pool (`0`, the default, keeps the tranche
`claim_window_secs` every commitment used before; at most
`MAX_MEMBER_CLAIM_WINDOW_SECS`, 90 days). The window is inclusive: a claim at
exactly `claim_deadline` succeeds, and the sweep's earliest second is
`claim_deadline + 1` — the same complementary pair as the tranche claim and
reclaim guards (`tests/deadline_boundary.rs`).

Claims before the commitment ends are never refused (#384); the window
only runs once it has ended. After the window, the permissionless
`sweep_unclaimed_member_shares(limit)`
pays the unclaimed total to the cooperative (the Rung 1 fallback) and emits
one `MemberShareSwept { member_hash, amount }` per member who did not
claim their full share — the amount is what they were still owed, net of
any advance share they took.
The transfer happens once, on the first call; the per-member disclosure is
paged (at most `MAX_SWEEP_DISCLOSURES`, 20, per call) behind a stored cursor,
so a 200-member allocation needs ten calls and each member is named exactly
once. `sweep_member_pool` still sweeps without the per-member events; calling
`sweep_unclaimed_member_shares` after it discloses without moving anything.
Members who claimed before the sweep are unaffected; a claim after it fails
with `ClaimWindowClosed`.

Conservation — whatever subset of members departs and claims, under every
policy, settlement + claims + the sweep move exactly the cooperative's
settlement payment out of the escrow and leave nothing behind — is a
property test in `tests/member_lifecycle.rs`. How the instance stays alive
through the window is in [storage-ttl.md](./storage-ttl.md).

## 4. Member events (#383)

Every member-level payout has its own event, keyed by the member's salted
hash, never PII:

| The issue's name | The event | Emitted by |
| --- | --- | --- |
| `MemberPaid` | `SharePushed` (or `ShareToCooperative` for a member without a wallet) | `push_shares` |
| `MemberShareClaimed` | `ShareClaimed` | `claim_share` |
| `MemberShareSwept` | `MemberShareSwept` | `sweep_unclaimed_member_shares` |
| `MemberShareRedirected` | `MemberShareRedirected` | `settle`, `mark_member_departed` |
| — | `MemberDeparted` | `mark_member_departed` |
| — | `AllocationAmended` | `amend_allocation` |

`SharePushed` and `ShareClaimed` shipped with the member pool (#378, #388)
before this issue named them; they keep their names so existing indexers do
not break. Every shape is pinned in `contracts/escrow/events.snapshot`
(`tests/events_snapshot.rs`) and every cost measured in
`tests/event_cost.rs` (see [gas-costs.md](./gas-costs.md)).

## Amend, mark departed, or dispute?

| Situation | Use | Why |
| --- | --- | --- |
| A share was mistyped, or members agree to re-divide their shares | **Amend** | A genuine correction both parties accept. Nothing is contested, so there is nothing to freeze. |
| A member joins or leaves and the others' shares change to absorb it, by agreement | **Amend** | Same total, re-divided. Do this instead of marking a departure if you want the leaver removed outright. |
| A member dies or leaves and the agreed policy should decide where their share goes | **Mark departed** | The policy fixed at `initialize` settles it deterministically, with no negotiation. |
| The buyer and the cooperative disagree about the member list | **Dispute** (`flag_dispute`) | An amendment needs both signatures, so a disagreement cannot be forced through by one. Flagging freezes the deal — no amendment or departure runs while `Disputed` — until the parties agree or the dispute window lapses. See [dispute-scope.md](./dispute-scope.md). |
| The disagreement is about grade or quantity | Neither | That is the warehouse operator's appeals process, not this contract's ([dispute-scope.md](./dispute-scope.md)). |
| The deal is already `Settled` | Neither, mostly | Members' shares are fixed. A departure can still be marked for an unclaimed member under `ToEstate` or `ToCooperative`. |

Rule of thumb: **amend** when both parties agree on the new list; **mark
departed** when a member leaves and the agreed policy should decide their
share; **dispute** when the parties do not agree.
