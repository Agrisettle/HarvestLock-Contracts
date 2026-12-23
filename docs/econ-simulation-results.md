# Advance/window calibration — Monte Carlo results (issue #477)

This is the results doc PRD open question 03 asks for: a quantitative,
reproducible answer to

> "Deposit percentage and advance cap that helps meaningfully without
> overexposing the buyer, priced against idle-capital cost at Nigerian rates."

instead of a guessed default. The model and how to run it are in
[`tools/econ-sim/`](../tools/econ-sim/README.md); this doc records the run,
the numbers, and the recommendation.

## How these numbers were produced

```bash
python3 tools/econ-sim/simulate.py --seed 42 --trials 50000 --markdown
```

Reproducible bit-for-bit from `--seed 42`. All figures are **fractions of the
deal's `total_amount` (T)**, signed per party; `CVaR5` is the mean of the worst
5% of trials (tail loss, more negative is worse).

## Grid: expected value and tail loss

| advance bps | window (d) | buyer EV | buyer CVaR5 | coop EV | coop CVaR5 | Settled% |
|---:|---:|---:|---:|---:|---:|---:|
| 2000 | 3 | +0.0170 | -0.2476 | +0.7596 | +0.0000 | 85.1 |
| 2000 | 7 | +0.0162 | -0.2473 | +0.7599 | +0.0000 | 85.0 |
| 2000 | 14 | +0.0159 | -0.2483 | +0.7640 | +0.0000 | 85.3 |
| 2000 | 30 | +0.0130 | -0.2507 | +0.7660 | +0.0000 | 85.4 |
| 3000 | 3 | +0.0118 | -0.3111 | +0.7649 | +0.0000 | 85.1 |
| 3000 | 7 | +0.0117 | -0.3115 | +0.7694 | +0.0000 | 85.5 |
| 3000 | 14 | +0.0083 | -0.3140 | +0.7680 | +0.0000 | 85.2 |
| 3000 | 30 | +0.0049 | -0.3163 | +0.7722 | +0.0000 | 85.2  **←** |
| 3500 | 3 | +0.0088 | -0.3557 | +0.7665 | +0.0000 | 84.9 |
| 3500 | 7 | +0.0084 | -0.3565 | +0.7698 | +0.0000 | 85.1 |
| 3500 | 14 | +0.0064 | -0.3578 | +0.7747 | +0.0000 | 85.5 |
| 3500 | 30 | +0.0018 | -0.3619 | +0.7752 | +0.0000 | 85.3 |
| 4000 | 3 | +0.0057 | -0.4039 | +0.7705 | +0.0000 | 85.1 |
| 4000 | 7 | +0.0034 | -0.4040 | +0.7725 | +0.0000 | 85.1 |
| 4000 | 14 | +0.0015 | -0.4062 | +0.7756 | +0.0000 | 85.2 |
| 4000 | 30 | -0.0030 | -0.4106 | +0.7793 | +0.0000 | 85.2 |
| 5000 | 3 | +0.0007 | -0.5016 | +0.7792 | +0.0000 | 85.3 |
| 5000 | 7 | -0.0006 | -0.5027 | +0.7792 | +0.0000 | 85.4 |
| 5000 | 14 | -0.0042 | -0.5053 | +0.7843 | +0.0000 | 85.6 |
| 5000 | 30 | -0.0102 | -0.5107 | +0.7887 | +0.0000 | 85.5 |

## Recommendation

**Advance cap 3000 bps (30% of total), 30-day window** — buyer CVaR5 −0.3163,
cooperative EV +0.7722 — under a buyer 5%-tail floor of −0.35.

Reading the grid:

- **Buyer tail loss scales almost one-for-one with the advance cap** (−0.25 at
  2000 bps → −0.51 at 5000 bps). The deposit is what the buyer loses on a
  default/forfeit, so the cap *is* the buyer's downside — this is the
  "overexposing the buyer" axis, made concrete.
- **The cooperative's EV rises only marginally with the cap** (+0.76 → +0.79):
  past a point, a bigger advance buys little extra financing benefit while
  piling risk onto the buyer. That flatness is the argument against a high cap.
- **3000 bps is the knee**: it gives the cooperative essentially all of the
  financing benefit while keeping the buyer's tail meaningfully below the
  high-advance cells. It sits just under the existing 3500-bps baseline
  (`advance1 1500 + advance2 2000`), i.e. the model supports trimming the
  default advance slightly rather than raising it.
- **Window length barely moves EV** and only mildly worsens the buyer's tail
  (more idle-capital cost, marginally more default exposure), so it should be
  chosen for operational reasons (how long parties realistically need), not
  economic ones. 7–30 days are all economically near-equivalent here.

## Assumptions (calibration inputs, not measured facts) — must be sourced

The deal shape is anchored to [`docs/terminal-outcomes.md`](./terminal-outcomes.md)
and [`docs/fees-by-party.md`](./fees-by-party.md). The macro/behavioural inputs
below are the model's defaults (`tools/econ-sim/simulate.py`, `Assumptions`) and
are **illustrative starting points to be sourced before they drive a production
default**:

| input | default | note |
|---|---|---|
| idle-capital rate (annual) | 0.25 | **the key "Nigerian rates" input — recalibrate against a cited CBN/market figure** via `--idle-rate` |
| season length | 120 days | app-level delivery-window default |
| FX drift / vol (per season) | 0.08 / 0.12 | NGN depreciation path for oracle-denominated deals |
| FX-denominated fraction | 0.5 | share of deals that carry FX shortfall risk |
| buyer-default base rate | 0.06 | remainder unfunded → `Defaulted` |
| cooperative non-delivery base | 0.08 | delivery window lapses → `Forfeited` |
| yield mean / vol | 1.0 / 0.18 | fraction of contracted quantity |
| buyer goods margin | 0.10 | value of delivered goods over contract price |

Because every input is a CLI flag or a documented constant and the run is
seeded, each number above can be reproduced and re-sourced independently. This
doc is intended to be linked from the PRD open-question-03 discussion as the
calibration of record; update it by re-running the command at the top after any
assumption is sourced.
