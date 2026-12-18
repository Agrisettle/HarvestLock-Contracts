# Parametric cover — payouts, limits and what it does not protect

`contracts/cover` is an optional pool for one escrow that pays when a regional
index, such as cumulative rainfall, ends the season at or below an agreed
threshold (#435). This page states who is paid, how much, and when nothing is
paid. The contract source is the authority where the two disagree.

## Who is paid

| Money | Goes to | When |
| --- | --- | --- |
| `payout × buyer_share_bps / 10 000`, rounded down | the escrow's **current** buyer | `claim_cover` |
| the rest of `payout` | the cooperative | `claim_cover` |
| `coverage − payout`, plus the premium | the provider | `withdraw` |

`payout` is `coverage × payout_bps / 10 000`, rounded down, for the most severe
step the index reached. The buyer is read from the escrow at claim time, so a
position moved with `reassign_buyer`, `transfer_buyer` or the position token
takes its cover along.

The split exists because a crop failure costs both sides: the buyer loses the
advances it paid, and the cooperative loses the remainder it would have earned.
The parties choose the split; the contract has no default.

## Limits

- **One payout, at most `coverage`.** The provider deposits all of it before
  the escrow can lock, so a payout never depends on the provider's solvency.
- **Only a final index counts.** A reading taken before `season_end` is refused
  (`SeasonNotOver`), because every cumulative index is under its threshold
  early in the season.
- **Only a fresh index counts.** A reading older than `max_index_age_secs` is
  refused (`StaleIndex`). The claim can be retried once the oracle publishes
  again.
- **Claims end at `claim_deadline`,** inclusive. If the oracle publishes
  nothing usable by then, nothing is paid, and the provider can withdraw.
- **Cover cannot start once the season is over** (`SeasonOver`), when the index
  may already be known.
- **The premium is not refunded,** including when the deal is cancelled.
- **Cancelling the deal ends the cover.** Every other escrow status is covered,
  including `Forfeited`: a total crop failure is the case the cover is for.

## How it fits the escrow

1. The provider deploys the cover with fixed terms and calls `fund`.
2. The buyer and the cooperative both sign the escrow's `set_cover`, in `Draft`.
   The escrow does not read the terms, so each party checks them first with the
   cover's `terms` view.
3. `lock` activates the cover in the same transaction. The buyer's signature on
   `lock` then covers two transfers: the deposit to the escrow and the premium
   to the cover. If the cover refuses, the lock fails with `CoverNotActivated`.
4. After the season, anyone calls `claim_cover`.

The cover's money is never in the escrow. Every terminal path of the escrow pays
out its whole token balance, so a pool held there would be swept along with the
principal. For the same reason no escrow payout, deadline or status depends on
the cover.

## Index oracle

The oracle is any contract with
`index(region: Symbol, season: u32) -> Option<IndexReading { value: i128, timestamp: u64 }>`.
`timestamp` is when the value was measured. The cover trusts this contract
completely: a wrong reading at or below the threshold pays out, and there is no
appeal. No production oracle exists yet; the tests use a mock.

## What is not decided here

- **Basis risk.** The index can trigger when a farm did fine, or not trigger
  when it failed. The payout follows the index in both cases.
- **Who funds cover.** `provider` is an address, so a reinsurer, a donor-funded
  pool or a mutual can fill the role, and `premium` can be 0. The contract does
  not choose. [`drought-cover-funding.md`](./drought-cover-funding.md) (#436)
  recommends a capped donor-funded pool with a buyer-paid premium for the pilot,
  and lists what is open before this is used with real money.
