# Migration runbook — what happens to in-flight commitments when a new WASM is released

This describes the design **as it exists today**.

The premise, from [threat-model.md](./threat-model.md) entry 26: there is no
admin key, no proxy, and no upgrade function. A deployed instance runs the WASM
it was deployed with **forever**. Uploading a new build creates a new hash; it
does not change any instance that already exists. A live commitment reaches new
code only by **consented migration** (§7): it moves to a new instance, and every
party signs for it.

## 1. What a new WASM does and does not affect

| Artifact | Changes at a WASM release? |
| --- | --- |
| The new build's hash | Yes — that is the release |
| Instances created **after** the API is repointed | Yes — they run the new hash |
| Instances created **before** it | **No** — same code, same storage, forever |
| `ESCROW_WASM_HASH` in the API environment | Yes — it is the pointer new deals read |
| An open commitment's `Commitment` struct | No — nothing rewrites it in place |

`ESCROW_WASM_HASH` is read when the API creates a contract instance for a new
deal. The sibling `api/` repo deploys one instance per commitment, so "the
contract version" is a per-deal property, not a global one: two live deals can
legitimately be on different hashes at the same time. The hash a deal was
created with is the hash it will always have.

No off-chain job can move a commitment without the parties re-signing. A
*live* commitment gets onto new code in one of two ways: end it and start a new
one (§4), or move it with `migrate_to` (§7), which keeps its funds, state and
deadlines and needs the signature of every party.

## 2. Operator checklist at a release

1. **Mint the version and record the hash.** [versioning.md](./versioning.md) §2
   and §3 for the label, [CHANGELOG.md](../CHANGELOG.md) for the entry, and
   [commitment-schema-history.md](./commitment-schema-history.md) for the shape
   the new hash produces.
2. **Upload before repointing.** `stellar contract upload` the build, then set
   `ESCROW_WASM_HASH` to the returned hash. Reversing these two steps is the
   process gap HANDOFF Deployment 4 records: instance creation references a hash
   that must already exist on-chain, and fails otherwise. Uploading is not the
   same as deploying an instance.
3. **Do not touch existing commitments.** There is nothing to run against them.
   Their rows in the API keep their own contract ID; the new
   `ESCROW_WASM_HASH` is irrelevant to them.
4. **Keep the old decoder reachable until the old deals are terminal.** An
   indexer or API that decodes `get_commitment` must use the shape for the
   instance's hash, not the latest bindings — see
   [commitment-schema-history.md](./commitment-schema-history.md) §13. This is
   the one concrete engineering task a release creates.
5. **Tell the parties what the release does to them:** nothing, unless they
   choose to move a live deal (§3–§4).

## 3. Per-status: what a party can do about a live deal

`cancel` is the **only** route from a live commitment to a new one. It requires
the buyer **and** the cooperative in the same invocation (the warehouse operator
does not sign), and is accepted from any status **before `Delivered`**:
`Draft`, `Locked`, `Advance1Released`, `CheckpointPassed`, `Advance2Released`,
`ReadyForDelivery`.

`cancel` refunds the contract's **entire current token balance** to the buyer
and sets `Status::Cancelled`. It does not claw back anything already paid out.
Terminal outcomes and their payouts are in
[terminal-outcomes.md](./terminal-outcomes.md); this table only covers the
migration decision.

| Status at release | `cancel` available? | Buyer gets refunded | Cooperative keeps | What is lost by cancelling | If cancel is not what you want |
| --- | --- | --- | --- | --- | --- |
| `Draft` | Yes | Nothing (0 escrowed) | — | Only gas | Nothing to migrate; abandon it or proceed |
| `Locked` | Yes | The whole deposit | Nothing yet | Gas; the deal is gone | Finish on the old code |
| `Advance1Released` | Yes | Deposit **minus any claimed advance 1** | Advance 1, if claimed | Any claim already made is not recovered | Finish on the old code |
| `CheckpointPassed` | Yes | Deposit minus claimed advance 1 | Advance 1, if claimed | As above | Finish on the old code |
| `Advance2Released` | Yes | Deposit minus claimed advances 1 and 2 | Both claimed advances | Both claims are not recovered | Finish on the old code |
| `ReadyForDelivery` | Yes | The whole remaining balance (deposit + funded remainder, minus claims) | Any claimed advances | Remainder funded is returned to the buyer; claims stay | Finish on the old code, or let the deadline run |
| `Delivered` | **No** — past the cancel range | — | — | — | `settle` on the old code (permissionless) |
| `Disputed` | **No** | — | — | — | `resolve_dispute` (all three parties) or `expire_dispute_window` (permissionless) first; then see the restored status |
| `Settled`, `Cancelled`, `Defaulted`, `Forfeited` | No — absorbing | — | — | — | Nothing left to do; the deal is over |

Notes the table compresses:

- **Cancelling from `Disputed` is a two-step.** A dispute freezes every other
  transition. Resolve it first; it restores the exact pre-dispute status. If
  that status is `Delivered`, `cancel` is still unavailable (the dispute could
  have been flagged from `Delivered`), and the deal must settle on the old code.
- **An unclaimed tranche is still refundable.** If an advance was released but
  never claimed, its money is still in the contract, so `cancel` returns it with
  the rest of the balance — the cooperative only keeps what it actually claimed.
- **Cancellation is not a default.** It records no reputation consequence
  (`terminal-outcomes.md` §7): neither party is marked as having failed.
- **Nothing forces a decision at release time.** The old deal keeps working
  under the old WASM. Cancelling is a convenience for parties who want the new
  code now, not a maintenance obligation.

## 4. Exact steps for moving a live commitment

This is a **replace**, not a migrate: a new contract instance with a new ID and
a fresh `Commitment`. There is no atomic swap between the two instances, so the
parties have to sequence it themselves.

1. **Agree the unwind and the new terms off-chain.** `cancel` needs both
   signatures, and the replacement is a brand-new deal whose terms
   (`initialize`'s arguments) can differ from the old one. Agree both before
   anyone signs anything.
2. **Confirm the replacement build is uploaded** and `ESCROW_WASM_HASH` points
   at it (§2, steps 2–3), or the instance creation for the replacement will
   fail after the old deal has already been cancelled.
3. **Buyer and cooperative co-sign `cancel` on the old instance.** One
   invocation with two auth entries. In the `api/` repo this is
   `submitMultiPartyCall` (`api/test/helpers.ts`); signing the same transaction
   object twice with the SDK is **not** equivalent and fails with
   `TxBadAuthExtra` — the per-entry `SorobanAuthorizationEntry` signatures are
   what the host checks (HANDOFF Deployment 3 records the two false starts).
4. **Verify, don't assume.** Read back `get_status` → `Cancelled`, and the
   token balance → the buyer's before/after difference equal to the contract's
   previous balance. A submitted transaction is not evidence the refund landed.
5. **Create the replacement.** The new instance's `initialize` is buyer-signed;
   it takes the oracle config (if any), windows, quantity and grade schedule
   afresh. If the buyer is re-funding from the refund, `cancel` must land first.
6. **Re-record the allocation, if there is one.** The ledger lives in the old
   instance's storage; nothing carries across. The cooperative calls
   `set_allocation` on the new instance from `Draft`, generating a **fresh salt
   per member** — reusing the old `member_hash` values would defeat the erasure
   property the ledger is built around (see
   [allocation-salt-analysis.md](./allocation-salt-analysis.md)).
7. **Re-lock and continue.** `lock` on the new instance starts the new deal at
   `Draft → Locked`. All deadlines are computed from the new `created_at`; the
   old deadlines are irrelevant and are not carried over.

What is **not** recoverable through any of this: advances already claimed (they
are the cooperative's money at that point), gas already spent, and the old
instance's allocation ledger as a *live* record — it remains on-chain for audit
but no function on the new instance reads it.

### Stored-encoding break in #495

The #495 packed-flags change alters how live `Commitment` values are stored
(one `flags: u32` bitfield instead of nine boolean map keys). Because the
contract has no upgrade path, this does not migrate live deals: an old
instance keeps its old WASM and old storage encoding, while a newly created
instance uses the new encoding. Point a new deal at a new instance as
described in §4; do not expect a #495 build to read an old instance's stored
entry directly.

## 5. What changes in the API

Only one setting matters for this decision:

- **`ESCROW_WASM_HASH`** — the build new instances are created from. Repointing
  it affects future deals only. It is not read by, and cannot affect, a deal
  that already has a contract ID.
- **The decoder for old instances** — not a setting, but the other half of a
  release: read each commitment's shape from its own hash
  ([commitment-schema-history.md](./commitment-schema-history.md)). A released
  upgrade to the latest bindings will fail on old instances' `get_commitment`,
  because fields added after that instance was deployed are absent.

## 6. Relationship to the versioning scheme

[versioning.md](./versioning.md) §1 says it plainly: there is no in-place
upgrade, and "compatibility" means *callers and ABI*. This runbook is the
operational corollary — a version bump is a new hash for new deals, and an old
deal moves only by being replaced (§4) or by consented migration (§7). The
design reasoning is in [spike-contract-upgradability.md](./spike-contract-upgradability.md).

## 7. Migrating a live commitment, with everyone's consent

`migrate_to(new_escrow, wasm_hash)` moves a commitment — funds, state, deadlines,
allocation, dispute evidence and arbitration — to a freshly deployed instance,
and marks the old one `Migrated`. It replaces the end-and-restart route of §4
where the parties want to keep the deal's clocks and history. Nothing in the
contract can do it alone: no key, no operator, no upgrade function.

**Who signs.** The buyer, the cooperative **and** the warehouse operator, each
over exactly `(new_escrow, wasm_hash)`. While an arbitration is accepted the
contract holds the arbiter's bond, so the arbiter signs too. The successor's
`import_snapshot` requires the same signatures again, so no instance can be
created that names a party who did not agree.

**Which WASM.** There is no allow-list held by any account, because whoever
held it would hold the upgrade key this design exists to avoid. The parties'
signatures are the allow-list: each signs the hash, `migrate_to` reads the
successor's real hash from the ledger and refuses a mismatch, and a party who
does not trust the build does not sign. Check a candidate with
`scripts/verify-deployment.sh` ([deployments.md](./deployments.md)).

**Steps.**

1. Upload the audited WASM (`stellar contract upload`) and note its hash.
2. Deploy an instance of it with **no** constructor arguments and do not
   initialize it. Anyone could initialize it first; if that happens the
   migration is refused and nothing moves, so deploy a fresh one.
3. Read the old commitment's `export_snapshot` and confirm it is what the
   parties expect.
4. Assemble one transaction calling `migrate_to` on the old instance; each party
   signs its auth entry, which includes the `import_snapshot` call beneath it.
5. Confirm: the old instance's `get_status` is `Migrated` and its token balance
   is `0`; the new instance's `export_snapshot` equals the one from step 3;
   the transaction's `migrated_out` and `migrated_in` events name each other.

**Statuses.** Allowed from `Draft` through `Delivered` and from `Disputed`
(the dispute continues on the successor). Refused from `Settled`, `Cancelled`,
`Defaulted`, `Forfeited` and `SettledBySplit`: nothing is left to move.

**What the old instance does afterwards.** Nothing. Every state-changing call is
refused, `available_actions` is empty and its balance is zero. Follow the
`migrated_out` event (topic: the successor) to find the new instance.

**Failure is atomic.** An unfunded or already-initialized successor, a
mismatched hash, a missing signature or an invalid snapshot reverts the whole
transaction. A token sent to the successor beforehand cannot block it: the
import requires *at least* the balance in the snapshot.

## 8. Deprecating a vulnerable WASM

When a bug is found in a build, stop new commitments using it at once, and move
live ones by consent.

1. **Stop new deployments.** The factory's guardian calls
   `deprecate_wasm(wasm_hash)`. From that ledger on `deploy_and_initialize`
   refuses the hash with `FactoryError::WasmDeprecated`. The entry cannot be
   removed. The guardian holds no authority over any deployed escrow.
2. **Check the API.** Repoint `ESCROW_WASM_HASH` to the fixed build (§2), since
   the factory only guards the path that goes through it; a direct deployment
   of the uploaded WASM is not blocked.
3. **Tell the parties of live commitments.** A deprecated build keeps running
   its instances. Each deal can move to the fixed build with §7, or finish where
   it is.
4. **If the guardian key is lost or stolen.** It can only deprecate, so the
   worst case is that this factory stops deploying; deploy a new factory with a
   new guardian. It cannot reach funds, change a hash's status back, or alter a
   live commitment.

Why a list, not a factory per release or a time-lock: see the factory crate's
module docs.
