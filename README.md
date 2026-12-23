```
██╗  ██╗ █████╗ ██████╗ ██╗   ██╗███████╗███████╗████████╗██╗      ██████╗  ██████╗██╗  ██╗
██║  ██║██╔══██╗██╔══██╗██║   ██║██╔════╝██╔════╝╚══██╔══╝██║     ██╔═══██╗██╔════╝██║ ██╔╝
███████║███████║██████╔╝██║   ██║█████╗  ███████╗   ██║   ██║     ██║   ██║██║     █████╔╝
██╔══██║██╔══██║██╔══██╗╚██╗ ██╔╝██╔══╝  ╚════██║   ██║   ██║     ██║   ██║██║     ██╔═██╗
██║  ██║██║  ██║██║  ██║ ╚████╔╝ ███████╗███████║   ██║   ███████╗╚██████╔╝╚██████╗██║  ██╗
╚═╝  ╚═╝╚═╝  ╚═╝╚═╝  ╚═╝  ╚═══╝  ╚══════╝╚══════╝   ╚═╝   ╚══════╝ ╚═════╝  ╚═════╝╚═╝  ╚═╝
                                        — Contracts —
```

Soroban escrow contract (Rust) for [HarvestLock](https://github.com/Agrisettle/HarvestLock)
— one instance per commitment. Implements the state machine from the PRD, §4.8:

```
Draft → Locked → Advance1_Released → Checkpoint_Passed → Advance2_Released → ReadyForDelivery → Delivered → Settled
                 ↓                    ↓                    ↓                  ↓
             Cancelled            Defaulted            Disputed          Forfeited
```

Split into its own repo so the contract has its own audit trail, its own
release/versioning discipline, and doesn't share history with application
code that changes on a different cadence.

[![contracts](https://github.com/Agrisettle/HarvestLock-Contracts/actions/workflows/test.yml/badge.svg)](https://github.com/Agrisettle/HarvestLock-Contracts/actions/workflows/test.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](./LICENSE)

## Status: pre-pilot, work in progress

**This is not audited, and nothing here is deployed to mainnet.** No
cooperative or buyer has ever used this contract with real funds — every
address, every deployment, every transaction referenced below is
Stellar *testnet*, thrown away after it served its purpose. "67/67
tests passing" and "verified live on testnet" are real, checkable
claims; "ready for real money" is a different claim this repo doesn't
make yet. See [`../HarvestLock`](https://github.com/Agrisettle/HarvestLock)'s
own Status section for what has to happen with a real counterparty
before that changes.

**Read [`HANDOFF.md`](./HANDOFF.md) first — always.** It's the current,
maintained source of truth for exactly what's implemented, what's
deliberately not, and why. This README won't be kept as precisely in sync;
treat it as orientation, HANDOFF.md as ground truth.

**Then read [`docs/architecture.md`](./docs/architecture.md)** — one diagram
of a single commitment's world (escrow instance, WASM, settlement token and
issuer, Reflector, the three parties' wallets, the HarvestLock API) with the
threat model's trust boundaries marked and every arrow linked to the doc or
code that covers it. It's the index into everything under Reference below.

Short version as of this writing: the state machine (`Draft` through
`Settled`) is implemented in `contracts/escrow`, including real
claim/reclaim-with-expiry semantics for both advance tranches, mutual
cancellation (`cancel`, buyer- and cooperative-co-signed), buyer-position
assignability (`reassign_buyer`, three-signer-consented), two-phase
funding with buyer-default / seller-non-delivery forfeiture (`lock`
escrows only the deposit, `fund_remainder` escrows the rest, and two
deadline-triggered terminal paths — `expire_remainder_window` and
`reclaim_on_nondelivery` — cover the uncontested failure cases), and the
PRD §7 shortfall/grade adjustment schedule at settlement
(`confirm_delivery` takes a delivered quantity and grade, `settle` pays
the cooperative only what's still owed against it and refunds the rest
to the buyer as a shortfall credit — already-claimed advances are never
clawed back), and the PRD §4.8/§16.1 allocation ledger (`set_allocation`
records each member farmer's entitlement as a per-member salted hash
plus a share, cooperative-gated, record-only for v1 per PRD §4.9's own
stated default), and PRD §4.2/§16.3's oracle-based FX handling against a
live [Reflector](https://reflector.network) oracle: `oracle_rate`
enforces a configurable max quote age (the staleness bound), and
`resolve_fx_shortfall`/`fund_fx_shortfall`/`expire_fx_shortfall_window`
wire option (b) — buyer tops up or is refunded at settlement — into
`settle`'s actual payout math, live-verified with a genuine cross-rate
top-up on real testnet (see HANDOFF.md's Deployment 9). PRD's must-have
"dispute flagging with defined escalation" is also built:
`flag_dispute`/`resolve_dispute`/`expire_dispute_window` (Deployment 10)
let any one of the three named parties freeze a commitment and either
unanimous consent or a timeout resume it — still not arbitration of
who's at fault, a bounded pause only, by explicit design (see
HANDOFF.md). 301 tests passing, deployed and exercised on Stellar
testnet eleven times. Reflector's real testnet oracle doesn't quote NGN
yet (confirmed live, not assumed — GBP proves the mechanism instead) —
tracked in HANDOFF.md's "next steps," matching
[`ROADMAP.md`, Phase 0 Track B](https://github.com/Agrisettle/HarvestLock/blob/main/ROADMAP.md#track-b--build-the-contract-weeks-110-in-parallel)
in the main repo (this repo doesn't keep its own separate roadmap —
one plan, one place, to avoid the two drifting apart).

An optional `contracts/receipt-registry` contract records warehouse lots,
published depot/season capacity, escrow bookings, and cooperative pledges.
Opted-in escrows check their booking and pledged quantity before `lock`.
This enforces conservation only inside this registry; it cannot prevent
cross-system pledges or prove physical inventory. See
[`docs/receipts-threat-model.md`](./docs/receipts-threat-model.md).

## Building and testing

```bash
cargo test --workspace --locked # includes escrow, receipt registry, and model tests
stellar contract build --package harvestlock-escrow # needs stellar-cli
```

CI runs the escrow suite, receipt-registry unit/property and integration
tests, source/interface guards, and deployable WASM builds on pushes and
pull requests. The receipt-registry workflow also runs the lifecycle against
a local Stellar quickstart network; a separate nightly workflow increases
the randomized state-machine case count.

### NGN testnet E2E

The live happy-path script can issue a test NGN stablecoin, configure a
1:1 NGN oracle, exercise `resolve_fx_shortfall`, and settle the commitment:

```bash
scripts/e2e.sh \
  --scenario happy \
  --asset-code NGN \
  --oracle-config '{"oracle_contract":"CCPWH4ILSBPC3623KBP4Z6DNQGYL7OI6X4LT2F4HPYDLA4HG6MU35ZSC","price_asset":"NGN","max_age_secs":3600,"denominated_amount":100000000}' \
  --wasm-hash e097f1ffe08f878007cd9511d5fc70da0e238ac64491181e158d58f91e4714c5 \
  --legacy-interface \
  --output transcripts/e2e-testnet-ngn.json
```

The test oracle contract publishes `price = 100000000000000` at 14 decimals,
so `denominated_amount = 100000000` resolves to the same 10 NGN value as the
settlement token. [`transcripts/e2e-testnet-ngn.json`](./transcripts/e2e-testnet-ngn.json)
records the real testnet transaction hashes and balances from the run.

### Receipt-registry lifecycle E2E

The receipt-registry scenario runs intake → capacity booking → lot pledge →
escrow lock → delivery → settlement → terminal cleanup against a local
standalone network. CI runs it with a Stellar quickstart service and uploads
the resulting transaction transcript as the `receipt-registry-lifecycle`
workflow artifact. See [`docs/e2e-transcript.md`](./docs/e2e-transcript.md)
for the command and transcript shape.

### Calling the escrow from another contract

**Import the built WASM with `soroban_sdk::contractimport!`; do not add
`harvestlock-escrow` as a normal Rust dependency.** The crate is
`crate-type = ["cdylib", "rlib"]`, so the rlib *is* linkable — but a
contract built that way compiles the escrow's whole implementation (state
machine, storage keys, error enum) into the caller's WASM, and reads the
caller's own instance storage rather than the escrow's, because Soroban
storage is per contract address. Importing the WASM instead generates the
client and interface types from the deployed artifact's `contractspecv0`, so
a factory or a pooled-buyer contract can only agree with the escrow about the
wire format and pays a thin `invoke_contract` wrapper rather than a second
copy of the contract.

[`examples/escrow-reader/`](./examples/escrow-reader/) is the worked example
(a contract that reads `get_status` and `get_commitment` across the
boundary, plus its test), and its README covers the trade-off in full. It
needs the escrow WASM first, and is deliberately its own workspace so that
prerequisite does not apply to the root workspace's builds:

```bash
stellar contract build --package harvestlock-escrow
cargo test --manifest-path examples/escrow-reader/Cargo.toml
```

Setting this up for the first time and something won't build?
[`docs/dev-setup-troubleshooting.md`](./docs/dev-setup-troubleshooting.md)
collects the toolchain failures this repo has already hit and how they were
fixed — including why `cargo install stellar-cli` fails on Windows and which
libraries a fresh Linux runner is missing.

## Fuzzing the XDR boundary

[`fuzz/`](./fuzz/) holds a cargo-fuzz target that calls every public entry
point with arbitrary `Val` arguments (wrong types and arity, oversized
`grade_price_bps`/`members` vectors, malformed `OracleConfig`/`Option`
shapes) through `Env::try_invoke_contract`. A contract `Error`, a
conversion/host error, and a success that still satisfies the commitment
invariants are all accepted; an escaping panic or an impossible state is a
crash. See [`fuzz/src/lib.rs`](./fuzz/src/lib.rs) for the harness.

```bash
# One-time setup: libFuzzer needs a nightly toolchain.
rustup toolchain install nightly
cargo install cargo-fuzz

cd fuzz
cargo +nightly fuzz run entry_points -- \
  -max_total_time=300 corpus/entry_points  # 5-minute campaign
cargo +nightly fuzz run entry_points -- corpus/entry_points  # replay corpus only
```

The harness is a plain library, so it also builds and smoke-tests on the
pinned stable toolchain without fuzzing tooling:

```bash
cd fuzz && cargo test --lib   # 250 deterministic inputs through the harness
```

Seeds live in [`fuzz/corpus/entry_points/`](./fuzz/corpus/entry_points/);
libFuzzer grows the corpus in place, and `fuzz/artifacts/` receives any
crashing input. **Findings so far:** the deterministic 250-input smoke run
is clean — no panic, no bad success, no invariant violation. A full
libFuzzer campaign has not been run in CI (it needs nightly and a time
budget); run the command above locally after touching argument decoding or
the `MAX_*` bounds, and record anything it finds here.

## Reference

- **Architecture**: [`docs/architecture.md`](./docs/architecture.md) — start here after HANDOFF.md: what talks to what around one commitment, trust boundaries marked, each arrow linked to its deep-dive doc
- **PRD**: [`docs/PRD.md`](https://github.com/Agrisettle/HarvestLock/blob/main/docs/PRD.md) in the `HarvestLock` repo — see §4.8 (contract design), §4.5 (why this can't hold custody keys), §16.3 (oracle staleness and depeg handling the contract must account for)
- **Authorization model**: [`docs/authorization-matrix.md`](./docs/authorization-matrix.md) — every `require_auth()` site in the contract mapped to the PRD's model, including the two places the code is deliberately stricter than a plain PRD reading
- **Sequence diagrams**: [`docs/sequences.md`](./docs/sequences.md) — who signs what and which contracts get called for `lock`, the multi-party `cancel`/`reassign_buyer`/`resolve_dispute` (including `require_once_each` dedup), `resolve_fx_shortfall` and `settle`
- **Member claim example**: [`examples/ts/member-claim/`](./examples/ts/member-claim/README.md) — a member claims their Rung 2 share with a Merkle proof from a phone wallet, written for developers new to Stellar, with offline tests and a cross-language hash vector shared with the contract (#389)
- **Transparency ladder**: [`docs/transparency-ladder.md`](./docs/transparency-ladder.md) — the Rung 1 → 2 → 3 specification: push vs pull, the Merkle allocation commitment, rounding, wallet binding, departed members, events and failure modes, with sequence diagrams for a Rung 2 settlement and a member claim (#388)
- **Dispute scope**: [`docs/dispute-scope.md`](./docs/dispute-scope.md) — what a dispute does by default (a bounded pause) and what an opted-in arbiter or k-of-n panel may decide
- **Blend on testnet**: [`docs/blend-testnet-integration.md`](./docs/blend-testnet-integration.md) — the yield strategy run against a real lending pool, and how it differs from the test mock
- **Drought cover funding**: [`docs/drought-cover-funding.md`](./docs/drought-cover-funding.md) — who funds parametric cover, how it is priced, and the pilot recommendation
- **Threat model**: [`docs/threat-model.md`](./docs/threat-model.md) — the actor table and the attack register, with a defended/accepted verdict and the test that holds each defended one
- **Yield-bearing escrow regulatory note**: [`docs/yield-bearing-escrow-regulatory-note.md`](./docs/yield-bearing-escrow-regulatory-note.md) — whether supplying idle escrowed funds to a Blend pool changes HarvestLock's custody posture under PRD §4.5 and open questions 04/10, with questions for counsel and product guardrails (#439)
- **Terminal outcomes**: [`docs/terminal-outcomes.md`](./docs/terminal-outcomes.md) — what the buyer, cooperative, and operator actually walk away with in `Settled`/`Defaulted`/`Forfeited`/`Cancelled`, cross-referenced against the off-chain reputation consequences
- **Parametric cover**: [`docs/parametric-cover.md`](./docs/parametric-cover.md) — who `contracts/cover` pays, its limits, and how `lock` activates it
- **Events**: [`docs/events.md`](./docs/events.md) — every event's topic layout, data fields, emitting calls, the RPC `getEvents` filter for each, and how `contracts/escrow/events.snapshot` pins the serialized shape in CI
- **Dispute stalling**: [`docs/dispute-stalling.md`](./docs/dispute-stalling.md) — whether a losing party gains by flagging a spurious dispute, and why unanimous resolution is not a deterrent
- **Race exposure**: [`docs/dispute-frontrunning.md`](./docs/dispute-frontrunning.md) — the deadline races around `flag_dispute`, `confirm_delivery`, the expiry sweeps, and one-shot FX resolution
- **Griefing by inaction**: [`docs/griefing-and-inaction.md`](./docs/griefing-and-inaction.md) — who can unstick each required action, and the one state where funds are genuinely stranded
- **Downstream contract example**: [`examples/escrow-reader/`](./examples/escrow-reader/) — a minimal contract that imports the escrow's built WASM with `soroban_sdk::contractimport!` and reads `get_status`/`get_commitment` across the boundary, with a test that registers both; its README explains why the WASM, not the rlib, is the supported integration pattern
- **Resource-cost trend**: [docs/cost-trend/](./docs/cost-trend/index.html) — per-method CPU, memory and fee estimates appended on every push to `main`; live chart at <https://agrisettle.github.io/HarvestLock-Contracts/cost-trend/>
- **TypeScript SDK**: [`docs/sdk.md`](./docs/sdk.md) — `@agrisettle/harvestlock-sdk`: typed client, multi-party auth helpers, error glossary mapping and `schema_version` view decoding; see [`bindings/typescript/`](./bindings/typescript/) for the generated bindings
- **TypeScript bindings**: [`bindings/typescript/`](./bindings/typescript/) — generated by [`scripts/gen-bindings.sh`](./scripts/gen-bindings.sh) from the current WASM (`.wasm-sha256` inside records which build); see [`docs/ts-bindings-comparison.md`](./docs/ts-bindings-comparison.md) for the byte-level comparison against the `HarvestLock` app's hand-built ScVal encoders and the adoption recommendation
- **Test assets & trustlines**: [`scripts/test-asset.sh`](./scripts/test-asset.sh) issues a test classic asset, deploys its SAC, sets up trustlines, and mints initial tokens; see [`docs/trustline-prerequisites.md`](./docs/trustline-prerequisites.md) for the per-role trustline prerequisites when settling in an issued asset
- **Contributing**: [`CONTRIBUTING.md`](./CONTRIBUTING.md) here is a pointer, not a separate guide — see [`HarvestLock`](https://github.com/Agrisettle/HarvestLock)'s [`CONTRIBUTING.md`](https://github.com/Agrisettle/HarvestLock/blob/main/CONTRIBUTING.md) for the real one, shared across every repo under this org
- **Security**: [`SECURITY.md`](./SECURITY.md) — report vulnerabilities privately, especially anything in this contract
- **Org**: [Agrisettle](https://github.com/Agrisettle) ([LinkedIn](https://www.linkedin.com/company/agrisettle))

<a href="https://github.com/Agrisettle"><img src="./docs/wordmark-agrisettle.png" alt="Agrisettle" width="360" /></a>

## License

Apache-2.0 — see [`LICENSE`](./LICENSE).
