# TypeScript SDK — `@agrisettle/harvestlock-sdk` (#482)

The SDK lives in [`bindings/typescript/`](../bindings/typescript/) and is built
from the generated escrow bindings. It ships:

- the generated contract spec and typed `Client` (`@agrisettle/harvestlock-sdk/bindings`),
- `createHarvestLockClient(options)` for a typed client directly,
- `createHarvestLockSdk(options)` with high-level multi-party auth helpers:
  `authorizeCancel`, `authorizeReassignBuyer`, `authorizeResolveDispute`,
- `signMultiPartyAuth(tx, signers)` and `expectedSigners(...)` for custom flows,
- `decodeContractError(error)` / `errorName(code)` mapping contract error
  discriminants to their names and glossary links,
- `decodeCommitmentView(view)` which rejects a `schema_version` newer than the
  SDK understands (`SUPPORTED_VIEW_SCHEMAS = [3]`).

## Install

```sh
npm install @agrisettle/harvestlock-sdk
```

## Quick start

```ts
import { createHarvestLockSdk } from "@agrisettle/harvestlock-sdk";

const sdk = createHarvestLockSdk({
  contractId: process.env.CONTRACT_ID!,
  rpcUrl: "https://soroban-testnet.stellar.org",
  networkPassphrase: "Test SDF Network ; September 2015",
  publicKey: invoker.address,
  signTransaction: invoker.keypair,
});

// Decode the versioned view; throws on an unknown schema_version.
const view = await sdk.getCommitmentView();

// Collect both signatures for cancel (deduplicated by require_once_each).
const cancelTx = await sdk.client.cancel();
await signMultiPartyAuth(cancelTx, [
  { address: buyer.address, signAuthEntry: buyer.keypair },
  { address: cooperative.address, signAuthEntry: cooperative.keypair },
]);
await cancelTx.signAndSend();
```

For the full runnable multi-party flow, see
[`examples/ts/cancel-multiparty.ts`](../examples/ts/cancel-multiparty.ts),
which now imports `createHarvestLockClient` from this SDK.

## Error handling

```ts
import { decodeContractError } from "@agrisettle/harvestlock-sdk";

try {
  await sdk.client.lock();
} catch (error) {
  const info = decodeContractError(error);
  if (info) console.error(`${info.name}: ${info.glossary}`);
}
```

`decodeContractError` understands the common SDK/RPC error shapes and the
`Error(Contract, #N)` message text. The glossary entry links to
[`docs/glossary.md`](./glossary.md).

## Publishing

[`.github/workflows/publish-sdk.yml`](../.github/workflows/publish-sdk.yml)
publishes the package with npm provenance on a release tag (`v*`) or manual
dispatch. It requires an `NPM_TOKEN` repository secret. The package manifest
sets `publishConfig.provenance: true`.
