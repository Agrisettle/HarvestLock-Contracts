# `model-ts` — independent escrow state-machine model (#475)

An independent re-implementation of the HarvestLock escrow state machine in
TypeScript, derived from [`docs/0002-interface-spec.md`](../../docs/0002-interface-spec.md)
rather than from the Rust contract. Its purpose is **differential testing**: the
in-repo `tests/state_machine_model.rs` is written by the same people, in the same
language, as the contract, so a shared misreading of the spec passes both. A
second model in a different language, derived straight from the spec, breaks that
symmetry — when the two disagree, exactly one of {model, contract, spec} is wrong.

## Layout

| Path | What | Validated? |
| --- | --- | --- |
| `src/model.ts` | Pure state machine: statuses, transitions, deadline/auth guards, a token ledger, terminal detection, conservation invariant. | ✅ yes |
| `test/model.test.ts` | `node:test` unit + randomized-walk tests for the model. | ✅ yes — run on every push |
| `harness/differential.ts` | Drives the same action sequence through the model **and** a deployed contract over RPC and asserts they agree. | ⚠️ **not yet run against a live contract** |

## Running the model tests

Requires **Node ≥ 22.18** (where native TypeScript type-stripping and `.ts` ESM
imports are on by default; CI pins **24.x**). No build step, no `tsc`, no
dependencies. Verified locally on Node 26.

```bash
node --test "tools/model-ts/test/**/*.ts"
```

All 12 suites pass locally. These are the authoritative, validated part of #475.

## Running the differential harness

> ⚠️ **This has not been executed yet.** The authoring environment had no Stellar
> network (no Docker, no quickstart, no `stellar` CLI), so `harness/differential.ts`
> was written blind from the interface spec. The contract method names and the
> status/ledger decoding are a first draft that the first green nightly run is
> expected to correct. Do not treat a passing model test suite as evidence the
> harness works.

It is wired for the nightly CI job (`.github/workflows/model-nightly.yml`), which
starts a `stellar/quickstart` container, deploys the escrow with short time
windows, funds buyer/cooperative/operator accounts, and runs:

```bash
cd tools/model-ts
npm ci
RPC_URL=http://localhost:8000/soroban/rpc \
NETWORK_PASSPHRASE="Standalone Network ; February 2017" \
CONTRACT_ID=<deployed id> \
BUYER_SECRET=... COOP_SECRET=... OPERATOR_SECRET=... \
npm run harness
```

With no env vars set, the harness test **skips** (it does not fail), so it is safe
to include in any run.
