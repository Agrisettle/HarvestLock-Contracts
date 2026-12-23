# Persistent storage TTL / archival audit (#98)

Scope: every ledger entry this contract creates or touches, checked
against Soroban's state-archival rules — does each entry get its TTL
extended somewhere, or can a legitimately dormant commitment have its
own state archived out from under it? Method: a line-by-line read of
every `env.storage()` call in `contracts/escrow/src/lib.rs` (there is no
other contract source — `reflector.rs` only makes cross-contract calls,
and `api/` doesn't exist in this repo), plus two host-level probes run
as tests against the pinned `soroban-sdk = 28.0.0` (see the Tests
section). This audit is *pre-fix* state → *fix* → *residual risk*, in
that order, because the headline finding was a real gap.

## Headline finding: the structure differs from the issue's framing — and the gap is real anyway

The issue asked to enumerate "every key written via
`env.storage().persistent()`". The honest answer after grepping every
call site: the commitment and oracle configuration use instance storage,
while the allocation ledger uses one separate persistent entry. The audit
therefore changes from "N entries, N TTL strategies" into something much simpler —
and much worse before this fix:

1. `DataKey::Commitment` and `DataKey::OracleConfig` are fields of the
   instance entry; `DataKey::Allocation` is a separate persistent entry, and so is each
   `DataKey::ApprovedBuyer(address)` (#434).
   Instance storage isn't one ledger entry per key; the whole key/value map
   rides inside the instance. There is also no
   separate entry for "pending-dispute state" — `dispute_pre_status`
   and `dispute_deadline` are fields of the `Commitment` struct.
2. Consequently there are two TTLs to manage: the instance/code entry's
   TTL and the allocation entry's TTL. Both are extended on the normal
   access path.
3. The bad part: **nothing extended that TTL anywhere before this
   change.** No call site, no read path, no deployer hook. And Soroban
   does *not* auto-extend a contract instance's TTL merely because the
   contract was invoked — this was verified empirically against the
   `env-host`, not assumed (see "Empirical facts" below). A deployed,
   initialized, then silent escrow — e.g. `Draft` or `Locked` with no
   deadline forcing anyone to act, exactly the case #98 named — decays
   to archival with its escrow sitting in the token contract's own
   books, and every function of the escrow instance starts failing the
   moment its entry is gone. That is a real gap: state archived while
   still needed, funds reachable-by-no-one until a restore.

## Empirical facts pinned by tests (host behavior, not folklore)

From `soroban-sdk` 28.0.0 / `soroban-env-host` 28.0.2, verified by
running code in this repo's own test suite:

- **Deploy/`register` gives the instance entry the network's
  `min_persistent_entry_ttl`** and nothing more. In the test host's
  default `LedgerInfo` that is 4,096 ledgers (`ttl at deploy ==
  min_persistent − 1`, asserted in
  `dormant_instance_is_rescued_by_the_first_call`).
- **Invoking the contract never touches its TTL.** After 3,996 ledgers
  of silence, `get_ttl()` is exactly the deploy value minus the
  dormancy; a successful `get_status()` before the fix left it
  unchanged (probe behavior; the same decay is asserted post-fix
  *above* the bump threshold in
  `locked_commitment_survives_long_dormancy_via_read_path_ttl_bumps`).
- **TTL decays 1:1 with ledger closes** while dormant.
- `env.storage().instance().extend_ttl(threshold, extend_to)` only acts
  when the entry's remaining TTL is *below* `threshold`, and the new
  `live_until_ledger` is clamped by the network's `max_live_until_ledger`
  (`= sequence + max_entry_ttl − 1`). In the test host, `max_entry_ttl`
  is 6,312,000 ledgers.
- The real-network numbers are whatever the target network configures —
  `min_persistent_entry_ttl`, `max_entry_ttl`, and the archival/bucket
  window are `getLedgerEntries`-readable ConfigSettings on any live
  network (testnet/pubnet values change with protocol config votes;
  this sandbox has no RPC access, so the doc deliberately doesn't print
  a pubnet number as fact). The strategy below is parameterized off
  `env.storage().max_ttl()` for exactly that reason: the contract never
  hard-codes a network's numbers.

## Entry-by-entry table (post-fix state)

The commitment and oracle configuration share the instance entry; the
allocation ledger is deliberately isolated in its own persistent entry. Rows
still identify the logical keys so the table answers the issue's "every key"
framing.

| Ledger entry / key | Durability | Written at (all sites) | Read at | TTL before #98 | TTL now |
|---|---|---|---|---|---|
| Contract instance entry — holds `DataKey::Commitment` | instance (Persistent durability, entry-scoped TTL) | `initialize` (first `set`), `save()` from `lock`, `expire_draft`, `release_advance_*`, `mark_checkpoint`, `claim_*`/`reclaim_*` (via `claim_tranche`/`reclaim_tranche`/`open_tranche`), `ready_for_delivery`, `fund_remainder`, `expire_remainder_window` (`_with_bounty`), `reclaim_on_nondelivery`, `expire_delivery_window` (`_with_bounty`), `confirm_delivery`, `fund_floor_topup`, `expire_floor_topup_window`, `settle`, `resolve_fx_shortfall`, `fund_fx_shortfall`, `expire_fx_shortfall_window` (`_with_bounty`), `cancel`, `cancel_with_unwind`, `reassign_buyer`, `reassign_operator`, `extend_delivery_deadline`, `flag_dispute`, `resolve_dispute`, `expire_dispute_window` | `load()` — every public function except `initialize`; `initialize`'s duplicate-guard `has` | deploy-time `min_persistent_entry_ttl`, **never extended** — archived if not touched within that window, escrow stranded | re-rented to network `max_ttl` whenever below `max_ttl/2` by `bump_instance_ttl`, called from `load()` (every read *and* every write path) and from `initialize` |
| instance entry — `DataKey::OracleConfig` | instance | `initialize` (when `Some`), `replace_oracle_config` | `get_oracle_config`, `oracle_rate`, `settle` (`has` guard), `resolve_fx_shortfall`, `confirm_delivery` | same single TTL; same gap | covered by the same bump (same entry) |
| instance entry — `DataKey::UnwindTerms` | instance | `cancel_with_unwind` only (one-time, terminal) | `get_unwind_terms` | not applicable before #452 | covered by the same bump (same entry) |
| persistent entry — `DataKey::Allocation` | persistent | `set_allocation` (one-time); **removed** by `expire_draft` (#454) when an unlocked `Draft` expires | `get_allocation` | not applicable before migration | re-rented to `max_ttl` when below `max_ttl/2`; explicitly freed on `expire_draft` so abandoned drafts stop carrying allocation rent |
| instance entry — `DataKey::SplitPaid` | instance | `resolve_dispute_split`, `arbiter_rule_split` (once, entering `SettledBySplit`) | `get_receivable_view` | not applicable before #433 | covered by the same bump (same entry) |
| instance entry — `DataKey::Cover` | instance | `set_cover` (set or remove, `Draft` only) | `lock`, `get_cover` | not applicable before #435 | covered by the same bump (same entry) |
| persistent entries — `DataKey::ApprovedBuyer(address)` | persistent | `set_buyer_approval` (set or remove) | `is_buyer_approved`, `transfer_buyer` | not applicable before #434 | extended to `max_ttl` when approved, not on reads: an approval nobody uses for that long is archived, and the transfer that needs it must restore it |
| Contract WASM code entry (`ContractCode`) | persistent | `install`/`deploy` | host loads it on every call | deploy-time minimum, never extended | `Instance::extend_ttl` rents instance **and code** together — asserted in `dormant_instance_is_rescued_by_the_first_call` |
| Token balances (escrow's holdings) | *not this contract's entry* — lives in the token contract's own ledger state | `lock`/`fund_*` transfers | `balance()` calls in `settle`/`expire_*`/`reclaim_*`/`cancel` | unaffected by escrow archival — this is *why* archival strands funds instead of destroying them | unchanged; still the token contract's own TTL story |

## TTL target decision

The implementation keeps topping the instance up to `max_ttl`; it does not
cap the extension at `delivery_deadline` or another stored deadline. A
deadline-derived horizon is not a reliable upper bound on a commitment's
useful life: a `Draft` with `draft_expiry_secs == 0` can remain open until
someone locks it (when `draft_expiry_secs > 0`, `expire_draft` (#454) provides
a permissionless close that transitions `Draft -> Cancelled` and removes any
pre-lock `DataKey::Allocation` persistent entry so abandoned drafts stop
consuming allocation storage), and a dispute can be resolved by agreement
without consuming the lapse cap, then opened again. Those paths can move the
last reachable action later without a fixed maximum. Capping the TTL at a
currently-known deadline could therefore archive a still-actionable commitment.
Max-TTL remains the conservative choice until the lifecycle has a hard end time.

The rent tradeoff is material. The testnet cost record in
[`gas-costs.md`](./gas-costs.md#ttl-extension-rent-tradeoff) measured **4,092,383
stroops gross rent** for the fresh-instance `initialize` extension to max TTL.
For scale, if rent were linear in TTL and a ledger closed every five seconds,
120 days is 2,073,600 ledgers, or **32.9%** of the test host's 6,312,000-ledger
max TTL. A hypothetical extension of that length would be about **1,344,000
stroops**, roughly **2,748,000 stroops less** than the measured max-TTL
extension. This is an illustrative pro-rata estimate, not a second measured
transaction: actual rent depends on the network's rent settings, ledger
interval, entry size, current TTL, and any safety/window allowance. It also
does not cover the unbounded lifecycle cases above.

## The fix (what changed in `lib.rs`)

- New internal `bump_instance_ttl(env)`: `let max_ttl =
  env.storage().max_ttl(); env.storage().instance().extend_ttl(max_ttl
  / 2, max_ttl);` plus the same threshold strategy for the persistent
  allocation entry.
- Called at the top of `load()` — which every public entry point but
  `initialize` already funnels through, reads (`get_status`,
  `get_commitment`, `get_allocation`, `get_oracle_config`, `oracle_rate`)
  and mutations alike — and once inside `initialize` after its writes
  (`initialize` deliberately can't call `load`, there's nothing stored
  yet).
- Strategy: re-rent **only when remaining TTL < half the network
  maximum**, topping back to the maximum. The choice to retain max-TTL,
  rather than cap at a known deadline, is explained above. Consequences: (a) a dormant
  commitment is rescued by the *first* touch of any kind, including the
  API's routine permissionless reads; (b) once topped, steady-state
  calls cost no rent at all (no-op above the threshold — asserted in
  the second test); (c) rent is paid at most once per half-max lifetime
  per contract, i.e. roughly twice per network `max_entry_ttl` window
  even for the busiest deals. No state-machine logic or auth is
  touched, so all 191 pre-existing tests kept passing unchanged (see
  Tests).

## Storage layout

All three logical keys share the contract instance entry, so the size that
matters for the network limit is the serialized `LedgerEntry`, not just the
size of an individual Rust value. The measurement test uses
[`soroban_sdk::xdr::ToXdr`](https://docs.rs/soroban-sdk/29.0.1/soroban_sdk/xdr/trait.ToXdr.html)
for each stored value and the ledger snapshot's XDR for the complete instance
entry. The test-host limit is **65,536 bytes**
(`max_contract_data_entry_size_bytes` in the pinned SDK's resource-limit
configuration; see the [official SDK source](https://github.com/stellar/rs-soroban-sdk/blob/v29.0.1/soroban-sdk/src/testutils/cost_estimate.rs#L150-L160)).
Network configuration can change, so the 65,536-byte value is the documented
reference for this pinned SDK and the live network should still be checked
before a deployment.

The allocation is now its own persistent entry. “Instance entry” includes the
ledger-entry framing; the final column is the combined footprint of the
instance and allocation entries.

| Stage | `Commitment` | `OracleConfig` | Persistent allocation | Instance entry | Total footprint |
|---|---:|---:|---:|---:|---:|
| Fresh `Draft` | 1,348 B | — | — | 1,488 B | 1,488 B |
| With oracle config | 1,348 B | 188 B | — | 1,708 B | 1,708 B |
| With full allocation | 1,348 B | 188 B | 20,012 B | 1,708 B | 21,752 B |
| With 16-entry grade schedule | 1,452 B | 188 B | 20,012 B | 1,856 B | 21,868 B |

The test keeps the worst-case instance below **50%** of the 65,536-byte
reference limit (32,768 B), and also asserts component bounds of 4,096 B for
`Commitment`, 512 B for `OracleConfig`, and 24,000 B for a 200-member
allocation. The 200-member allocation is the dominant addition: it contributes
about 20 KB by itself. Expanding the grade schedule from the ordinary
three-entry fixture to the allowed sixteen entries adds 104 B to the
`Commitment`; the oracle config is comparatively small.

## Factory deployment index (#390)

The factory keeps its own persistent entries, separate from any escrow
instance: for each of the three parties a `*Count(address)` holding the index
length and one `*At(address, position)` per commitment. They are append-only —
a commitment keeps the position it was deployed at for the life of the factory,
which is what makes `commitments_by_*` paging stable.

| Entry | Storage | Written by | Read by |
|---|---|---|---|
| `BuyerCount` / `CooperativeCount` / `OperatorCount` | persistent | `deploy_and_initialize`, `rollover`, `rollover_into` | `*_commitment_count`, every `commitments_by_*` |
| `BuyerAt` / `CooperativeAt` / `OperatorAt` | persistent | the same three | `commitments_by_*` |

### TTL strategy for index entries

Each entry is extended to the network maximum, refreshed once it has run down
to half — the same policy and the same `max_ttl() / 2` threshold the escrow
applies to its allocation entry, so there is one rule to reason about rather
than two.

Extension happens on **write and on read**: appending bumps both the new entry
and the count, and `count`/`page` bump each entry they touch. An index that is
actively read therefore maintains itself and needs no keeper at all.

The gap that needs the keeper is an index that is written once and then never
read — a buyer who deployed a commitment and whose index nobody queries for
six months. For those, `tools/ttl-keeper` is the answer, but note what it does
and does not cover: it extends a **contract instance and its Wasm code entry**,
not arbitrary persistent entries under them. Keeping a dormant index alive
therefore needs either

- a periodic read of the index, which is a plain simulation against
  `commitments_by_buyer` and costs nothing but an RPC call — the index entries
  are bumped by the read itself, so the keeper can be a read loop rather than a
  signed transaction; or
- `stellar contract extend --key` against the specific `FactoryKey` entries,
  which is what a keeper has to do if it wants to extend without simulating a
  contract call.

Archival is not loss: an archived index entry can be restored, and the
commitment it points at is a separate contract whose own instance TTL is
managed independently. A stale index cannot make a commitment unreachable — it
can only fail to list it until the entry is restored.

### Archival, restore and read cost (#492, #493)

Index entries outlive any one commitment, so they are tested through an
archival, not only at write time:

- `index_entries_are_extended_on_write_and_restored_after_archival` — every
  count and entry is at `max_ttl` after the deployment that wrote it; after the
  ledger passes that TTL they are archived, and the next read brings the whole
  index back, in order, with the TTL re-extended. A listing or capacity check
  that finds an archived entry must restore it first (a `RestoreFootprint`
  preamble on the network); it must not treat the missing entry as an empty
  history.
- `a_read_only_extends_the_entries_it_returns` — a page read re-rents the count
  and the entries it returned, and nothing else. An entry in a page nobody has
  read stays on its decayed TTL, which is why a rarely-read index still needs
  the periodic read or `stellar contract extend --key` described above.
- `page_reads_stay_bounded_at_every_index_size_and_page_size` — at 10, 100,
  1,000 and 5,000 entries, with requested page sizes of 10, 50 and 100, read at
  the head and at the tail of the index. The number of entries read and written
  is set by the page, not by the index length, and stays inside the network's
  per-transaction limits.

**Maximum page size: `MAX_INDEX_PAGE = 50`.** A request for more is clamped to
50 rather than rejected, so a caller asking for 100 receives 50 and walks on
with `offset + 50`. A page also extends the TTL of each entry it returns, so a
page is a write of up to 51 ledger entries (the count plus the entries), well
inside the 200-entry write limit. The cap is enforced in `page()`.

### Measured cost of indexing one deployment

From `deployment_index_cost_is_measured` in `contracts/factory/src/lib.rs`,
against the pinned SDK:

| Metric | Per deployment |
|---|---:|
| CPU instructions | 224,434 |
| Memory bytes | 84,266 |
| Write ledger entries | 6 |
| Write bytes | 944 |

Six writes is one count plus one entry for each of the three parties. That is
the whole deploy-cost increase the index adds: the rest of
`deploy_and_initialize` — the deployment itself and `initialize` — is
unchanged. For scale, the per-transaction write-entry limit in the pinned
host's configuration is 200, so the index uses 3% of it; the dominant cost of a
deployment remains the escrow instance it creates, not the six index entries.
The test asserts the write-entry count exactly and bounds CPU, so a later
change that makes indexing materially more expensive fails there rather than
on a testnet bill.

## The member claim window (#382)

Unclaimed member shares sit in the escrow's token balance, but the record of
who is owed what lives in this contract's entries. If those were archived
during the member claim window, a member could not claim and the sweep could
not run. The strategy, entry by entry:

| Entry | How it stays alive through the window |
|---|---|
| Instance entry (`MemberPool`, `MemberPoolFunded`, `AllocationRoot`, `PayoutTerms`, `DepartedMembers`, `SweepCursor`, `AllocationVersion`) | `settle`, like every entry point, re-rents it to the network `max_ttl` through `load()` → `bump_instance_ttl`. |
| `DataKey::Allocation` | Re-rented with the instance by `bump_allocation_ttl` on every `load()`; the sweep reads it to name unclaimed members. |
| `MemberClaimed(hash)` | Extended to `max_ttl` when written by a claim, a push or a post-settlement departure. A missing marker reads as "unclaimed", so a marker that was never written cannot strand anyone. |
| `MemberWallet(hash)` | Extended to `max_ttl` when written. A wallet bound long before settlement could age out; the member then pulls with `claim_share` instead of being pushed — never nobody. |

`member_claim_window_secs` is capped at `MAX_MEMBER_CLAIM_WINDOW_SECS` (90
days) at `initialize` (`InvalidMemberClaimWindow`), well inside the network's
maximum entry lifetime, so the extension `settle` gives the instance on its
own outlives the claim deadline even if nobody calls the contract during the
window. The sweep is permissionless, so the cooperative, the API or any
keeper can close the window as soon as it lapses; until someone does,
members who missed the deadline still cannot claim (`ClaimWindowClosed`) and
the shares wait, recoverable, for the sweep. After the sweep the pool entry
is removed and only the disclosure cursor remains until the last page of
`MemberShareSwept` events has been emitted.

## Residual risk, documented instead of hidden

The fix makes *any* activity keep the deal alive, but it cannot make the
entry immortal: a commitment that receives **zero calls of any kind for
more than the network's maximum instance lifetime** still gets archived.
That is inherent to instance storage under Soroban's state archival —
no in-contract call can extend an entry past the network max — so the
remaining handling is operational:

1. **Prevention**: the app/API already polls `get_status` /
   `get_commitment` for cache display; with `load()` bumping, that
   polling *is* the keeper job, for free up to the threshold. For a
   separate operational keeper, use the [TTL keeper tool](../tools/ttl-keeper/README.md)
   from a funded cron identity. It reads both the contract instance and
   Wasm-code TTL, reports contracts below the configured threshold, and
   runs `stellar contract extend` for those contracts. This bounds dormancy
   below the max lifetime and prevents eviction outright.
2. **Recovery if eviction already happened**: the archived instance
   entry stays restorable for the network's archive/bucket window —
   `stellar contract restore` (a subcommand of the same CLI this repo's
   CI uses) brings the entry back *with* its instance storage (the
   `Commitment` included), after which the deal resumes exactly where it
   stopped, because the token balance never left. This is the whole
   reason escrow stranding is recoverable rather than fatal.
3. **After the restore window closes**: the state is gone permanently —
   the escrow's token balance stays in the token contract but this
   contract can no longer be called. Nothing about the escrow design
   could recover from that except redeploying the instance (fresh id, no
   state). This is called out because it is the actual worst case of
   the gap #98 asked about; the fix shrinks its probability to
   "nobody ever touches a live deal for longer than the network's
   maximum instance lifetime", which prevention step 1 bounds.

## What the failed-transaction case costs

`extend_ttl` from `load()` runs before guards can still reject (e.g.
`InvalidState`): in Soroban a *failed* transaction's whole footprint
rolls back, TTL bumps included, so rejected calls pay no rent and leave
no partial extension. The same rollback property is what makes
`confirm_delivery`'s check-before-mutate ordering (#95) safe under both
old and hypothetical-new orderings.

## Tests

- `dormant_instance_is_rescued_by_the_first_call` — a deployed instance
  starts at exactly `min_persistent_entry_ttl − 1` (test host: 4,095),
  decays 1:1 through 3,996 ledgers of silence to 99 with no auto-bump,
  and the first call that reaches it (`initialize`) re-rents the entry —
  *and its WASM code entry* — to the full network `max_ttl`.
- `locked_commitment_survives_long_dormancy_via_read_path_ttl_bumps` —
  after `lock`, one permissionless `get_status` read past the half-max
  dormancy point re-rents the whole instance to max, a subsequent read
  while still above the threshold deliberately does *not* re-rent
  (amortized rent), and the rescued `Locked` commitment is still fully
  functional (status and escrowed balance intact).

Both live in `contracts/escrow/src/test.rs`; run with `cargo test
--locked` from `contracts/escrow`.

## Files

- `contracts/escrow/src/lib.rs` — `bump_instance_ttl`, calls from
  `load()` and `initialize()`, module-doc paragraph, and the doc
  comments recording the #95 ordering conclusion and the #96
  abandoned-at-Draft answer (no funds ever moved at that stage).
- `docs/minimal-example.md` — the #97 walkthrough, whose step table
  notes storage lifetime as a standing obligation of *any* commitment,
  minimal or not.

## Factory capacity, exposure, and programme entries (#392–395)

The factory adds persistent entries for cooperative capacity and live
contracted quantity, buyer/region/token caps and exposure, region/token
exposure, per-escrow capacity reservations, and programme indexes. The
immutable region-wide ceiling and trusted escrow WASM hash are in the factory
instance entry.

Every factory persistent-key read that finds a value, write, and reservation
release extends that entry to `max_ttl` once it is below half the maximum.
Programme and party index count/position entries use the existing `append`,
`count`, and `page` TTL helpers. Terminal escrow transitions call `release_capacity` with escrow
authorization; that callback updates the aggregate quantity and exposure and
marks the reservation released exactly once. These writes are atomic with the
terminal transition.

As with the existing indexes, actively used capacity/exposure keys maintain
their own TTL. An archived key must be restored before it can be used again;
the application should monitor factory storage as well as escrow instances,
and must not treat a failed/restoration-required read as zero exposure. A
buyer-controlled cap is not replaced on chain by an administrator: a buyer
can set or restore only their own cap, and the factory's immutable regional
ceiling remains the upper bound.
