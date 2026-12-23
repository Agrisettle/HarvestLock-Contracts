# Spike: Formal Verification Feasibility

**Issue Reference:** Closes #48 | Fixes https://github.com/Agrisettle/HarvestLock-Contracts/issues/48  
**Scope:** Formal verification tooling ecosystem for Soroban / Rust smart contracts and applicability to HarvestLock.

---

## 1. Executive Summary

This spike investigates the current landscape of formal verification (FV) tooling for Soroban/Rust smart contracts and assesses whether `HarvestLock-Contracts` is a viable candidate for FV prior to external security audit.

**Core Findings:**
- **Tooling Landscape:** The formal verification ecosystem for Soroban smart contracts is nascent. Unlike EVM (which has mature FV ecosystems including Certora Prover, K-framework/KEVM, Halmos, and Act) and Solana (which has early SeaHorn/Kani ports), Soroban does not yet have an off-the-shelf, dedicated formal prover tailored for Soroban SDK host environments and storage abstractions.
- **Applicable Rust FV Tools:** General-purpose Rust verification tools exist (notably **Kani** from Amazon and **Prusti** for verification of Rust code with Viper), but they lack native mock models for Soroban host environment functions (`soroban_sdk::Env`, host storage maps, crypto builtins, and cross-contract calls).
- **Contract Characteristics:** `HarvestLock` is compact (~2,500 lines of Rust logic in `lib.rs`), with a deterministic finite-state machine (Initialized -> Locked -> RemainderFunded -> Settled/Cancelled/Disputed). The transitions, deadline checks, and arithmetic invariants (e.g. `deposit_bps + advance1_bps + advance2_bps <= 10_000`) are well-specified.
- **Current State of the Art for Soroban:** Model checking and symbolic execution at the Wasm level (e.g., via Wasm-specialized tools) or property-based fuzzing (via `proptest` / `cargo-fuzz`) provide the highest practical ROI today on Soroban.

**Recommendation:**
Full formal verification using a formal prover is currently infeasible without high-effort custom modeling of the Soroban host environment. Instead, property-based testing and exhaustive state transition fuzzing (such as `proptest`) should serve as the mathematical verification bridge ahead of audit.

**Update (#473):** the recommendation's one tractable slice — the *pure
arithmetic* — has now been carried out. The settlement helpers were refactored
into a dependency-free `no_std` module (`contracts/escrow/src/arith.rs`) and
proved with **Kani** for all inputs in their documented ranges. See §4. This
does not change the conclusion about the `Env`-bound state machine, which
remains out of scope for formal proof on Soroban today.

---

## 2. Survey of Formal Verification Tooling for Soroban / Rust

| Tool | Ecosystem / Layer | Applicability to Soroban | Feasibility / Readiness |
| :--- | :--- | :--- | :--- |
| **Kani Rust Verifier** (AWS) | Rust MIR / CBMC bounded model checking | High potential for pure algorithmic components; struggles with Soroban host functions (`soroban_sdk::Env`). | **Partial / Experimental**: Can verify arithmetic functions (e.g. `bps_amount`, `checked_fx_conversion`) in isolation, but fails on full contract state machine without comprehensive stubs for Soroban host calls. |
| **Prusti / Creusot** | Rust source / deductive verification | Requires proof annotations in Rust; lacks support for foreign host function calls and Soroban macros. | **Infeasible**: High annotation burden; incompatible with `soroban-sdk` attribute macros and host bindings. |
| **Certora Prover** | EVM bytecode / CVL | EVM only. No Soroban/Wasm support currently available. | **N/A** |
| **Halmos / Kontrol** | EVM symbolic execution | EVM only. | **N/A** |
| **Manticore / Mythril** | EVM / Wasm symbolic execution | Manticore has experimental Wasm support, but lacks Soroban host runtime semantics (storage keys, TTL, auth manager). | **Impractical**: High false positive rate and missing Soroban host hooks. |
| **Proptest / Arbitrary** | Rust property-based testing | Fully supported in Rust and integrates seamlessly with Soroban's unit-testing framework (`soroban-sdk::Env::default()`). | **Ready & Recommended**: Already proven viable for state machine invariants and window overflow testing. |

---

## 3. Candidate Invariants for Formal Proof in HarvestLock

If Soroban host stubs or bounded model checking tools are applied, the following invariants are high-priority candidates:

1. **Balance Conservation Invariant:**
   $\sum \text{escrowed deposits} - \sum \text{payouts} = \text{contract token balance}$. Stroops cannot be created or leaked.
2. **Terminal State Exclusivity:**
   Once in a terminal state (`settled`, `cancelled`, or `disputed_and_resolved`), no subsequent withdrawal or state mutation can occur.
3. **Tranche Mutual Exclusivity:**
   For any tranche $i \in \{1, 2\}$, $claimed_i$ and $reclaimed_i$ cannot both be true simultaneously.
4. **Deadline Monotonicity:**
   Claims are only valid at or before the tranche deadline ($now \le deadline$), while reclaims are only valid strictly after ($now > deadline$).
5. **No Arithmetic Overflow:**
   All basis points arithmetic, token scaling, and FX shortfall calculations are checked and cannot trap or overflow unexpectedly.

---

## 4. Kani proofs of the arithmetic helpers (#473)

The spike predicted (§2) that Kani could verify the pure arithmetic in
isolation even though the full `Env`-bound contract is out of reach. #473 does
exactly that. The settlement arithmetic was lifted out of `lib.rs` into a
dependency-free `no_std` module, `contracts/escrow/src/arith.rs`, so a
bit-precise model checker can reach it with no Soroban host model at all. The
contract's `bps_amount` and `checked_fx_conversion` now delegate to that module,
so the proved code is the code that runs.

Each harness lives behind `#[cfg(kani)]` in `arith.rs` and proves a property for
**every** input in its documented range (not the sampled inputs proptest or the
fuzzer reach). The same properties are mirrored by `proptest` sweeps and
exact-boundary unit tests under `#[cfg(test)]`, so ordinary `cargo test` gates
them too on toolchains without Kani.

| Harness | Helper | Property proved |
| :--- | :--- | :--- |
| `bps_amount_no_overflow` | `bps_amount` | No `i128` overflow for `|total| ≤ MAX_BPS_OPERAND`, `bps ≤ 10_000`; `MAX_BPS_OPERAND` is tight. Result magnitude never exceeds the input. |
| `bps_amount_monotonic_in_total` | `bps_amount` | Monotone non-decreasing in `total` for fixed `bps`. |
| `bps_amount_rounding_bound` | `bps_amount` | Floor bound: `got·10_000 ≤ total·bps < (got+1)·10_000`. |
| `settlement_bps_bounded` | `settlement_bps` | `≤ 10_000` when both inputs are, so `confirm_delivery`'s `try_from(..).expect(..)` cannot panic. |
| `quantity_bps_bounded` | `quantity_bps` | `≤ 10_000` (over-delivery saturates), defined whenever `contracted > 0`. |
| `fx_convert_sound` | `fx_convert` | Returns `Some` only when neither the multiply nor the `10^decimals` divisor overflows; conserves sign (no value from a zero quote). |
| `add_window_no_wrap` | `add_window` | Deadline addition yields the exact sum or refuses — never a wrapped, earlier-than-start deadline. |
| `member_split_conserves` | `bps_amount` × split | With shares summing to ≤ 10_000, the member payouts never exceed `total` (balance conservation, invariant §3.1). |

These cover candidate invariants §3.1 (conservation) and §3.5 (no overflow) for
the arithmetic layer.

### Running

```bash
cargo install --locked kani-verifier && cargo kani setup
cargo kani --manifest-path contracts/escrow/Cargo.toml
```

CI runs them on every push and PR via `.github/workflows/kani.yml`
(`model-checking/kani-github-action`). The job is scoped to the escrow crate; it
proves the `arith` harnesses and does not attempt the state machine.

### Limitations

- **Arithmetic only.** The harnesses prove the plain-Rust helpers, not the
  `Env`-bound transitions — unchanged from §1's conclusion. Conservation across
  a *whole lifecycle* is covered empirically by the sequence fuzzer (#474), not
  by Kani.
- **Bounded by the documented caps.** The proofs assume the same operand caps
  `initialize` enforces (`MAX_BPS_OPERAND = i128::MAX / 10_000`); a caller that
  bypassed those bounds is outside the proof, which is why the caps are enforced
  on entry rather than assumed here.

---

## 5. Conclusion & Actionable Recommendation

1. **Conclusion:** Dedicated formal verification tooling for Soroban is not yet production-ready for automated audit readiness. Attempting full-contract formal verification today would require authoring and maintaining an ad-hoc formal model of the Soroban host environment.
2. **Actionable Roadmap:**
   - **Pre-Audit Phase (Current):** Expand property-based test suites using `proptest` for all mathematical functions (`bps_amount`, `checked_fx_conversion`) and state transition invariants.
   - **Audit Phase:** Highlight the state transition matrix and invariants to human auditors.
   - **Post-Audit / Future:** Monitor the development of Soroban formal verification initiatives by the Stellar Development Foundation (SDF) and community partners.
