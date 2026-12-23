# Receipt registry threat model

The receipt registry accounts for warehouse-issued lots, quantity pledges, and
capacity reservations made for one escrow instance. It prevents two live
escrows from reserving more of a registered lot than that lot contains. It is
not a global warehouse ledger and does not prove that the off-chain commodity
or evidence actually exists.

## Trust boundaries and assumptions

- The named warehouse operator controls capacity publication, lot issuance,
  splitting, and delivery attestations. A lot's `evidence_hash` is an opaque
  digest; the contract does not inspect the underlying receipt.
- The cooperative named by an escrow must authorize its pledge. The registry
  reads the escrow's cooperative and warehouse-operator addresses before
  accepting a pledge or booking, and fails closed if the escrow cannot be
  queried.
- A booking is attached to one escrow address, depot, season, and quantity.
  When an escrow opts into a registry, its `lock` checks the booking quantity,
  season, and total pledged lot quantity against the contracted terms. This
  check is optional for older escrows that have not configured a receipt
  registry.
- Terminal reservations are reclaimed by anyone through `release_terminal`.
  This avoids a re-entrant callback from escrow terminal transitions. Until
  cleanup is called, stale reservations remain unavailable; they cannot be
  reused accidentally.

## Threats and verdicts

| Threat | Verdict | Evidence or limitation |
|---|---|---|
| Two live escrows pledge more quantity than a lot contains | **Defended within this registry.** Every pledge increases one aggregate reservation only if it remains at or below the lot quantity. | `aggregate_pledges_never_exceed_lot_quantity_and_splits_only_use_free_stock`; randomized conservation in `tests/state_machine_model.rs`. |
| Split an already-pledged quantity into a second lot | **Defended.** A split may consume only unpledged stock and creates a new, unique lot ID. | `aggregate_pledges_never_exceed_lot_quantity_and_splits_only_use_free_stock`; `random_registry_operations_preserve_lot_and_booking_conservation`. |
| Book more capacity than the operator published | **Defended.** A booking increments the depot/season total only when the new total fits the published limit. | `capacity_rejects_overbooking_and_is_released_after_terminal_status`; randomized capacity invariant in `tests/state_machine_model.rs`. |
| Lock an opted-in escrow without enough booked space or pledged inventory | **Defended.** `lock` requires a same-season capacity booking and pledges covering the contracted quantity. | `configured_registry_requires_booking_before_lock_and_accepts_it_afterwards`; `booking_must_cover_the_contracted_quantity`. |
| Wrong party books capacity, pledges, or records delivery | **Defended for the on-chain parties named by the escrow.** The operator and cooperative are read from the escrow and compared with the signer. | `registry_operations_require_the_parties_named_by_the_escrow`. |
| Capacity stays reserved after settlement, cancellation, default, forfeiture, or split settlement | **Defended after cleanup.** Anyone can release all registry resources once the escrow reports a terminal status. Cleanup is explicit rather than an escrow callback. | `all_terminal_statuses_release_capacity_and_live_statuses_do_not`; `delivered_quantity_is_consumed_when_terminal_pledge_is_released`. |
| An escrow endpoint is missing, unreachable, or returns malformed status | **Defended by failing closed.** Booking, pledge, and release do not treat an unknown status as terminal or live authorization. | `missing_escrow_fails_closed_for_booking`; `EscrowUnreachable` handling in the registry. |
| Operator issues a fabricated lot or false delivery | **Not defended.** The contract authenticates the operator's assertion; it has no physical sensor or independent verifier. | Operator collusion and false evidence are outside this contract's enforcement boundary. |
| Operator and cooperative collude to lie about inventory, capacity, or delivery | **Not defended.** Soroban auth proves which keys approved a statement, not that the statement is true. | Operational controls are required; see mitigations below. |
| The same physical stock is pledged in this registry and a bank/e-WRS or another registry | **Not defended.** No cross-system lock or shared identity exists. | Cross-system double-pledges are outside the on-chain invariant. |
| Evidence is changed or hidden off-chain after its hash is recorded | **Not defended.** The registry stores a digest but cannot guarantee evidence retention, availability, or truthful capture. | The API/pilot must retain source documents and verify hashes when presenting them. |

## Residual-risk mitigations

For production pilots, require independently verifiable e-WRS cross-checks
before accepting an intake, retain original signed warehouse records, and use
inspector quorum or random inspection for high-value lots. Bonding and
reputation consequences can deter false attestations but are not enforced by
this contract. Indexers and API clients should alert on conflicting evidence
hashes, repeated operator capacity changes, and terminal bookings that have
not yet been cleaned up.
