# Fuzzing

Two libFuzzer targets live under `fuzz/`. Both keep their logic in
`fuzz/src/lib.rs` so it can be smoke-tested on stable with `cargo test --lib`
(no nightly, sanitizer, or libFuzzer runtime) — the `contracts` workflow runs
that on every PR, so a broken target is caught before the nightly fuzzing job.

| Target | Issue | What it explores |
| :--- | :--- | :--- |
| `entry_points` | #221 | One call's **arguments**: raw `Val`s at the XDR boundary — wrong types, oversized vectors/maps, malformed `OracleConfig` — against a freshly initialized commitment. |
| `lifecycle` | #474 | **Sequences**: a decoded `(time jump, method)` stream driven against one escrow instance, with invariants checked after every step. |

## Why a sequence fuzzer (#474)

`entry_points` resets to a fresh contract every iteration, so it never reaches
bugs that only appear in an *ordering* — a dispute raised in the middle of an
FX-shortfall window, a buyer reassignment after one tranche has been claimed,
an expiry that races a fund. `lifecycle` decodes the fuzzer's bytes into a walk
of up to ~48 steps, each optionally preceded by a time jump (so deadline-gated
transitions become reachable in sequence), and drives them against a single
instance under `mock_all_auths`. Illegal calls for the current state are
ignored — a refusal is correct behaviour; the question is whether the calls
that *succeed* keep the contract sound.

### Invariants checked after every step

1. **No value created or destroyed.** The asset total held across the buyer,
   cooperative, warehouse, stranger and the escrow equals the initial mint,
   always. Every transfer the contract makes moves value between these
   accounts; none mints or burns, so the sum is an exact conservation law. A
   step that made tokens appear or vanish trips this immediately.
2. **No impossible commitment.** Whenever the commitment is still readable, the
   contract's own `Commitment::check_invariants` must hold — status/flag/field
   consistency and `balance >= outstanding obligations`. A terminal path may
   legally remove the commitment; that is not a violation.

A Rust panic, a VM trap escaping the host's atomic rollback, or either
invariant failing is a crash for libFuzzer to minimise.

## Running

```bash
# Stable smoke test of both harnesses (what CI runs on every PR):
cargo test --manifest-path fuzz/Cargo.toml --lib

# A real fuzzing session (nightly + cargo-fuzz):
cargo install --locked cargo-fuzz
cargo fuzz run lifecycle -- -max_total_time=300 -timeout=30
cargo fuzz run entry_points -- -max_total_time=300 -timeout=30
```

CI runs both nightly for a fixed time budget via `.github/workflows/fuzz.yml`
(`workflow_dispatch` lets you set the budget manually).

## Corpus and regressions

Seed inputs live under `fuzz/corpus/<target>/`. The `lifecycle` seeds are byte
strings biased to drive recognisable walks — the happy-path settlement, a
non-delivery reclaim, a dispute, an FX-shortfall window — so a session starts
from meaningful states rather than an empty contract.

When the nightly job reports a crash, minimise it and commit it as a permanent
regression seed:

```bash
cargo fuzz tmin lifecycle fuzz/artifacts/lifecycle/crash-<hash>
cp fuzz/artifacts/lifecycle/minimised-<hash> fuzz/corpus/lifecycle/regression-<short-description>
```

Committing the minimised input turns every future run — and the stable
`cargo test --lib` smoke test — into a permanent guard against that regression.
