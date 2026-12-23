# HarvestLock TTL keeper

`ttl-keeper.ts` checks the persistent contract-instance and Wasm-code entries
for a list of Soroban contract IDs. It uses `getLedgerEntries` to read each
entry's `liveUntilLedgerSeq`. Contracts with either entry below the threshold
are extended with `stellar contract extend` and read again to confirm that both
entries moved forward.

The tool is intentionally not a contract call: RPC reads do not extend TTL.
Real runs therefore require a funded Stellar CLI identity.

## Install

From this directory:

```sh
npm install
```

Node.js 18 or newer is required. The package uses the Stellar SDK for XDR and
RPC handling; the `stellar` CLI is still required for a real run.

## Dry run

Pass IDs directly, or put one ID per line in a file. Blank lines and `#`
comments in the file are ignored.

```sh
npx tsx ttl-keeper.ts --dry-run \
  C...first-contract \
  C...second-contract

npx tsx ttl-keeper.ts --dry-run --file contracts.txt
```

The default RPC endpoint is Stellar testnet. Override it with
`--rpc-url` or `STELLAR_RPC_URL`. The default threshold is 100,000 ledgers.

## Real run

Use a funded CLI identity as `STELLAR_SOURCE`; do not put its secret key in
the contract list or in source control.

```sh
$env:STELLAR_SOURCE = "ttl-keeper"
npx tsx ttl-keeper.ts --file contracts.txt \
  --threshold 100000 \
  --ledgers-to-extend 500000
```

On POSIX shells, use `export STELLAR_SOURCE=ttl-keeper` instead. The tool
passes `--source`, `--network testnet`, `--durability persistent`, and the
configured `--ledgers-to-extend` to the CLI. Set `STELLAR_NETWORK` when using
a configured network other than testnet.

The command exits non-zero if an ID cannot be read, an extension command
fails, or the post-extension read does not show both entries increasing.
`--dry-run` never invokes the CLI.

## Running it on a schedule

[`.github/workflows/ttl-keeper.yml`](../../.github/workflows/ttl-keeper.yml)
runs the keeper every day at 05:17 UTC against the commitments in
[`contracts.testnet.txt`](contracts.testnet.txt), and on demand from the
Actions tab ("Run workflow"; tick *dry run* to read TTLs without submitting
anything). Daily is well inside the margin: with the defaults an entry is
extended once it has less than 100,000 ledgers (about 5.8 days) left, and each
extension adds 500,000 (about 29 days).

To make it live, add repository secrets:

| Secret | Purpose |
| --- | --- |
| `TTL_KEEPER_SECRET` | Secret key (`S...`) of a funded testnet account. It pays for the extensions. Fund it at friendbot. |
| `TTL_ALERT_WEBHOOK` | Optional. A Slack-compatible incoming-webhook URL, in addition to the issue. |

Without `TTL_KEEPER_SECRET` the run is read-only, and any entry close to expiry
alerts, since nothing is keeping it alive.

Add a commitment by adding its contract ID to `contracts.testnet.txt`. Only
escrow commitments belong there.

### What raises an alert

An alert means a person has to act. The keeper raises one when an entry is
within `--alert-days` of expiry (default 3, i.e. 51,840 ledgers) and:

- **`extension_failed`**: it tried to extend it and could not, or the extension
  did not move both persistent entries;
- **`not_extended`**: nothing extended it (a dry run, or no key configured);

or when the contract is **`unreadable`**, which is what an archived contract
looks like from outside. A failed extension with plenty of life left fails the
run (exit 1) but does not alert.

Alerts go to a GitHub issue labelled `ttl-alert` ("TTL keeper: commitments at
risk of archival"). There is only ever one open: a run that is still failing
comments on it instead of opening another, and the first healthy run comments
and closes it. With `TTL_ALERT_WEBHOOK` set, the same text is also posted
there. If a configured channel cannot be reached, the run fails: an alert that
did not arrive must not look like one that did.

```sh
# the same run, by hand
npx tsx ttl-keeper.ts --file contracts.testnet.txt --alert-days 3 \
  --report ttl-report.json --alert --dry-run
```

`--report FILE` writes every contract's outcome (`ok`, `extended`,
`would-extend`, `extension-failed`, `unreadable`), its TTLs before and after,
and any error as JSON; the workflow keeps it as a run artifact.

### Extending without the Stellar CLI

`--secret-env NAME` extends through the SDK (an `ExtendFootprintTtl` over the
instance and Wasm-code entries), signing with the secret key in `$NAME`. The
workflow uses this, so CI needs no CLI install. `--source` (the Stellar CLI
path described above) still works.

## What it cannot do

**It cannot revive an archived entry.** Extending needs the entry to be live. A
commitment whose TTL has reached 0 has to be *restored* first (a
`RestoreFootprint` transaction, e.g. `stellar contract restore`), then it can be
kept alive. The keeper's job is to make sure it never gets there, and to say so
loudly when it does: such an entry shows as "TTL is 0: expired or archived" in
the alert. Restoring automatically is a possible follow-up.

## Tests

```sh
npm test
```

`keeper-alerts.test.ts` covers the failure path against a nearly expired
fixture: an RPC double whose entries have about an hour left and whose
extension fails, asserting the alert, the issue created (or commented on, or
closed), and the exit status. The ledger entries are doubles, so also run the
keeper read-only against the real list before relying on it:

```sh
npx tsx ttl-keeper.ts --dry-run --file contracts.testnet.txt
```
