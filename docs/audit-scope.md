# Audit scope

The single document an auditor starts from: what to audit, at which revision,
built with which toolchain, and what is deliberately out of scope. Deployment
addresses and the audited build's WASM hash live in the companion
[`deployments.md`](deployments.md); this file pins the source. Closes the
audit-readiness checklist row 5.6 (and, with `deployments.md`, 5.3).

## Revision

| | |
| --- | --- |
| Repository | `Agrisettle/HarvestLock-Contracts` |
| Audited revision | the merge commit of this PR into `main` |
| Base parent | `7e239fe02a1e8fbf8bf3c00635298102d9f341d8` (`main` at branch time) |
| Toolchain | `rustc 1.97.1`, target `wasm32v1-none` (pinned in `rust-toolchain.toml`) |
| Build | `stellar contract build --locked` → `target/wasm32v1-none/release/harvestlock_escrow.wasm` |

The WASM SHA-256 for the audited build, and the command to reproduce it, are in
[`deployments.md`](deployments.md). The build is verified reproducible on every
run by the `build-wasm` job in `.github/workflows/test.yml`. **On merge,
re-record the hash and the exact merge SHA** — the toolchain is pinned precisely
so the hash is a stable identity of the version (`docs/versioning.md` §1).

## In scope

The on-chain contract code and its arithmetic:

| File | Lines | What |
| --- | --- | --- |
| `contracts/escrow/src/lib.rs` | ~4,120 | The escrow state machine: every public entry point, the `Commitment` model, status transitions, auth, and settlement. |
| `contracts/escrow/src/arith.rs` | ~310 | Pure settlement arithmetic (bps, FX conversion, settlement/quantity bps, deadline, member split), Kani-proved (#473). |
| `contracts/escrow/src/reflector.rs` | ~67 | The Reflector price-oracle client interface. |
| `contracts/factory/src/lib.rs` | ~276 | The factory that deploys and initializes escrow instances. |

Interface and behaviour references an auditor should read alongside the code:
`docs/0002-interface-spec.md` (every public method), `docs/authorization-matrix.md`,
`docs/threat-model.md`, `docs/lifecycle-narrative.md` (`0003-`), and
`docs/audit-readiness.md` (the invariant/threat/coverage checklist).

## Out of scope

- **Test, fuzz and tooling code** — `contracts/escrow/src/test.rs`,
  `contracts/escrow/tests/`, `fuzz/`, `tools/`, `scripts/`, `examples/`,
  `bindings/`. These harden and demonstrate the contract but are not deployed.
- **The Soroban SDK and host** (`soroban-sdk` and its dependency tree). Pinned
  in `Cargo.lock` and scanned by the `cargo-audit`/`cargo-deny` CI jobs; the
  audit assumes the host behaves to spec.
- **The Reflector oracle contract itself.** Only this contract's *handling* of
  oracle responses is in scope — the fault-injection suite
  (`tests/oracle_fault_injection.rs`) documents the degradation contract.

## Known limitations carried into the audit

These are documented, intentional, and already tracked — not findings to
rediscover:

- **Equivalent mutants.** `docs/mutation-testing.md` records 11 surviving
  mutants that are provably equivalent (zero-amount transfer guards; a coupled
  FX-shortfall flag). They are not test gaps.
- **Formal verification is arithmetic-only.** `docs/spike-formal-verification.md`
  §4 explains that Kani proves the pure helpers in `arith.rs` but the
  `Env`-bound state machine is not formally verified on Soroban today;
  whole-lifecycle soundness is covered empirically by the sequence fuzzer
  (`docs/fuzzing.md`, #474).
- **Rounding dust.** Up to one token unit per commitment can be left by separate
  tranche floors; every terminal path sweeps it (`tests/rounding_dust.rs`,
  `bps_amount`'s doc comment).
- **NGN not yet quoted on Reflector testnet.** Settlement uses GBP as a proxy in
  tests; see `audit-readiness.md` row 4.2.
