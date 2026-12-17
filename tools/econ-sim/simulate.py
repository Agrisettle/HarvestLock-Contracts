#!/usr/bin/env python3
"""Monte Carlo economic simulation for HarvestLock advance/window calibration.

Addresses PRD open question 03 (quoted in issue #477):

    "Deposit percentage and advance cap that helps meaningfully without
     overexposing the buyer, priced against idle-capital cost at Nigerian
     rates."

That is a quantitative question. This simulation models a season per
commitment -- crop outcome, grade distribution, an FX path, party default
probabilities, and the buyer's idle-capital cost -- across a grid of advance
caps and window lengths, and reports expected value (EV) and tail loss (CVaR)
for each party. It outputs defensible defaults instead of guesses.

Everything is pure stdlib and seeded, so a run is bit-for-bit reproducible:

    python3 tools/econ-sim/simulate.py --seed 42 --trials 20000 --markdown

Units: all monetary outputs are fractions of the deal's ``total_amount`` (T),
so they are comparable across deal sizes. "Loss" is negative.

Assumptions and their sources are documented in ``README.md`` and surfaced in
the generated results doc; macro inputs (idle-capital rate, FX drift/vol,
default probabilities) are CLI-tunable so the defaults can be recalibrated
against a named source without editing code.
"""

from __future__ import annotations

import argparse
import math
import random
from dataclasses import dataclass, field


# --- Baseline deal shape (docs/terminal-outcomes.md, docs/fees-by-party.md) ---
# grade -> price multiplier schedule, as basis points of T (A/B/C).
GRADE_PRICE_BPS = [10_000, 9_000, 7_500]
# Probability weights for delivered grade when a delivery happens. Illustrative
# (PRD open question 03 calibration input); tune with --grade-weights.
DEFAULT_GRADE_WEIGHTS = [0.60, 0.30, 0.10]


@dataclass(frozen=True)
class Assumptions:
    """Macro and behavioural inputs. All are calibration inputs, not facts."""

    # Idle-capital opportunity cost, annualised. The PRD frames this at
    # "Nigerian rates"; the default is an illustrative high-rate environment and
    # MUST be recalibrated against a cited CBN/market figure before it informs a
    # production default. Tunable via --idle-rate.
    idle_capital_rate_annual: float = 0.25
    # Season length the deposit is tied up, in days (lock -> settle horizon).
    season_days: float = 120.0
    # FX depreciation over the season for an NGN-denominated deal: lognormal
    # with this drift (mean) and volatility (sd of log return). A positive
    # shortfall means the buyer must top up at settlement (FxShortfall).
    fx_drift: float = 0.08
    fx_vol: float = 0.12
    # Fraction of deals that are FX-denominated (oracle-configured). A plain
    # deal has no FX shortfall risk.
    fx_fraction: float = 0.5
    # Buyer fails to fund the remainder within its window -> Defaulted
    # (escrow swept to cooperative). Base rate, before window effects.
    buyer_default_base: float = 0.06
    # Cooperative fails to deliver within the delivery window -> Forfeited
    # (escrow returned to buyer; claimed advances kept by cooperative).
    coop_nondelivery_base: float = 0.08
    # Crop yield as a fraction of contracted quantity: clamped normal. A low
    # yield raises non-delivery probability and depresses grade.
    yield_mean: float = 1.0
    yield_vol: float = 0.18
    # Value to the buyer of goods actually delivered, as a multiple of T
    # (margin over the contract price). Only realised on Settled.
    buyer_goods_margin: float = 0.10


@dataclass
class PartyOutcome:
    """Signed cashflow to a party for one trial, as a fraction of T."""

    buyer: float = 0.0
    cooperative: float = 0.0


@dataclass
class GridResult:
    advance_bps: int
    window_days: int
    buyer_ev: float = 0.0
    cooperative_ev: float = 0.0
    buyer_cvar5: float = 0.0  # mean of worst 5% of buyer outcomes (<=0 is bad)
    cooperative_cvar5: float = 0.0
    terminal_counts: dict = field(default_factory=dict)


def _clamped_normal(rng: random.Random, mean: float, sd: float, lo: float, hi: float) -> float:
    return max(lo, min(hi, rng.gauss(mean, sd)))


def simulate_trial(
    rng: random.Random,
    advance_bps: int,
    window_days: int,
    a: Assumptions,
) -> tuple[str, PartyOutcome]:
    """One season for one commitment. Returns (terminal_status, cashflows).

    Cashflows are fractions of T, signed from each party's perspective. The
    terminal statuses mirror the contract's: Settled, Defaulted, Forfeited.
    (Cancelled is a no-penalty unwind and is excluded from the risk grid.)
    """
    deposit = advance_bps / 10_000.0  # fraction of T escrowed at lock

    # Idle-capital cost the buyer carries on the deposit for the window it is
    # locked before settlement. Longer windows => more idle cost.
    idle_cost = deposit * a.idle_capital_rate_annual * (window_days / 365.0)

    # The cooperative's financing benefit: receiving `deposit` early, `window`
    # days before settlement, is worth the idle-capital rate over that time.
    coop_financing_benefit = deposit * a.idle_capital_rate_annual * (window_days / 365.0)

    yield_frac = _clamped_normal(rng, a.yield_mean, a.yield_vol, 0.0, 1.5)

    # Cooperative non-delivery: base rate, amplified when yield is short. A
    # longer window gives the cooperative more room, slightly reducing it.
    nondelivery_p = a.coop_nondelivery_base + max(0.0, 1.0 - yield_frac) * 0.20
    nondelivery_p *= 1.0 - min(0.5, window_days / 365.0)
    if rng.random() < nondelivery_p:
        # Forfeited: buyer recovers escrow, cooperative keeps nothing it had not
        # already claimed (model: no advance claimed before non-delivery here),
        # buyer still paid its idle cost on locked funds.
        return "Forfeited", PartyOutcome(buyer=-idle_cost, cooperative=0.0)

    # Buyer default on the remainder. A longer window very slightly raises the
    # chance the buyer's circumstances change against it.
    buyer_default_p = a.buyer_default_base * (1.0 + window_days / 365.0)
    if rng.random() < buyer_default_p:
        # Defaulted: all escrow (the deposit) swept to the cooperative.
        return "Defaulted", PartyOutcome(
            buyer=-deposit - idle_cost,
            cooperative=deposit,
        )

    # Delivered & settled. Grade sets the settlement multiplier; a short yield
    # also caps the deliverable grade value.
    grade_idx = _weighted_choice(rng, DEFAULT_GRADE_WEIGHTS)
    grade_mult = GRADE_PRICE_BPS[grade_idx] / 10_000.0
    settle_mult = grade_mult * min(1.0, yield_frac)

    # FX shortfall for an NGN-denominated deal: if the currency depreciated, the
    # buyer tops up the difference at settlement.
    fx_shortfall = 0.0
    if rng.random() < a.fx_fraction:
        depreciation = math.exp(rng.gauss(a.fx_drift, a.fx_vol)) - 1.0
        fx_shortfall = max(0.0, depreciation)

    # Cooperative receives settle_mult * T; buyer funds (settle_mult + fx) and
    # receives goods worth settle_mult * (1 + margin).
    coop_cash = settle_mult + coop_financing_benefit
    buyer_cash = (
        -settle_mult
        - fx_shortfall
        - idle_cost
        + settle_mult * (1.0 + a.buyer_goods_margin)
    )
    return "Settled", PartyOutcome(buyer=buyer_cash, cooperative=coop_cash)


def _weighted_choice(rng: random.Random, weights: list[float]) -> int:
    r = rng.random() * sum(weights)
    upto = 0.0
    for i, w in enumerate(weights):
        upto += w
        if r <= upto:
            return i
    return len(weights) - 1


def _cvar(samples: list[float], q: float = 0.05) -> float:
    """Mean of the worst ``q`` tail (left tail) of samples."""
    if not samples:
        return 0.0
    ordered = sorted(samples)
    k = max(1, int(len(ordered) * q))
    return sum(ordered[:k]) / k


def run_grid(
    advance_grid: list[int],
    window_grid: list[int],
    trials: int,
    seed: int,
    a: Assumptions,
) -> list[GridResult]:
    results: list[GridResult] = []
    for advance_bps in advance_grid:
        for window_days in window_grid:
            # A deterministic per-cell seed so cells are independent yet the
            # whole run is reproducible from the top-level seed.
            rng = random.Random((seed, advance_bps, window_days).__hash__())
            buyer_samples: list[float] = []
            coop_samples: list[float] = []
            counts: dict[str, int] = {}
            for _ in range(trials):
                status, out = simulate_trial(rng, advance_bps, window_days, a)
                buyer_samples.append(out.buyer)
                coop_samples.append(out.cooperative)
                counts[status] = counts.get(status, 0) + 1
            results.append(
                GridResult(
                    advance_bps=advance_bps,
                    window_days=window_days,
                    buyer_ev=sum(buyer_samples) / trials,
                    cooperative_ev=sum(coop_samples) / trials,
                    buyer_cvar5=_cvar(buyer_samples),
                    cooperative_cvar5=_cvar(coop_samples),
                    terminal_counts=counts,
                )
            )
    return results


def recommend(results: list[GridResult], buyer_tail_floor: float) -> GridResult:
    """Pick the grid point that maximises the cooperative's financing benefit
    (a higher advance helps meaningfully) subject to the buyer's 5% tail loss
    not breaching ``buyer_tail_floor`` (do not overexpose the buyer) -- exactly
    the trade-off PRD open question 03 poses.

    If no cell satisfies the floor, the constraint is binding everywhere, so the
    safe choice is the *least* buyer exposure (the highest, i.e. least negative,
    buyer CVaR) rather than the highest cooperative EV -- never recommend the
    buyer's worst cell as a fallback."""
    eligible = [r for r in results if r.buyer_cvar5 >= buyer_tail_floor]
    if eligible:
        # Break ties toward the safer (higher buyer CVaR) cell.
        return max(eligible, key=lambda r: (r.cooperative_ev, r.buyer_cvar5))
    return max(results, key=lambda r: r.buyer_cvar5)


def format_markdown(results: list[GridResult], rec: GridResult, a: Assumptions) -> str:
    lines = [
        "| advance bps | window (d) | buyer EV | buyer CVaR5 | coop EV | coop CVaR5 | Settled% |",
        "|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for r in results:
        total = sum(r.terminal_counts.values()) or 1
        settled_pct = 100.0 * r.terminal_counts.get("Settled", 0) / total
        mark = "  **<-**" if (r.advance_bps, r.window_days) == (rec.advance_bps, rec.window_days) else ""
        lines.append(
            f"| {r.advance_bps} | {r.window_days} | {r.buyer_ev:+.4f} | "
            f"{r.buyer_cvar5:+.4f} | {r.cooperative_ev:+.4f} | "
            f"{r.cooperative_cvar5:+.4f} | {settled_pct:.1f}{mark} |"
        )
    lines.append("")
    lines.append(
        f"**Recommended default:** advance cap **{rec.advance_bps} bps** "
        f"({rec.advance_bps / 100:.0f}% of total) with a **{rec.window_days}-day** "
        f"window (buyer CVaR5 {rec.buyer_cvar5:+.4f}, cooperative EV "
        f"{rec.cooperative_ev:+.4f})."
    )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--seed", type=int, default=42)
    p.add_argument("--trials", type=int, default=20_000)
    p.add_argument(
        "--advance-grid",
        type=str,
        default="2000,3000,3500,4000,5000",
        help="comma-separated advance caps in bps",
    )
    p.add_argument(
        "--window-grid",
        type=str,
        default="3,7,14,30",
        help="comma-separated window lengths in days",
    )
    p.add_argument("--idle-rate", type=float, default=Assumptions.idle_capital_rate_annual)
    p.add_argument(
        "--buyer-tail-floor",
        type=float,
        default=-0.35,
        help="worst acceptable buyer 5%% CVaR (fraction of T); less negative is safer. "
        "The buyer's bad tail is dominated by deposit loss on default, so this is "
        "set relative to realistic deposit sizes, not near zero.",
    )
    p.add_argument("--markdown", action="store_true", help="emit a markdown table")
    args = p.parse_args(argv)

    a = Assumptions(idle_capital_rate_annual=args.idle_rate)
    advance_grid = [int(x) for x in args.advance_grid.split(",") if x.strip()]
    window_grid = [int(x) for x in args.window_grid.split(",") if x.strip()]

    results = run_grid(advance_grid, window_grid, args.trials, args.seed, a)
    rec = recommend(results, args.buyer_tail_floor)

    if args.markdown:
        print(format_markdown(results, rec, a))
    else:
        print(f"seed={args.seed} trials={args.trials} idle_rate={a.idle_capital_rate_annual}")
        for r in results:
            print(
                f"advance={r.advance_bps:>5} window={r.window_days:>3}d  "
                f"buyerEV={r.buyer_ev:+.4f} buyerCVaR5={r.buyer_cvar5:+.4f}  "
                f"coopEV={r.cooperative_ev:+.4f}"
            )
        print(
            f"\nRECOMMEND advance={rec.advance_bps}bps window={rec.window_days}d "
            f"(buyer CVaR5 {rec.buyer_cvar5:+.4f}, coop EV {rec.cooperative_ev:+.4f})"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
