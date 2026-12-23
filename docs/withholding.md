# Withholding-tax split on settlement payouts

PRD §16.1 ("Withholding tax on split payments"): automated per-farmer payment can create withholding obligations for the off-taker, and an off-taker's tax function can veto the whole integration. Making withholding a first-class payout leg removes that veto: the contract pays the tax share to the party the off-taker names, in the same transaction as everyone else, and emits a `TaxWithheld` event to reconcile against.

## Agreeing it

```
set_withholding(Some(Withholding { bps, recipient }))   // Draft only; buyer and cooperative both authorize
set_withholding(None)                                   // clears it
get_withholding() -> Option<Withholding>                // anyone
```

- `bps` is `1..=10_000` (`MAX_WITHHOLDING_BPS`); `recipient` may be any address except the escrow itself. Otherwise `InvalidWithholding`.
- It is part of the deal the two parties agree in `Draft`, like the other terms: after `lock` it is fixed (`InvalidState`).
- It is stored apart from `CommitmentTerms`, so `initialize` and every existing caller keep their shape. A commitment that never calls `set_withholding` settles exactly as before: no extra leg, no extra event.

## What it applies to

`settle` / `settle_with_options` only. The rate is applied to the settlement payment, the amount the cooperative side would receive, **before** anything is split off it:

```
withheld = floor(payment × bps / 10_000)      → recipient
rest     = payment − withheld                 → member pool (Rung 2/3), cooperative margin, receivable lender, cooperative
```

| Setup | What changes |
|---|---|
| Rung 1 (transparent) | The cooperative's lump sum is `payment − withheld`. |
| Rung 2 / 3 (member pool) | Members' part and the Rung 3 margin are computed on `payment − withheld`, so members and the cooperative each bear their share of the tax. |
| Receivable assignment | The lender is repaid out of the cooperative's leg **after** withholding. |
| Partial delivery | `payment` is what is actually owed for the delivered quantity; the buyer's refund is not taxed. |
| Yield strategy (#431) | The tax leg is queued like any other and, in a pool loss, bears loss last. |
| Advances, cancellations, dispute rulings | Not settlement payouts; nothing is withheld. |

Rounding: the withheld amount rounds **down**, so the payee side is never short by a stroop and the tax recipient never receives more than the agreed rate. The legs always sum to the payment.

## The event

`TaxWithheld { recipient (topic), bps, gross, withheld, members_part, cooperative_part }`, published only when something was withheld, with `withheld + members_part + cooperative_part == gross`. `cooperative_part` is the cooperative's own leg before a receivable lender is repaid from it.

## Example remittance

A deal settles for a payment of **700,003** units at `bps = 500` (5%), Rung 2 with three members of 3,333 bps (9,999 allocated):

| Leg | Amount | Where it goes |
|---|---:|---|
| Withheld, `floor(700,003 × 500 / 10,000)` | 35,000 | the agreed `recipient` |
| Net payment | 665,003 | |
| Member pool, `floor(665,003 × 9,999 / 10,000)` | 664,936 | held for members to claim |
| Cooperative (unallocated) | 67 | cooperative |
| **Total** | **700,003** | |

The off-taker remits 35,000 against the `TaxWithheld` event with `gross = 700,003`. These are the numbers `tests/withholding.rs` asserts.

## Not covered

- The contract does not know any tax law: the rate and recipient are what the parties agreed, and a statutory rate that varies by member needs off-chain handling.
- A single rate applies to the whole payment; it is not per member.
- Tax on advances is not withheld by this contract.
