# harvestlock

A command-line tool for the people around a HarvestLock commitment: the
buyer, the cooperative, the warehouse operator, and the operators and auditors
who watch one. It answers the questions that otherwise need a web app: what
state is it in, what can I do now, and then builds, signs and submits that
action.

```text
harvestlock inspect  [CONTRACT_ID]    the commitment: status, parties, terms, funding
harvestlock actions  [CONTRACT_ID]    what can be done now, by whom, by when
harvestlock timeline [CONTRACT_ID]    the commitment's events, in ledger order
harvestlock build METHOD ...          build + simulate a call; prints unsigned XDR
harvestlock sign [XDR] --signer SPEC  sign a transaction
harvestlock submit [XDR]              send it and wait for the result
```

The full reference is the manual page, [`man/harvestlock.1`](man/harvestlock.1):

```sh
man -l man/harvestlock.1          # from this directory
man harvestlock                   # once installed (see below)
harvestlock --help                # the same options, summarised
```

## Install

Node.js 20 or newer.

```sh
cd tools/harvestlock-cli
npm install
npm pack                          # builds dist/ and writes harvestlock-cli-0.1.0.tgz
npm install -g ./harvestlock-cli-0.1.0.tgz
harvestlock --version
```

`npm install -g` links the `harvestlock` binary onto your `PATH`. To run it
from a checkout without installing: `npx tsx src/bin.ts <command>`.

## A first look

```sh
harvestlock inspect CDZZXVGUCLBUTE3WDD6TF2NXPTBPOYTVPPBBIZMSPVIQLUG226XJ4PAN
harvestlock actions CDZZXVGUCLBUTE3WDD6TF2NXPTBPOYTVPPBBIZMSPVIQLUG226XJ4PAN
```

Networks: `--network testnet` (the default), `futurenet`, `standalone` (a local
quickstart node), `mainnet` (bring your own `--rpc-url`), or any name with
`--rpc-url` and `--passphrase`.

## Acting on a commitment

```sh
export BUYER_SECRET=S...                 # never pass a secret as an argument

harvestlock build lock -c CDZZ...PAN --source G...BUYER \
  | harvestlock sign --signer env:BUYER_SECRET \
  | harvestlock submit
```

`build` warns, on standard error, when the method is not in `available_actions`
for the commitment's current state, before the transaction fails for that
reason.

### Signers

| `--signer` | Key lives | Notes |
| --- | --- | --- |
| `env:NAME` | the environment variable `NAME` | signed in this process |
| `key:NAME` | a Stellar CLI identity, including the OS keychain | handed to `stellar tx sign --sign-with-key` |
| `ledger` | a Ledger device | handed to `stellar tx sign --sign-with-ledger` |

`key:` and `ledger` need the [Stellar CLI](https://github.com/stellar/stellar-cli)
on the `PATH` (or `--stellar-bin`). The key never enters this process.

### Several parties

Some actions need more than one signature (`reassign_buyer` needs the buyer,
the cooperative and the incoming buyer; `initialize` needs all three parties).
After simulation the transaction holds an authorization entry per party other
than the source account. Each party runs `sign` once, signing only their own
entry; **the source account signs last**, because its envelope signature
covers the entries. A key that has nothing to sign in the transaction is
refused rather than silently ignored.

## Tests

```sh
npm test                          # unit tests; no network
npm run typecheck
HARVESTLOCK_LIVE=1 npm run test:live   # read-only smoke test of a real testnet commitment
```

`test:live` reads a commitment that is deployed on public testnet and checks
that `inspect`, `actions` and `timeline` produce well-formed output. It spends
nothing and signs nothing.

### End-to-end, against a local network

`test/e2e.test.ts` deploys a fresh escrow and drives it through the CLI: a
three-party `initialize` (the cooperative and the warehouse sign their own
authorization entries, the buyer signs the envelope last), `lock`, and the read
commands between them.

```sh
stellar contract build                                  # from the repository root
docker run --rm -p 8000:8000 stellar/quickstart --local --enable rpc
cd tools/harvestlock-cli
HARVESTLOCK_E2E=1 npm run test:e2e
```

It defaults to the local `standalone` network. It was written against a
contract that it adapts to (it reads the deployed spec to learn the shape of
`initialize`), and it has **not** been run to completion on public testnet:
at the fee rates there in December 2026 the contract's own TTL extension makes
`initialize` cost more than a transaction's 32-bit fee field can hold, so the
run stops at `build initialize` with that error. `soroban-sdk` also refuses a
plain `cargo build` of a contract; use `stellar contract build`.

## Limits worth knowing

- `timeline` reads what Soroban RPC still retains (about seven days). Older
  history needs an indexer ([`tools/indexer`](../indexer)).
- `key:` and `ledger` signing is delegated to the Stellar CLI; this tool's own
  tests cover the arguments it passes, not a physical device.
- `submit` waits `--wait` seconds (default 30). If the transaction has not
  landed by then it prints the hash and exits 0; it may still land.
