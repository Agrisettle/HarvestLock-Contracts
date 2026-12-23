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

# Releases and verifying a deployment

## What a release produces

Pushing an `escrow-vX.Y.Z` tag ([versioning.md](./versioning.md)) runs
`.github/workflows/release.yml`, which publishes a GitHub release holding:

| Asset | Contents |
| --- | --- |
| `harvestlock_escrow.wasm`, `harvestlock_factory.wasm` | Built with the toolchain in `rust-toolchain.toml` and a pinned Stellar CLI; built twice and required to match |
| `deployments-manifest.json` | The tag, the commit and each WASM's SHA-256 (the network's WASM hash) |

All three carry a GitHub artifact attestation (SLSA build provenance).

```bash
gh attestation verify harvestlock_escrow.wasm --repo Agrisettle/HarvestLock-Contracts
```

Upload the release's WASM to a network. Do not rebuild it locally: a rebuild
on a different platform is not guaranteed to produce the same hash.

## Verifying a deployed contract

```bash
scripts/verify-deployment.sh <contract-id> --network testnet
```

The script fetches the WASM the contract runs, prints its hash and checks that
those exact bytes have an attestation from this repository's release workflow.
It exits 0 when verified, 1 when not, and 2 if it could not fetch.

Instances deployed before the first attested release have no attestation and
report "NOT VERIFIED". Their hashes are recorded in
[CHANGELOG.md](../CHANGELOG.md).

## The escrow has no upgrade function

`scripts/check-no-upgrade.py` reads the escrow WASM's import table and fails if
it imports the host function that replaces a contract's own code
(`update_current_contract_wasm`). The release workflow runs it on every build,
and `contracts/escrow/tests/no_upgrade.rs` pins the exported interface. A
commitment moves to new code only through `migrate_to`, which needs the
signature of every party ([migration-runbook.md](./migration-runbook.md)).

## Size budget

The network refuses an uploaded contract above `contract_max_size_bytes`
(131 072 bytes on testnet at protocol 30; read it from the ledger's
`CONFIG_SETTING_CONTRACT_MAX_SIZE_BYTES` entry). The release workflow fails
above that. The escrow is close to it, and most of its size is not code: the
**doc comments on public items are compiled into the contract spec**
(about 75 KB of a 126 KB build before migration was added). Rationale that
readers need but clients do not belongs in ordinary `//` comments; keep the
`///` on a public item to a short summary.
