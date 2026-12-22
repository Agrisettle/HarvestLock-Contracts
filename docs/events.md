# Events reference

This document describes the events published by the `harvestlock-escrow` contract.
It is written for indexers and for anyone decoding `getEvents` by hand.

## Encoding conventions

Every Soroban contract event has:
- **topics** — an array of `ScVal`s, position-sensitive. Topic 0 is always
  the event name as an `ScVal::Symbol`.
- **data** — an `ScVal::Map`. Keys are Rust field names as `ScVal::Symbol`s.

## Events

### `status_changed`

Emitted on every real status transition. Topics: `from` (Status), `to` (Status).

```
topics: ["status_changed", <from: Status>, <to: Status>]
data: {}
```

### `tranche_claimed`

Emitted when a tranche is claimed. Topics: `tranche` (u32: 1 or 2).

```
topics: ["tranche_claimed", <tranche: u32>]
data: {}
```

### `tranche_reclaimed`

Emitted when a tranche is reclaimed. Topics: `tranche` (u32: 1 or 2).

```
topics: ["tranche_reclaimed", <tranche: u32>]
data: {}
```

### `remainder_funded`

Emitted when the remainder is funded.

```
topics: ["remainder_funded"]
data: {}
```

### `delivery_confirmed`

Emitted when delivery is confirmed. Topics: `grade_index` (u32).

```
topics: ["delivery_confirmed", <grade_index: u32>]
data: { delivered_quantity: u32, settlement_bps: u32 }
```

### `allocation_recorded`

Emitted when allocation is recorded.

```
topics: ["allocation_recorded"]
data: { member_count: u32, total_share_bps: u32, version: u32 }
```

### `buyer_reassigned`

Emitted when the buyer is reassigned.

```
topics: ["buyer_reassigned"]
data: {}
```
