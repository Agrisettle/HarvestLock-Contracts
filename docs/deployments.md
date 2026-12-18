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
