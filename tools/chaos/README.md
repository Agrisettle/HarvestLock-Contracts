# `chaos` — lifecycle chaos runner (#476)

Stress-tests the escrow across many concurrent commitments driven by autonomous
**keepers** (bots firing the permissionless `release_*` / `expire_*` / `settle`
transitions) and randomly-behaving parties, then reports the terminal-outcome
distribution and asserts two invariants on every single step of every run:

- **Money conservation** — escrow held + paid to buyer + paid to cooperative
  always equals what the buyer funded in. Never a cent created or destroyed.
- **No wedge** — no commitment is ever left in a non-terminal state with no
  legal move available to anyone, ever. (A never-locked `Draft` holds no funds
  and can always be locked or cancelled, so it does not count as wedged.)

## Modes

| Mode | What it drives | Validated? |
| --- | --- | --- |
| simulation (default) | the independent model in [`../model-ts`](../model-ts) | ✅ yes — runs with no network |
| `--live` (CI) | a deployed contract over RPC | ⚠️ **not yet wired** (bring-up TODO) |

The simulation mode is the real, validated signal and is what the weekly
`chaos-sim` CI job and `just` run. The live mode shares the deploy/fund bring-up
with [`model-nightly.yml`](../../.github/workflows/model-nightly.yml) and is run
by the weekly `chaos-live` job, which fails loud until that wiring is completed.

## Running (Node ≥ 22.6, no dependencies)

```bash
# invariant tests across many seeds
node --test "tools/chaos/**/*.test.ts"

# a single run with a markdown report (exits non-zero if an invariant breaks)
node tools/chaos/chaos.ts --commitments 500 --seed 1
```

Example report (100 commitments, seed 42): 98 `Settled`, 2 `Cancelled`, 0
conservation breaks, 0 wedged, 300 keeper actions, 660 party actions.

Every run is deterministic in its `--seed`, so a surprising distribution or an
invariant break reproduces exactly from the seed printed in the report.
