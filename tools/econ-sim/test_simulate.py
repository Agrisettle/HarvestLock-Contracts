#!/usr/bin/env python3
"""Tests for the econ-sim: reproducibility, sanity, and the recommendation rule.

Run with:  python3 -m unittest tools/econ-sim/test_simulate.py
       or:  python3 tools/econ-sim/test_simulate.py
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))

from simulate import (  # noqa: E402
    Assumptions,
    run_grid,
    recommend,
)

ADV = [2000, 3500, 5000]
WIN = [7, 30]


class TestReproducibility(unittest.TestCase):
    def test_same_seed_is_bit_identical(self):
        a = Assumptions()
        r1 = run_grid(ADV, WIN, trials=2000, seed=123, a=a)
        r2 = run_grid(ADV, WIN, trials=2000, seed=123, a=a)
        self.assertEqual(
            [(x.buyer_ev, x.cooperative_ev, x.buyer_cvar5) for x in r1],
            [(x.buyer_ev, x.cooperative_ev, x.buyer_cvar5) for x in r2],
        )

    def test_different_seed_differs(self):
        a = Assumptions()
        r1 = run_grid(ADV, WIN, trials=2000, seed=1, a=a)
        r2 = run_grid(ADV, WIN, trials=2000, seed=2, a=a)
        self.assertNotEqual(
            [x.buyer_ev for x in r1],
            [x.buyer_ev for x in r2],
        )


class TestSanity(unittest.TestCase):
    def test_terminal_counts_sum_to_trials_and_are_valid(self):
        trials = 3000
        results = run_grid(ADV, WIN, trials=trials, seed=9, a=Assumptions())
        valid = {"Settled", "Defaulted", "Forfeited"}
        for r in results:
            self.assertEqual(sum(r.terminal_counts.values()), trials)
            self.assertTrue(set(r.terminal_counts).issubset(valid))

    def test_higher_advance_exposes_the_buyer_more(self):
        # At a fixed window, a larger deposit means a worse buyer tail (more
        # capital lost on a default/forfeit): CVaR should be monotonically
        # non-increasing as the advance cap rises.
        results = run_grid([2000, 3500, 5000], [7], trials=8000, seed=5, a=Assumptions())
        cvars = [r.buyer_cvar5 for r in results]
        self.assertGreater(cvars[0], cvars[-1])  # 2000 safer than 5000

    def test_cooperative_ev_is_positive(self):
        # The cooperative is paid for delivered goods plus early-liquidity
        # benefit; its EV should be solidly positive.
        results = run_grid([3000], [7], trials=8000, seed=3, a=Assumptions())
        self.assertGreater(results[0].cooperative_ev, 0.0)


class TestRecommendation(unittest.TestCase):
    def test_permissive_floor_maximises_cooperative_ev(self):
        results = run_grid(ADV, WIN, trials=4000, seed=11, a=Assumptions())
        rec = recommend(results, buyer_tail_floor=-1.0)  # everything eligible
        self.assertEqual(rec.cooperative_ev, max(r.cooperative_ev for r in results))

    def test_impossible_floor_picks_the_safest_not_the_worst(self):
        # A floor no cell can meet must fall back to the least buyer exposure,
        # never to the highest cooperative EV (which is the buyer's worst cell).
        results = run_grid(ADV, WIN, trials=4000, seed=11, a=Assumptions())
        rec = recommend(results, buyer_tail_floor=1.0)  # impossible (>0)
        self.assertEqual(rec.buyer_cvar5, max(r.buyer_cvar5 for r in results))
        self.assertNotEqual(rec.cooperative_ev, max(r.cooperative_ev for r in results))


if __name__ == "__main__":
    unittest.main(verbosity=2)
