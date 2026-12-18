# econ-sim — advance/window calibration (issue #477)

A Monte Carlo economic simulation that calibrates the **advance cap** (deposit
percentage) and **window defaults** against the trade-off PRD open question 03
poses:

> "Deposit percentage and advance cap that helps meaningfully without
> overexposing the buyer, priced against idle-capital cost at Nigerian rates."

It models a season per commitment — crop outcome, grade distribution, an FX
path, party default probabilities, and the buyer's idle-capital cost — across a
grid of advance caps and window lengths, and reports **expected value (EV)** and
**tail loss (CVaR at 5%)** for the buyer and the cooperative, then recommends a
default.

Pure stdlib Python, no dependencies.

## Run it

```bash
# Human-readable grid + recommendation
python3 tools/econ-sim/simulate.py --seed 42 --trials 20000

# Markdown table (what the results doc embeds)
python3 tools/econ-sim/simulate.py --seed 42 --trials 50000 --markdown

# Recalibrate a macro assumption (e.g. the idle-capital rate)
python3 tools/econ-sim/simulate.py --idle-rate 0.30 --markdown
```

Runs are **bit-for-bit reproducible** for a given `--seed` (per-cell seeds are
derived from the top-level seed), so results are quotable and diffable.

## Tests

```bash
python3 tools/econ-sim/test_simulate.py
# or
python3 -m unittest tools.econ-sim.test_simulate
```

The tests cover reproducibility, terminal-state accounting, the monotonic
buyer-exposure/advance relationship, and the recommendation rule's safe
fallback (an impossible floor picks the *least* buyer exposure, never the
buyer's worst cell).

## Outputs

All monetary outputs are **fractions of the deal's `total_amount` (T)**, signed
from each party's perspective, so they compare across deal sizes:

- `buyer EV`, `cooperative EV` — mean outcome per trial.
- `buyer CVaR5`, `cooperative CVaR5` — mean of the worst 5% of outcomes (the
  tail loss; more negative is worse).
- `Settled%` — share of trials reaching `Settled` (vs `Defaulted` / `Forfeited`).

The recommendation maximises the cooperative's EV subject to the buyer's 5% tail
loss not breaching `--buyer-tail-floor`.

## Assumptions and their sources

Deal shape (grade schedule, advance split, windows) is anchored to the baseline
in [`docs/terminal-outcomes.md`](../../docs/terminal-outcomes.md) and
[`docs/fees-by-party.md`](../../docs/fees-by-party.md).

The **macro and behavioural inputs** (idle-capital rate, FX drift/volatility,
buyer-default and cooperative-non-delivery probabilities, yield distribution,
buyer goods margin) are **calibration inputs, not measured facts**. Their
defaults are documented inline in `simulate.py` (`Assumptions`) and are
illustrative starting points. Before any of these results informs a production
default, the idle-capital rate in particular MUST be recalibrated against a
cited CBN/market figure — it is exposed as `--idle-rate` precisely so that can
be done without editing code. The results doc records the exact invocation and
seed used so a reviewer can reproduce and re-source every number.
