# Spike: Cross-Contract Reentrancy Review

**Issue Reference:** Closes #49, extended for #479  
**Scope:** `contracts/escrow/src/lib.rs`, `contracts/escrow/tests/reentrancy.rs`, and the Soroban host interaction model.

---

## 1. Executive Summary

This review covers every cross-contract invocation made by `HarvestLock-Contracts`
(`contracts/escrow/src/lib.rs`):

1. SEP-41 / Stellar Asset Contract token calls (`transfer`, `balance`, `decimals`).
2. Reflector SEP-40 oracle reads (`try_lastprice`, `try_decimals`).
3. The lending-pool adapter (`supply`, `withdraw`, `balance`) added by #429–#431.
4. The predecessor escrow read in `initialize_rollover` (`try_get_commitment_view`).

**Core findings:**

- **Host re-entry ban:** On `soroban-env-host` 29.0.1, a contract already on the
  call stack cannot be re-entered (`ContractReentryMode::Prohibited`). The host
  rejects the callback before the escrow frame runs. `tests/reentrancy.rs` pins
  this with a hostile mock token and a hostile mock lending pool: every callback
  is recorded as `CallbackKind::HostAbort`, and the outer call still succeeds.
- **Checks-Effects-Interactions (CEI):** Every value-moving entry point saves
  its status/flag effects before the external call. Where a write must happen
  after an external call (for example, measuring how much a pool actually
  returned), the write is listed in the table in §3 with its justification.
- **Pool calls are isolated:** Every pool call uses `try_invoke_contract`, so a
  failing or hostile pool cannot abort the escrow call. The escrow measures its
  own token balance before and after the call and never trusts a pool return
  value.
- **Transactional atomicity:** If any external invocation traps or returns an
  uncaught error, Soroban rolls back the whole invocation frame.

**Recommendation:** Keep the strict CEI ordering and the `try_invoke_contract`
boundary. No reentrancy mutex is required: the host ban is the load-bearing
defence, and the saved state is the second layer if a future host allows the
callback through.

---

## 2. Inventory of Cross-Contract Calls

### A. SEP-41 / Stellar Asset Contract (`soroban_sdk::token::Client`)

- `transfer(from, to, amount)` — moves deposit, remainder, shortfall, tranche,
  settlement, refund, fee, bond, bounty, yield, and pending-withdrawal amounts.
- `balance(address)` — reads the escrow balance for payout arithmetic and for
  measuring what a pool call actually moved.
- `decimals()` — reads the settlement token scale in `resolve_fx_shortfall`.

### B. Reflector SEP-40 Oracle (`ReflectorPulseClient`)

- `try_lastprice(asset)` and `try_decimals()` — read-only price and scale.
- Called from `read_oracle_rate`, `read_sep40_rate`, `lock` (price-index base),
  `confirm_delivery` (FX snapshot), `resolve_fx_shortfall`,
  `refresh_fx_quote_status`, and `adjust_for_price_index`.

### C. Lending-pool adapter (`env.try_invoke_contract`)

- `supply(from, amount)` — pulls the idle deposit from the escrow.
- `withdraw(from, to, amount)` — returns principal and yield.
- `balance(id)` — reports the pool's position value.

Called from `pool_supply`, `pool_withdraw`, and `pool_value`, which are reached
from `lock`, `claim_*` / `reclaim_*`, every terminal path through `disburse`,
and `retry_withdrawal`.

### D. Predecessor escrow (`EscrowContractClient`)

- `try_get_commitment_view()` in `initialize_rollover` — read-only check that
  the predecessor is `Settled` and has the same buyer and cooperative.

### E. Not yet in this source tree

The issue names receipts, the registry, a swap router, and the cooperative
account. Those integrations are still open issues in this repository
(#398/#399/#408 receipts and registry, #423 swap router, #459/#462 cooperative
account). They add no call site today. Before any of them merges, it must add:

1. a hostile mock in `tests/reentrancy.rs` that re-enters the calling escrow
   method from every external entry point, and
2. a row per call site in the table below, with any post-call write justified.

### C. Swap Router (`RouterConfig.router`) — new in #423
Calls made:
- `env.invoke_contract(&router, "swap", (from, to, amount_in, min_out))` via `try_invoke_contract`
- `token::Client::new(&env, &c.token).transfer(&me, &router, &amount_in)` (authorized pull)

Locations:
- `try_settle_swap` (invoked by `settle_with_options` when `payout_asset` is `Some`).

---

## 3. Checks-Effects-Interactions Table (per call site)

"Post-call write" means a storage write that happens after an external call.
Every such write has a recorded justification. Writes marked "in-memory" are
saved by the caller after the external call; the same justification applies.

| Call site | External call | Effects saved before the call | Post-call write | Justification / guard |
| --- | --- | --- | --- | --- |
| `initialize_rollover` | `previous_escrow.try_get_commitment_view()` | None (no state exists yet) | Initial commitment written after the read | Read-only view of a different contract; host ban blocks re-entry; predecessor status and parties are checked before any write. |
| `lock` | `read_sep40_rate` (oracle) | None yet | `PriceIndexBase` set after the read | Oracle call is read-only; the value is a snapshot; host ban; no funds move. |
| `lock` | `token.transfer` (deposit) | `Status::Locked` saved | None (events only) | CEI: status is committed before the transfer. |
| `lock` | `pool.supply` (via `pool_supply`) | `Status::Locked` saved | `YieldState.principal_supplied` updated and `save_yield` after the call | The supplied amount is measured from the escrow's own balance delta, so it can only be known after the call. `Status::Locked` is already saved; pool call is `try_invoke`; host ban blocks re-entry; a trap rolls back the whole call. |
| `fund_remainder` | `token.transfer` | `remainder_funded = true` saved | None (events only) | CEI. |
| `confirm_delivery` | `read_oracle_rate` (oracle) | None yet | `fx_recorded_price` / `fx_recorded_timestamp` set after the read | Oracle call is read-only; the snapshot is informational; host ban; no transfer occurs in this function. |
| `confirm_delivery` | `token.balance` | None yet | `Status::Delivered` and floor-topup fields saved after the read | Balance read is read-only; all writes happen before any transfer (there is no transfer here). |
| `fund_floor_topup` | `token.transfer` | `floor_topup_funded = true` saved | None (events only) | CEI. |
| `resolve_fx_shortfall` | `read_oracle_rate`, `try_decimals`, `token.decimals`, `token.balance` | None yet | `fx_adjusted_total`, `fx_resolved`, `fx_quote_stale`, `fx_shortfall_amount`, deadline/funded fields saved after the reads | All external calls are read-only; no funds move; the computed result is persisted once; host ban blocks re-entry. |
| `refresh_fx_quote_status` | `read_oracle_rate` (oracle) | None yet | `fx_quote_stale` saved after the read | Read-only oracle call; the flag is informational and gates nothing; host ban. |
| `fund_fx_shortfall` | `token.transfer` | `fx_shortfall_funded = true` saved | None (events only) | CEI. |
| `arbiter_rule` | `token.balance` | None yet | Dispute/status fields saved after the read | Balance read is read-only; all transfers happen after the save. |
| `arbiter_rule` | `token.transfer` (coop/buyer payout) | Dispute/status fields saved | None (events only) | CEI. |
| `fund_arbiter_fee` | `token.transfer` | Arbitration state saved | None (events only) | CEI. |
| `accept_arbitration` | `token.transfer` (bond) | Commitment and arbitration state saved | None (events only) | CEI. |
| `forfeit_arbiter_bond` | `token.transfer` (fee/bond refunds) | Arbitration state reset and saved | None (events only) | CEI. |
| `refund_arbitration_on_early_exit` | `token.transfer` (fee/bond refunds) | Caller saved the terminal state before calling this helper | None | Helper only moves funds; no state write after the transfers. |
| `execute_split_settlement` | `token.balance` (via `escrow_principal`) | None yet | Dispute/status/arbitration state saved after the read | Balance read is read-only; all transfers happen after the save. |
| `execute_split_settlement` | `token.transfer` (arbiter, then `disburse`) | Terminal state saved | None (events only) | CEI. |
| `disburse` (no yield) | `token.transfer` per leg | Caller saved terminal status before calling | None (events only) | CEI. |
| `disburse` (with yield) | `pool.balance`, `pool.withdraw`, `token.transfer` | Caller saved terminal status before calling | `YieldState` fields updated and `save_yield` at the end | Status is already terminal and saved. Pool calls are `try_invoke`; amounts are measured from the escrow's own balance; pending/yield accounting is derived from what actually moved. Host ban blocks re-entry; a trap rolls back the whole call. |
| `pay_tranche` (no yield) | `token.transfer` | Caller saved `claimed` / `expired` flag | None | CEI. |
| `pay_tranche` (with yield) | `pool.withdraw`, `token.transfer` | Caller saved `claimed` / `expired` flag | Unpaid remainder pushed to `ys.pending` and `save_yield` after the transfer | The unpaid amount is known only after measuring the pool and the transfer. The tranche flag is already saved; pool call is `try_invoke`; host ban blocks re-entry; a trap rolls back the whole call. |
| `pay_pending` | `token.transfer` per pending entry | Caller saved status/flags before calling | `ys.pending` replaced with the unpaid remainder (in-memory; saved by caller) | The remainder is derived from what was actually paid. Caller saves yield state after; host ban blocks re-entry. |
| `distribute_yield` | `token.transfer` per recipient | Caller saved terminal status before calling | `ys.yield_held` / `ys.yield_distributed` updated (in-memory; saved by caller) | Runs only when no pending payout remains; totals are derived from actual transfers; host ban blocks re-entry. |
| `retry_withdrawal` | `pool.balance`, `pool.withdraw`, `token.transfer` | None (permissionless; pays only recorded owed amounts) | `YieldState` saved after the calls | No status change; only recorded `PendingWithdrawal` entries are paid. Pool calls are `try_invoke`; amounts are measured; host ban blocks re-entry; a trap rolls back the whole call. |
| `claim_tranche_inner` | `token.balance` (floor top-up check) | None yet | `claimed` flag and floor-topup fields saved after the read | Balance read is read-only; the transfer happens after the save. |
| `reclaim_tranche` | `token.balance` (floor top-up check) | None yet | `expired` flag and floor-topup fields saved after the read | Balance read is read-only; the transfer happens after the save. |
| `sweep_with_optional_bounty` | `token.transfer` (bounty), then `disburse` | Caller saved terminal status before calling | None (events only) | CEI: terminal status is committed before the bounty and beneficiary transfers. |
| `pool_supply` | `token.balance`, `pool.supply`, `token.balance` | None (helper) | Returns measured amount; caller updates `YieldState` | Before/after balance measurement is the only way to know what the pool pulled. Authorization is scoped to one `token.transfer`; pool call is `try_invoke`; host ban blocks re-entry. |
| `pool_withdraw` | `token.balance`, `pool.withdraw`, `token.balance` | None (helper) | Updates `YieldState` in memory; caller saves | Before/after balance measurement is the only way to know what the pool returned. Pool call is `try_invoke`; host ban blocks re-entry. |
| `pool_value` | `pool.balance` | None (helper) | None | Read-only; `try_invoke`; host ban. |
| `liquid_principal`, `escrow_principal` | `token.balance` | None (helpers) | None | Read-only. |
| `adjust_for_price_index` | `read_sep40_rate` (oracle) | None (helper) | None | Read-only. |
| `read_oracle_rate`, `read_sep40_rate` | `try_lastprice`, `try_decimals` | None (helpers) | None | Read-only; `try_*` converts failures to contract errors. |

---

## 4. Test Coverage (`contracts/escrow/tests/reentrancy.rs`)

| External dependency | Hostile mock | Re-entry tests |
| --- | --- | --- |
| SEP-41 token | `mock_token::MockToken` — `transfer` calls a configured escrow method | `lock`, `claim_advance_1`, `claim_advance_2`, `reclaim_advance_1`, `reclaim_advance_2`, `fund_remainder`, `expire_remainder_window`, `reclaim_on_nondelivery`, `expire_delivery_window`, `settle` (both payouts), `cancel`, `fund_fx_shortfall`, `expire_fx_shortfall_window` |
| Lending pool | `mock_pool::MockPool` — `supply`, `withdraw`, and `balance` each call a configured escrow method | `lock`, `claim_advance_2`, `claim_all_open_tranches`, `settle`, `cancel`, `expire_remainder_window`, `reclaim_on_nondelivery`, `retry_withdrawal` |
| Reflector oracle | Read-only `mock_oracle` in the shared harness | Oracle calls are read-only; covered by the oracle fault-injection suite. |
| Predecessor escrow | Read-only `try_get_commitment_view` | Read-only; no state exists before the call. |

Each test asserts that the callback was attempted, that the host rejected it
(`CallbackKind::HostAbort`), and that the outer call left the documented status,
flags, and balances intact. `reentry_is_stopped_by_the_host_ban_not_the_status_guard`
pins which layer is load-bearing on this host.

---

## 5. Findings & Recommendations

1. **CEI is maintained at every transfer site.** Status and claim/expiry flags
   are saved before any token transfer.
2. **Post-call writes are limited to measured accounting.** The only writes
   after an external call are the yield/pending accounting fields in
   `pool_supply`, `pool_withdraw`, `pay_tranche`, `pay_pending`,
   `distribute_yield`, `disburse`, and `retry_withdrawal`, plus the read-only
   oracle snapshots in `lock`, `confirm_delivery`, `resolve_fx_shortfall`, and
   `refresh_fx_quote_status`. Each is justified in §3.
3. **No explicit mutex is needed.** The host re-entry ban is the primary
   defence; saved state is the second layer; Soroban rollback is the third.
4. **Future integrations must extend this file and the test suite.** Receipts,
   registry, swap router, and cooperative account are not in this source tree
   yet; their PRs must add a hostile mock and a table row per call site before
   merge.
