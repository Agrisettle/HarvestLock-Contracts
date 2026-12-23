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
- optional FX collar (#421): `fx_floor` and `fx_cap`, in the oracle's raw
  price units, or at 14 decimals when a second source is set, since the rate
  is then normalised (#419). `resolve_fx_shortfall` clamps the quote into
  `[fx_floor, fx_cap]` before converting. See [FX collar](#fx-collar).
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

### 4. FX collar

See [FX collar](#fx-collar) below for the worked NGN/USDC example.

### 5. Source selection

The same commitment interface can select either feed shape:

```text
price_asset: Some("EUR")       -> lastprice(Other(EUR))
stellar_asset: Some(token)     -> lastprice(Stellar(token))
```

Exactly one selector is valid. Missing or ambiguous selectors return
`InvalidOracleConfig`.

Proved by `oracle_rate_accepts_legacy_fiat_and_dex_wire_configs` in
`contracts/escrow/src/test.rs`.

## FX collar

PRD §4.2 makes NGN the obligation and USDC the rail, and lists "buyer FX
exposure deters participation". A collar agreed at `initialize` caps both
sides' FX risk: the open-ended shortfall becomes a known worst case.

`OracleConfig` carries two optional bounds, `fx_floor` and `fx_cap`, in the
same units as the oracle's `price` (scaled by its `decimals()`, 14 for
Reflector's fiat feed). `resolve_fx_shortfall` converts at

```text
rate = min(max(raw_quote, fx_floor), fx_cap)
```

and `FxResolved` records both `raw_rate` (the quote) and `rate` (what the
conversion used). Either bound may be `None`. `initialize` and
`replace_oracle_config` refuse a non-positive bound or `fx_floor > fx_cap`
with `InvalidOracleConfig`; `fx_floor == fx_cap` is allowed and fixes the
rate outright.

### Worked example: ₦1,000,000 deal, collar ₦1,400–₦1,600 per USD

Rates are quoted as USD per NGN, so a *weaker* naira is a *lower* rate and
the NGN band flips: ₦1,600/USD is the floor and ₦1,400/USD the cap.

```text
denominated_amount = 10_000_000_000_000       (₦1,000,000, 7 decimals)
fx_floor = 10^14 / 1_600 = 62_500_000_000     (₦1,600/USD)
fx_cap   = 10^14 / 1_400 = 71_428_571_428     (₦1,400/USD)
```

| Naira at settlement | raw quote | rate used | deal value (USDC) | who is protected |
| --- | --- | --- | --- | --- |
| ₦1,500/USD (inside band) | 66_700_000_000 | 66_700_000_000 | 667.00 | nobody needs to be |
| ₦2,000/USD (weakens) | 50_000_000_000 | 62_500_000_000 (floor) | 625.00 instead of 500.00 | cooperative |
| ₦1,000/USD (strengthens) | 100_000_000_000 | 71_428_571_428 (cap) | 714.29 instead of 1,000.00 | buyer |

So with 1,000 USDC of the buyer's treasury committed, the buyer knows the
deal can never cost more than 714.29 USDC of value, and the cooperative knows
it will never receive less than 625 USDC — whatever the naira does.

Proved by `worked_example_ngn_weakens_past_the_collar`,
`worked_example_ngn_strengthens_past_the_collar`,
`a_rate_inside_the_collar_is_used_unchanged`, and the property test
`settlement_never_uses_a_rate_outside_the_collar` in
`contracts/escrow/tests/fx_collar.rs`.

## Depeg circuit breaker

PRD §16.3, "Stablecoin depeg or issuer failure": a depeg between lock-in and
settlement moves real loss onto whoever holds the escrowed asset. The breaker
pauses settlement while the settlement token is off its peg and applies a
loss-allocation rule agreed up front if the depeg lasts.

It is opt-in and agreed once, in `Draft`, by buyer + cooperative through
`configure_depeg_breaker(DepegConfig)`:

- the oracle feed quoting the settlement token (`price_asset` or
  `stellar_asset`, exactly one) and its `max_age_secs`;
- `peg_price` — e.g. `10^14` for $1.00 on a 14-decimal oracle;
- `depeg_threshold_bps` — the deviation that still counts as on-peg;
- `max_hold_secs` — the longest settlement may wait (at most 30 days).

The loss-allocation rule itself is agreed at lock-in in
`CommitmentTerms::depeg_loss_bearer` (#418): `Cooperative` (the default, the
party holding the escrowed token bears the depeg), `Buyer`, or
`Split(bps)` where the buyer bears `bps` of the difference (`0..=10_000`);
the cooperative bears the rest. `DepegConfig::buyer_loss_share_bps` is the
legacy #417 field, retained for ABI compatibility and ignored at settlement.

```text
settle (breaker agreed)
├─ peg hold open and now <= expires_at -> PegHoldActive
├─ no hold yet
│  ├─ fresh quote in band  -> settle at face value
│  ├─ fresh quote off-peg  -> DepegDetected  (call check_peg)
│  └─ feed unreadable      -> the oracle error (call check_peg)
└─ hold used (closed, or expired)
   ├─ fresh quote in band  -> settle at face value
   ├─ fresh quote off-peg  -> loss-allocation rule at that price
   │  ├─ buyer's share fits in escrow -> pay it out of the remainder
   │  └─ buyer's share exceeds escrow -> require the funded top-up window
   │     (DepegTopupUnfunded until fund_depeg_topup; expires to Defaulted)
   └─ feed unreadable      -> rule at the hold's last observed price
                              (face value if none was observed)

check_peg (permissionless, Delivered)
├─ no hold, off-peg or unreadable -> open hold until now + max_hold_secs
├─ hold open, fresh in-band quote -> close it (PegHoldRecovered)
├─ hold open, still off-peg       -> refresh observed_price; expiry fixed
├─ hold expired off-peg           -> open buyer top-up window if needed
└─ otherwise                      -> no change (one hold per commitment)
```

There is no admin key: every exit is a fresh in-band quote (oracle-driven) or
the hold running out (time-driven), and a commitment only ever gets one hold,
so a depeg — or a dead feed — delays settlement by at most `max_hold_secs`.
The hold sits beside the status rather than being a new `Status` variant, for
the reason `refresh_fx_quote_status` gives: it gates one step of settlement,
and the commitment stays `Delivered` throughout.

**Loss-allocation rule (#418).** The cooperative's face token payment `X`
is recomputed in the reference asset at `price`: `X` tokens are worth
`X * price / peg_price` on-peg, so `whole = X * peg_price / price` is the
token amount that would make the cooperative whole. The agreed
`DepegLossBearer` allocates the difference `whole - X`:

```text
whole      = X * peg_price / price
buyer_bps  = 10_000 for Buyer, 0 for Cooperative, bps for Split(bps)
adjusted   = X + (whole - X) * buyer_bps / 10_000
```

When `adjusted` fits inside the escrow remainder, `settle` pays it out of the
remainder and refunds the rest to the buyer. When `adjusted > remainder` (the
buyer's share exceeds what is escrowed), `check_peg` (or `fund_depeg_topup`
on demand) opens a `DepegTopUp` window for `amount = adjusted - remainder`
with `deadline = now + remainder_window_secs`, emitting
`DepegTopupRequired`. `settle` refuses with `DepegTopupUnfunded` until the
buyer calls `fund_depeg_topup` (buyer auth, deadline-inclusive, emitting
`DepegTopupFunded`); after the deadline, anyone may call
`expire_depeg_topup_window` to default the buyer and sweep escrow to the
cooperative. A fresh in-band quote (`check_peg`) clears an unfunded top-up
and settles at face value. `settle` emits `DepegLossAllocated` with the
payment before and after. A `SettleAsAttested` ruling goes through the same
check and the same rule.

**Worked examples.** Default deal: total `1,000,000`, advances `150,000 +
150,000` already claimed, remainder `700,000` funded, half delivery at
`settlement_bps = 5,000`, so the cooperative's face payment is `X = 200,000`
and the buyer's face refund is `500,000`.

| price | bearer | whole = `X * peg/price` | adjusted | cooperative receives | buyer refund |
| --- | --- | ---: | ---: | ---: | ---: |
| $0.95 (`95_000_000_000_000`) | `Cooperative` | 210,526 | 200,000 | 200,000 | 500,000 |
| $0.95 | `Buyer` | 210,526 | 210,526 | 210,526 | 489,474 |
| $0.95 | `Split(5_000)` | 210,526 | 205,263 | 205,263 | 494,737 |
| $1.05 (`105_000_000_000_000`) | `Buyer` | 190,476 | 190,476 | 190,476 | 509,524 |

Each row conserves the `700,000` remainder: cooperative payment + buyer
refund = `700,000`, and the contract ends at a zero balance.

**Top-up example.** Advances covering `9,000` bps leave a `100,000` remainder;
full delivery owes `X = 100,000`. At $0.95 with `Buyer`, `whole =
105,263`; `adjusted = 105,263`, so `amount = 5,263` exceeds the escrow
balance. `check_peg` after the hold expires records the window. `settle`
refuses with `DepegTopupUnfunded`; after the buyer funds `5,263`, escrow holds
`105,263`, and `settle` pays the cooperative `105,263` and refunds `0`.
Conservation: initial escrow `100,000` + buyer top-up `5,263` = cooperative
`105,263` + buyer refund `0`. If the deadline lapses unfunded,
`expire_depeg_topup_window` transitions to `Defaulted` and sweeps the
`100,000` to the cooperative.

Proved by `worked_example_*`, `buyer_topup_window_funds_the_reference_asset_difference`,
`fund_depeg_topup_opens_the_window_on_demand`,
`expired_depeg_topup_defaults_the_buyer_to_the_cooperative`,
`funding_exactly_at_the_topup_deadline_succeeds`,
`peg_recovery_clears_an_unfunded_topup_and_settles_at_face`, and the
conservation loop `depeg_settlement_conserves_the_remainder_for_every_bearer_and_price`
in `contracts/escrow/tests/depeg_loss_bearer.rs`. The #417 hold tests in
`contracts/escrow/tests/oracle_fault_injection.rs` remain covered as well.

## Fault matrix

The matrix below is generated from
`oracle_fault_matrix_covers_sources_staleness_and_exact_outcomes` in
`contracts/escrow/tests/oracle_fault_injection.rs`. The test also checks that
this table is present in this document.

Every axis drives a real contract path:

- **Divergence** (#419): every case has a second source, quoting the same price
  (aligned) or 10% more (divergent) against a 1% bound.
- **Collar** (#421): `active` configures a collar that caps the quote, and the
  test asserts the conversion used the capped rate.
- **Peg** (#417): `depeg` agrees a depeg breaker whose feed is off-peg, and the
  test asserts `resolve_fx_shortfall` is unaffected while `settle` refuses with
  `DepegDetected` (the breaker gates settlement, not FX resolution).

Peg and collar change neither the `resolve_fx_shortfall` error nor its event.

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
