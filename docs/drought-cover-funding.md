# Drought cover: who funds it, and how the premium is priced

Issue #436. This document picks the funding model for the parametric drought
cover of #435, which is built as `contracts/cover`
([`parametric-cover.md`](./parametric-cover.md)). It covers the
"Parametric insurance" item in Phase 4 of the
[PRD roadmap](https://github.com/Agrisettle/HarvestLock/blob/main/docs/PRD.md).

Figures marked *assumed* are planning inputs chosen here, not measurements.
Nothing in this document is an actuarial quote.

## Recommendation

**Pilot with a donor-funded pool that holds every dollar of cover up front,
with the buyer paying a premium equal to the expected loss.**

- The donor supplies **capital**: the full coverage of every covered deal is
  locked before the deal is.
- The buyer pays the **expected loss** (about 10 % of coverage under the
  assumptions below), so the pool keeps its size on average and the price of
  drought stays visible to the party that decides to buy.
- The pool is **capped, single-region-limited and time-boxed** to the pilot.
  It is a way to collect index data a reinsurer would price, not a permanent
  subsidy.

Move to a reinsurer when the exit test in [§7](#leaving-the-pilot-model) is
met. Do not use a mutual for drought at any stage.

## 1. The risk being covered

The PRD names two cases. After "total crop failure after advance" the **buyer
absorbs** the loss: the advance has been spent on inputs and there is no grain.
"Correlated regional failure" is the same event hitting every contract in a
region in one season.

Worked example, used throughout. The PRD's reference contract is about 100 t
of maize, roughly $19,000.

| Item | Value | Basis |
| --- | ---: | --- |
| Contract value | $19,000 | PRD |
| Advances paid before harvest (35 %) | $6,650 | *assumed* 15 % + 20 % |
| **Coverage** | **$6,650** | the advance at risk, nothing more |
| Chance the index triggers in a season | 10 % | *assumed*, one year in ten |
| Platform fee (1.5 %) | $285 | PRD |

Coverage stops at the advance on purpose. The undelivered grain is not yet
paid for, so insuring the full contract value would pay the buyer more for a
drought than for a delivery.

## 2. How a premium is priced

```text
pure premium  = trigger probability × average payout when triggered
gross premium = pure premium + cost of capital + running cost + uncertainty margin
```

| | Share of coverage | On $6,650 | Share of contract value |
| --- | ---: | ---: | ---: |
| Pure premium | 10 % | $665 | 3.5 % |
| Commercial premium (pure × 1.6, *assumed*) | 16 % | $1,064 | 5.6 % |

Two consequences:

1. The commercial premium is about **3.7 times the platform fee**. It cannot
   be folded into pricing unnoticed; a buyer has to want it.
2. The pure premium is only as good as the trigger probability. One region
   with 30 years of rainfall records has seen about three 1-in-10 droughts, so
   the true rate could easily be half or double the estimate. The uncertainty
   margin is real, and a pilot is partly a way to shrink it.

Deals should use a stepped payout, for example half the coverage at a moderate
deficit and all of it at a severe one. Steps lower the pure premium and soften
basis risk near the threshold.

## 3. Two questions, not one

"Who funds the pool?" hides two separate questions:

- **Who pays the expected loss**, year after year?
- **Who holds the capital** that is there in the bad year?

A premium answers only the first. Ten covered deals in one region bring in
about $6,650 of pure premium and, in a drought, owe $66,500 on the same day.
A pool without the other $60,000 is not cover. This is the test each model
below has to pass.

## 4. The four models

| | Buyer-paid premium alone | Reinsurer | Donor-funded pool | Mutual among cooperatives |
| --- | --- | --- | --- | --- |
| Pays the expected loss | Buyer | Buyer (or cooperative) | Donor, or buyer in the recommended form | Cooperatives |
| Holds the capital | **Nobody** | Reinsurer | Donor | Cooperatives |
| Survives a regional drought | No | Yes | Yes, up to the cap | **No** |
| Cost to the deal | Pure premium | Pure premium plus loading | Zero to pure premium | Contributions, in cash, before harvest |
| Works for a handful of deals | Yes | Unlikely: fixed pricing and legal cost per treaty | Yes | No |
| Main failure | Cannot pay | Never signed at pilot size | Runs out, or lasts forever | Everyone claims at once |

### 4.1 Buyer-paid premium

The right party pays: the buyer carries the loss today, so the buyer gains
most from removing it. But it supplies no capital. It works only combined with
one of the capital sources, which is how it is used in the recommendation.

### 4.2 Reinsurer

The long-term answer. A global book diversifies a Kaduna drought against
unrelated risks, which nobody local can do. It is wrong for the pilot because
a treaty has fixed costs (data review, modelling, legal work) that a
$66,500 exposure cannot carry, and because the index has no track record yet.
A licensed local insurer would normally have to stand in front of it (§6).

### 4.3 Donor-funded pool

Agricultural index insurance commonly starts with public money. Nigeria's own
scheme does: the [NAIC Act](https://placng.org/lawsofnigeria/laws/Nigerian%20Agricultural%20Insurance%20Corporation%20Act.pdf)
allows a premium subsidy of up to 50 %. A grant can be deployed in weeks, at
pilot size, and can accept a risk nobody can price yet.

Its weaknesses need rules:

- **It can subsidise the wrong party.** The cover mostly protects a commercial
  off-taker. That is why the buyer pays the pure premium, and why the donor
  should fix a minimum share of each payout for the cooperative.
- **It can hide the price.** Free cover teaches nobody what drought costs.
- **It ends.** The exit test in §7 is agreed at the start, not when the grant
  runs out.

### 4.4 Mutual among cooperatives

Mutuals work when members' losses are independent: most pay in, a few claim.
Drought is the opposite case. Ten cooperatives in one region all claim in the
same season, and nobody is left to pay.

Reserves do not rescue it at this size. Saving the $66,500 from a 15 %
contribution ($9,975 a year) takes seven seasons. The chance of seven seasons
in a row without a 1-in-10 drought is 0.9⁷ ≈ 48 %. It would also take cash
from farmers before harvest, the shortage HarvestLock exists to fix. A mutual
may suit local, independent losses such as theft or fire. It does not suit
this one.

## 5. Basis risk

The index measures rain over a region. The contract cares about one
cooperative's harvest. The gap has two sides:

| | Index triggers | Index does not trigger |
| --- | --- | --- |
| **Harvest fails** | Cover works | **Uncovered loss.** Premium paid, nothing received |
| **Harvest is fine** | **Windfall.** Pool pays although the grain is delivered | Nothing happens |

Illustration, *assuming* harvest failure and trigger are each 10 % likely and
the index catches 60 % of failures. Out of 100 covered seasons: 6 failures are
paid, **4 failures are not**, and 4 payouts go to deals that delivered.

This is not hypothetical:

- **Measured.** For Kenya's livestock index insurance,
  [Jensen, Barrett and Mude](https://barrett.dyson.cornell.edu/files/papers/Basis%20Risk%20R%20and%20R%202016_2_26.pdf)
  find that cover cut shared (covariate) risk from large losses by 63 % on
  average, yet policyholders kept about 69 % of their *total* large-loss risk.
  That is livestock, not maize, but it is a careful measurement of a mature
  product.
- **At national scale.** In 2016 Malawi's African Risk Capacity drought policy
  first paid nothing, because the model assumed a different maize variety from
  the one farmers had planted. It
  [paid $8 million](https://www.artemis.bm/news/african-risk-capacity-in-8m-parametric-insurance-payout-to-malawi/)
  only after the model was corrected; critics called it
  [too little, too late](https://reliefweb.int/report/malawi/wrong-model-resilience-how-g7-backed-drought-insurance-failed-malawi-and-what-we-must).
  An on-chain cover has no one to make that correction, so the crop assumption
  has to be right before `lock`.

Who bears basis risk depends on the model:

| Model | Failure without trigger | Trigger without failure |
| --- | --- | --- |
| Buyer-paid | Buyer paid for nothing; trust is lost | Drains a pool with no reserve |
| Reinsurer | Same for the buyer | Priced into the premium |
| Donor pool | Same for the buyer, at a lower premium | Donor money reaches deals that did not need it |
| Mutual | Members refuse to renew | Members pay each other for no loss |

Rules for the pilot:

1. **Say so in writing.** The onboarding disclosure the PRD already requires
   for crop failure must add: *the cover pays on rainfall, not on your
   harvest; it can pay nothing after a real failure.*
2. **No discretionary top-up.** A human who can override the index is an
   arbiter over the pool. An index miss is not a `flag_dispute` reason either.
3. **Keep payout and settlement apart.** A payout does not change what the
   escrow owes. A delivered crop is still paid for.
4. **Match the crop calendar.** Measure rain over the planting and flowering
   windows of the variety actually sown, at the smallest area with reliable
   data.
5. **Record both errors.** For every covered deal, log index value, trigger,
   and delivered quantity. This table is what a reinsurer will ask for.

## 6. Legal position (open)

Taking a premium against a contingent payout looks like insurance business,
which Nigeria regulates through NAICOM under the Insurance Industry Reform Act
2025. The Act requires
[prior approval for new insurance products](https://www.mondaq.com/nigeria/insurance-laws-and-products/1695476/nigerias-insurance-industry-reform-act-2025-a-deep-dive-into-reform-and-its-challenges).
We have **not** established whether a small donor-funded cover needs a licensed
insurer in front of it, and found no exemption for parametric cover. Get a
written answer from counsel before any real-money cover is sold. Testnet work
is not affected.

HarvestLock must not be the cover provider or hold the pool's keys, for the
same custody reasons as PRD §4.5.

## 7. Pilot terms

| Parameter | Value | Why |
| --- | --- | --- |
| Coverage per deal | Advances paid, at most $6,650 | §1 |
| Pool size | $66,500, i.e. ten deals | Pays **all** of them in one drought |
| Collateral | 100 % deposited before `lock` | No promise that a correlated loss can break |
| Deals per region | Five | A regional drought spends at most half the pool |
| Buyer premium | Pure premium, 10 % of coverage until the index is back-tested | Keeps the pool level on average |
| Cooperative's share of a payout | At least 25 %, set per deal | Replanting cash; a donor condition |
| Unused coverage | Returns to the pool at the end of the season | Reusable for next season |
| Reporting | §5 rule 5, published each season | Exit test |

The pool takes a loss in the long run only if the trigger is more frequent
than priced; its running costs are the donor's.

### Leaving the pilot model

Invite a reinsurer, through a licensed insurer, once **all** hold:

1. Two seasons of published index and delivery records.
2. Covered value above $500,000 a season (*assumed* minimum worth a treaty), in
   at least three regions with different rainfall.
3. Buyers renewing at the pure premium, and a tested appetite for the
   commercial one.

If the first two seasons show fewer than half of failures triggering, stop
selling the cover and fix the index. Cheaper funding does not repair it.

## 8. Fit with the contract (#435)

`contracts/cover` ([`parametric-cover.md`](./parametric-cover.md)) already
supports this model without changes:

- The **provider is only an address**, so moving from the donor pool to a
  reinsurer is a choice at deployment.
- The provider deposits the **full coverage**, and `lock` fails if it has not.
- `premium` is free to be the pure premium, and `buyer_share_bps` fixes the
  cooperative's share (at most 7 500 gives it the 25 % of §7).
- Stepped payouts (§2), stale-reading refusal and a claim deadline exist.
- There is no override key (§5 rule 2).

Two things stay outside it: the per-region limit, which the provider applies
when choosing deals to fund, and a production index oracle, which does not exist
yet.
