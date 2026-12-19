# The yield strategy against a real Blend pool

Issue #438. The yield code (#429–#431) was tested only against a mock. This
page records one full deal against the live Blend V2 pool on testnet, how to
repeat it, and what a real pool does that the mock does not.

**Result: the escrow and Blend agree.** A deal supplied its idle deposit at
`lock`, withdrew it on time for tranche 2, settled, and paid the buyer the
yield. Escrow and adapter both ended at zero, with nothing pending and no loss.

## Repeat it

```bash
(cd scripts && npm ci)
./scripts/blend-e2e.sh              # about 10 minutes, testnet only
```

It needs `stellar`, `jq` and `node` on PATH. It creates and funds its own
testnet identities, deploys both contracts, drives the deal, and fails if any
status, balance or accounting check fails. A run uses about 4,000 of the buyer's
10,000 test XLM, so later runs need a fresh `STELLAR_CONFIG_HOME` or a smaller
`--total`. Testnet is reset about every quarter; after a reset pass the new
addresses with `--pool` and `--asset`.

## The recorded run

[`transcripts/blend-testnet-20261218T101243Z.json`](../transcripts/blend-testnet-20261218T101243Z.json),
18 December 2026. It holds every transaction hash and, after each step, the
balances, the yield state and the pool's rates.

| | |
| --- | --- |
| Blend pool (TestnetV2) | `CCEBVDYM32YNYCVNRXQKDFFPISJJCV557CDZEIRBEE4NCV4KHPQ44HGF` |
| Asset | native XLM, `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC` |
| Adapter | `CBJQH3TIFSNBM264Y27YLLJ7LRD2ZGGMOCBVC2AVYC2WDFDI4CPW3B4U` |
| Escrow | `CDGR2V4MIYVH7B7VGVXUN6JNKZDT4WNUFO5LBW2MYI56FKETMUZDPQQJ` |
| Deal | 8,000 XLM; advances 15 % + 35 %; yield and loss to the buyer |

| Measured | Stroops |
| --- | ---: |
| Supplied at `lock` (tranche 2) | 28,000,000,000 |
| Position when tranche 2 was released, 378 s later | 28,000,904,569 |
| Left earning after tranche 2 was paid (principal fully returned) | 949,237 |
| **Yield paid to the buyer at `settle`** | **949,245** |
| Left in escrow, adapter position, pending, loss | 0, 0, 0, 0 |

The pool's `b_rate` rose from 3.375370948760 to 3.375517695077 underlying per
bToken over the 532 seconds from `lock` to `settle`.

**Do not read the rate as a forecast.** The growth is about 250 % a year,
because borrowers had taken 98 % of this testnet reserve. It proves the
accounting, not the economics.

## How the pieces fit

The escrow calls `supply`, `withdraw` and `balance` on
[`contracts/blend-adapter`](../contracts/blend-adapter/src/lib.rs), which calls
Blend's `submit`, `get_positions` and `get_reserve`.

- Two authorisations are needed, one per hop. The escrow authorises
  `token.transfer(escrow, adapter, amount)`, and the adapter authorises
  `token.transfer(adapter, blend, amount)`. Both worked live without changing the
  escrow.
- The adapter uses Blend's plain supply, not collateral, and never borrows, so
  the position cannot be liquidated.
- One adapter can serve many escrows. It records each depositor's bTokens.
- It has no admin, fee or upgrade path.

## What differs from the mock

| | Mock in `yield_and_receivables.rs` | Real Blend pool | Handling |
| --- | --- | --- | --- |
| **Interest** | Added by a test hook | Accrues every ledger, so any balance read is out of date by the next one | `balance` reads the rate at call time. The position was already above the principal in the first read after `lock` |
| **Rounding** | None | bTokens round down on supply and up on withdrawal. A new position is worth up to a few stroops **less** than was paid in | Seen only if funds come back before the first interest. The missing unit is queued as a `PendingWithdrawal`, then paid. Covered by `rounding_dust_is_queued_and_paid_once_interest_accrues` |
| **Smallest amount** | Any | Less than one bToken (about 3.4 stroops here) mints nothing | The adapter refuses it with `AmountTooSmall`, and the escrow keeps the funds liquid |
| **Short liquidity** | Pays what it has | **Refuses the whole withdrawal** if it would take utilisation to 100 % | The adapter asks for at most what is free, so the escrow gets a partial payment and queues the rest (#431) |
| **Refused supply** | One "frozen" switch | Pool status, disabled reserve, or supply cap | Any refusal leaves the deposit in the escrow; `lock` still succeeds |
| **Loss** | A test hook cuts the position | `b_rate` falls if the pool socialises bad debt | Same path in the escrow (`realize_pool_loss`). **Not exercised live** |
| **Emissions** | None | Suppliers may earn BLND on top of interest | **Not claimed.** The adapter has no claim function, so any BLND is forfeited |
| **Cost** | One contract | Several more contract calls and ledger entries per pool call | Fees are in the transcript's transactions. No limit was reached |

The refusal, rounding and liquidity rows are tested in
`contracts/blend-adapter/tests/adapter.rs`, against a stand-in that copies
Blend's rounding and its utilisation check. The live run covered supply,
interest, just-in-time withdrawal and the final unwind. It did not cover a
liquidity shortage or a loss, which cannot be caused on a shared pool.

## The escrow build is too large to upload

The network limit on a contract is 131,072 bytes. The escrow's release WASM is
219,620 bytes, and it was over the limit before this change too. About half of
the file is doc-comment text stored in its interface section.

[`scripts/strip-spec-docs.mjs`](../scripts/strip-spec-docs.mjs) writes a copy
without that text: 110,976 bytes, with every other section, code included,
identical byte for byte. The run used that copy, so its WASM hash does not match
a normal build. This unblocks testnet. It does not replace trimming the comments
in the source before a real deployment.

## Before mainnet

- Decide who deploys the adapter and for which pool. A commitment trusts the
  address in its `YieldConfig` and can never change it.
- Decide whether unclaimed BLND matters.
- Have the adapter audited. It holds the deposits of every escrow that uses it.
- Adapter records are extended to about 120 days whenever they are used. One left
  untouched for longer is archived and must be restored before a withdrawal.
