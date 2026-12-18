# FX decision tree

This document is the single walkthrough for an oracle-configured deal. It
shows the branch taken by `oracle_rate`, `resolve_fx_shortfall`,
`fund_fx_shortfall`, `expire_fx_shortfall_window`, and `settle`, with the
worked numbers and test that prove each implemented branch.

The contract's public interface is in
[`0002-interface-spec.md`](./0002-interface-spec.md). The lifecycle narrative
in [`0003-lifecycle-narrative.md`](./0003-lifecycle-narrative.md) gives the
state-machine context.

## Inputs

An oracle-configured commitment has:

- `oracle_config.oracle_contract`: the Reflector contract.
- exactly one asset selector:
  - `price_asset: Some(Symbol)` -> `ReflectorAsset::Other(symbol)`;
  - `stellar_asset: Some(Address)` -> `ReflectorAsset::Stellar(address)`.
- `max_age_secs`: the maximum quote age.
- `denominated_amount`: the deal's true value in the selected currency,
  in the 7-decimal convention.
- `total_amount`: the settlement token amount originally escrowed.

`oracle_rate` is a pure read. `resolve_fx_shortfall` is a one-time state
transition, and `settle` is blocked until it has run and any shortfall is
funded.

## Decision tree

```text
oracle_config configured?
├─ No
│  ├─ oracle_rate / resolve_fx_shortfall -> OracleNotConfigured
│  └─ settle -> use total_amount, no FX gate
└─ Yes
   ├─ read Reflector lastprice
   │  ├─ no quote -> OraclePriceUnavailable
   │  ├─ timestamp > ledger -> OracleTimestampInFuture
   │  ├─ price <= 0 -> OraclePriceInvalid
   │  ├─ quote age > max_age_secs -> OracleStale
   │  ├─ contract missing / call fails -> OracleUnavailable
   │  └─ fresh quote -> rate
   └─ resolve_fx_shortfall
      ├─ wrong status / unresolved tranche -> InvalidState / TrancheUnresolved
      ├─ already resolved -> FxAlreadyResolved
      └─ fresh quote
         ├─ read decimals
         │  ├─ call fails -> OracleUnavailable
         │  ├─ conversion overflow -> OracleConversionOutOfRange
         │  └─ success -> convert denominated_amount to settlement units
         └─ compare converted obligation with escrowed balance
            ├─ shortfall == 0
            │  └─ fx_resolved = true, fx_shortfall_funded = true
            └─ shortfall > 0
               ├─ set deadline
               ├─ fund_fx_shortfall -> pay buyer top-up, unblock settle
               └─ deadline passes -> expire_fx_shortfall_window -> Defaulted
```

The source selector is per commitment. `price_asset` selects the fiat/CEX
feed and `stellar_asset` selects the DEX feed. The source and asset are
checked together; exactly one selector is accepted.

The `read Reflector lastprice` step has two opt-in variants:

- **Second source (#419).** With `secondary_oracle` set, the step runs for each
  source. Both usable and within `max_divergence_bps`: their midpoint. Both
  usable but further apart: `OraclePricesDiverged`. One unusable: the other's
  rate. Neither usable: `OracleStale` if either is stale, otherwise the
  primary's error. The rate is normalised to 14 decimals, so `read decimals`
  is not repeated.
- **Time-weighted rate (#420).** With `twap_records` and `twap_window_secs` set,
  each source's rate is an average over `prices` instead of `lastprice`. Too
  little history in the window is `OracleHistoryTooThin`.

Both are proved in `contracts/escrow/tests/oracle_median_twap.rs`, and specified
in [`0002-interface-spec.md`](./0002-interface-spec.md#2-get_oracle_config).

## Worked examples

### 1. Fresh quote, no shortfall

Take a 1,000,000 NGN obligation, a fresh quote of
`price = 66_700_000_000` at `decimals = 14`, and an escrow balance that already
covers the converted value:

```text
ngn_owed = 10_000_000_000_000
fx_adjusted_total =
  10_000_000_000_000 * 66_700_000_000 / 10^14
  = 6_670_000_000
```

`6_670_000_000` is 667 USDC at 7 decimals. If the escrow has 667 USDC, the
shortfall is zero, `fx_shortfall_funded` becomes true, and `settle` can
proceed immediately.

Proved by
`resolve_fx_shortfall_finds_nothing_owed_when_already_covered` and
`settle_proceeds_immediately_when_fx_resolution_found_no_shortfall` in
`contracts/escrow/src/test.rs`.

### 2. Fresh quote, buyer top-up

With the same quote but only 500 USDC (`5_000_000_000`) escrowed:

```text
fx_adjusted_total = 6_670_000_000
escrowed =          5_000_000_000
shortfall =         1_670_000_000
```

The buyer must fund `1_670_000_000` before the FX deadline. A successful
top-up sets `fx_shortfall_funded`, then `settle` pays the cooperative the
converted obligation and refunds the rest to the buyer.

Proved by
`resolve_fx_shortfall_computes_a_real_shortfall_when_the_currency_strengthened`,
`fund_fx_shortfall_pays_in_the_shortfall_and_unblocks_settle`, and
`settle_blocked_while_fx_shortfall_unfunded` in
`contracts/escrow/src/test.rs`.

### 3. Stale quote

At `max_age_secs = 3_600`, a quote exactly 3,600 seconds old is accepted.
A quote 3,601 seconds old is rejected:

```text
age == max_age_secs -> rate accepted
age >  max_age_secs -> OracleStale
```

`resolve_fx_shortfall` writes no state and `settle` remains blocked.

Proved by `quote_exactly_at_the_staleness_bound_is_accepted_not_rejected`,
`stale_quote_degrades_to_oracle_stale_on_both_read_paths`, and
`oracle_with_no_quote_on_record_degrades_to_price_unavailable` in
`contracts/escrow/tests/oracle_fault_injection.rs`.

### 4. Source selection

The same commitment interface can select either feed shape:

```text
price_asset: Some("EUR")       -> lastprice(Other(EUR))
stellar_asset: Some(token)     -> lastprice(Stellar(token))
```

Exactly one selector is valid. Missing or ambiguous selectors return
`InvalidOracleConfig`.

Proved by `oracle_rate_accepts_legacy_fiat_and_dex_wire_configs` in
`contracts/escrow/src/test.rs`.

## Fault matrix

The matrix below is generated from
`oracle_fault_matrix_covers_sources_staleness_and_exact_outcomes` in
`contracts/escrow/tests/oracle_fault_injection.rs`. The test also checks that
this table is present in this document.

Every case runs with a second source configured (#419) and quoting the same
price (aligned) or 10% more (divergent) against a 1% bound. Peg and collar are
retained as future fault axes; until those APIs exist, those columns are pinned
as no-ops and do not change the status, error, or event.

| source | staleness | divergence | peg | collar | status | error | event |
| --- | --- | --- | --- | --- | --- | --- | --- |
| fiat | fresh | aligned | healthy | none | Delivered | — | fx_resolved |
| fiat | fresh | aligned | healthy | active | Delivered | — | fx_resolved |
| fiat | fresh | aligned | depeg | none | Delivered | — | fx_resolved |
| fiat | fresh | aligned | depeg | active | Delivered | — | fx_resolved |
| fiat | fresh | divergent | healthy | none | Delivered | OraclePricesDiverged | — |
| fiat | fresh | divergent | healthy | active | Delivered | OraclePricesDiverged | — |
| fiat | fresh | divergent | depeg | none | Delivered | OraclePricesDiverged | — |
| fiat | fresh | divergent | depeg | active | Delivered | OraclePricesDiverged | — |
| fiat | stale | aligned | healthy | none | Delivered | OracleStale | — |
| fiat | stale | aligned | healthy | active | Delivered | OracleStale | — |
| fiat | stale | aligned | depeg | none | Delivered | OracleStale | — |
| fiat | stale | aligned | depeg | active | Delivered | OracleStale | — |
| fiat | stale | divergent | healthy | none | Delivered | OracleStale | — |
| fiat | stale | divergent | healthy | active | Delivered | OracleStale | — |
| fiat | stale | divergent | depeg | none | Delivered | OracleStale | — |
| fiat | stale | divergent | depeg | active | Delivered | OracleStale | — |
| dex | fresh | aligned | healthy | none | Delivered | — | fx_resolved |
| dex | fresh | aligned | healthy | active | Delivered | — | fx_resolved |
| dex | fresh | aligned | depeg | none | Delivered | — | fx_resolved |
| dex | fresh | aligned | depeg | active | Delivered | — | fx_resolved |
| dex | fresh | divergent | healthy | none | Delivered | OraclePricesDiverged | — |
| dex | fresh | divergent | healthy | active | Delivered | OraclePricesDiverged | — |
| dex | fresh | divergent | depeg | none | Delivered | OraclePricesDiverged | — |
| dex | fresh | divergent | depeg | active | Delivered | OraclePricesDiverged | — |
| dex | stale | aligned | healthy | none | Delivered | OracleStale | — |
| dex | stale | aligned | healthy | active | Delivered | OracleStale | — |
| dex | stale | aligned | depeg | none | Delivered | OracleStale | — |
| dex | stale | aligned | depeg | active | Delivered | OracleStale | — |
| dex | stale | divergent | healthy | none | Delivered | OracleStale | — |
| dex | stale | divergent | healthy | active | Delivered | OracleStale | — |
| dex | stale | divergent | depeg | none | Delivered | OracleStale | — |
| dex | stale | divergent | depeg | active | Delivered | OracleStale | — |

## Planned branches

Depeg and collar behavior is not implemented by the current contract.
They are intentionally not described as live guarantees. When they are added,
the matrix above must change each future axis from "no-op" to an exact
status/error/event and the corresponding test must exercise the real
contract path.
