# Allocation amendments — when to amend, when to mark a departure, when to dispute (#380)

The PRD's "Member list disputed" edge case says the allocation is
"immutable post-lock-in except by joint amendment". This page explains the
joint amendment (`amend_allocation`, `amend_allocation_root`), and how it
differs from the two other tools that touch a cooperative's member list after
lock-in: marking a member departed (#381) and flagging a dispute.

## What an amendment is

An amendment replaces the recorded allocation with a new one: a stored list
(`amend_allocation`) or a Merkle root (`amend_allocation_root`, #376),
whichever the previous version was. It:

- **needs both the buyer's and the cooperative's auth.** Neither can change
  how the members' money is divided on their own;
- **keeps the members' total share exactly the same.** An amendment changes
  how the cooperative's share is divided among members, never how much of it
  the members hold, so it cannot move value between the members and the
  cooperative (`AllocationTotalChanged` otherwise);
- **is allowed from `Draft` through `Delivered`.** It is never allowed while
  `Disputed` or after `settle`, when members' amounts are fixed;
- **is refused once any member has been marked departed**
  (`AllocationHasDepartures`), because a departure is recorded against the
  list as it stood;
- **increments the allocation version** (`get_allocation_version`) and emits
  `AllocationAmended { version, member_count, total_share_bps }`.

### Reading the history

Version `0` is the allocation as first recorded (`AllocationRecorded` or
`AllocationRootCommitted`). Each amendment is one `AllocationAmended`, with
`version` counting up from `1` without gaps. An indexer can rebuild the
whole history from events alone, and a gap in `version` means it missed an
event. `tests/event_sourcing.rs`
(`path_allocation_amended_history_rebuilds_from_events_alone`) does exactly
that. Events carry counts and totals, never member hashes or PII. The members
of a given version are whatever list or tree the parties agreed off chain,
checkable against `get_allocation` or `get_allocation_root` while it is
current.

## Amend, mark departed, or dispute?

| Situation | Use | Why |
| --- | --- | --- |
| A share was mistyped, or members agree to re-divide their shares | **Amend** | A genuine correction both parties accept. Nothing is contested, so there is nothing to freeze. |
| A member joins or leaves and the others' shares change to absorb it, by agreement | **Amend** | Same total, re-divided. Do this instead of marking a departure if you want the leaver removed outright. |
| A member dies or leaves after lock-in and the agreed policy should decide where their share goes | **Mark departed** (`mark_member_departed`) | The policy fixed at `initialize` (`ToEstate`, `ToCooperative` or `RedistributeProRata`) settles it deterministically. See [terminal-outcomes.md](./terminal-outcomes.md) §3.6. |
| The buyer and the cooperative disagree about the member list | **Dispute** (`flag_dispute`) | An amendment needs both signatures, so a disagreement cannot be forced through one. Flagging freezes the deal (no amendment can run while `Disputed`) until the parties agree or the dispute window lapses. See [dispute-scope.md](./dispute-scope.md). |
| The disagreement is about grade or quantity | Neither | That is the warehouse operator's appeals process, not this contract's ([dispute-scope.md](./dispute-scope.md)). |
| The deal is already `Settled` | Neither | Members' amounts are fixed. A departure can still be marked for an unpaid member under `ToEstate` or `ToCooperative`; nothing else changes. |

Rule of thumb: **amend** when both parties agree on the new list; **mark
departed** when a member leaves and the agreed policy should decide their
share; **dispute** when the parties do not agree.

## Why the total cannot change

The total share is the part of the cooperative's settlement the members are
promised. Letting an amendment change it would let the buyer and the
cooperative jointly shrink the members' part in the cooperative's favour,
with no member signature. Keeping the total fixed means an amendment can only
re-divide what the members were already promised.
