# Deployments

The record an auditor and an operator both rely on: the identity of the audited
build (its WASM SHA-256 and the toolchain that produced it) and the on-chain
deployments of that build. Pairs with [`audit-scope.md`](audit-scope.md), which
pins the source. Closes audit-readiness rows 5.3 (WASM hash) and, with
`audit-scope.md`, 5.6 (commit SHA); advances 5.1 (addresses).

## Audited build

The canonical identity of a released version is the SHA-256 of its WASM, not a
tag or a branch name (`docs/versioning.md` §1). The toolchain is pinned in
`rust-toolchain.toml` precisely so this hash is reproducible.

| | |
| --- | --- |
| Contract | `harvestlock-escrow` |
| Artifact | `target/wasm32v1-none/release/harvestlock_escrow.wasm` |
| **SHA-256** | recorded by the `build-wasm` CI job on the audited commit — the escrow source on `main` is still advancing, so the canonical value is captured at merge, not pinned here (the build is reproducible: see below) |
| Size | reported alongside the hash by the same job |
| `rustc` | 1.97.1 (pinned, `rust-toolchain.toml`) |
| `stellar-cli` | 30.1.0 |
| `soroban-sdk` | 30.0.0 (pinned in `Cargo.lock`) |
| Source | branch `harvestlock-audit-verification`, base parent `7e239fe02a1e8fbf8bf3c00635298102d9f341d8` |

Reproduce it:

```sh
stellar contract build --locked
sha256sum target/wasm32v1-none/release/harvestlock_escrow.wasm
```

The build embeds **no host-specific paths** — `--remap-path-prefix` and
soroban-sdk's spec-shaking strip the registry and crate paths — so the hash is
identical on any machine running the pinned toolchain. The `build-wasm` job in
`.github/workflows/test.yml` enforces this on every push: it builds once, wipes
`target/`, builds again from clean, and fails unless the two hashes match.

> **On merge, re-record this hash and the exact merge commit SHA.** The hash
> above is for the branch at the time of this PR; the merge commit is the
> revision auditors should pin (`audit-scope.md`).

### Factory

`stellar contract build` also produces `harvestlock_factory.wasm` from
`contracts/factory`; its hash is recorded by the same CI job. The factory is in
audit scope (`audit-scope.md`) but is not yet deployed.

## On-chain deployments

No instance of this build has been deployed to a public network yet. The audit
engagement is being prepared against the source and the reproducible WASM above;
addresses are filled in here as deployments happen, so an auditor can confirm
that a live contract runs exactly the audited bytes.

| Network | Contract | Contract address | Deploy tx | Deployer | WASM SHA-256 |
| --- | --- | --- | --- | --- | --- |
| Testnet | escrow | _pending deployment_ | _pending_ | _pending_ | _recorded on deployment_ |
| Testnet | factory | _pending deployment_ | _pending_ | _pending_ | _pending_ |
| Mainnet | escrow | _not deployed_ | — | — | — |
| Mainnet | factory | _not deployed_ | — | — | — |

When recording a deployment, confirm the deployed hash matches the audited hash
above before filling the row — a mismatch means the live contract is **not** the
audited build. The deploy/upgrade procedure is in
[`migration-runbook.md`](migration-runbook.md).
