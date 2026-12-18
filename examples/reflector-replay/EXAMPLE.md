# Read two Reflector feeds through HarvestLock escrow

The [test](tests/feeds.rs) deploys two local copies of the escrow Wasm built
from this checkout. Each calls `initialize`, reads the configuration back,
then asks `oracle_rate` for the latest price. Kanatoko replays both calls
on the same [Testnet ledger 6,304,213](https://horizon-testnet.stellar.org/ledgers/6304213).

| Commitment | Reflector argument | Raw price | Decimals |
| --- | --- | ---: | ---: |
| Fiat | `Other(EUR)` | 107110000000000 | 14 |
| Stellar DEX | `Stellar(CAWH…KQOR)` | 46507710525 | 14 |

Both timestamps are 1797544500, 219 seconds before the ledger closed.
The configured maximum age is 300 seconds. The fiat example checks EUR
only. It makes no claim about NGN coverage. The accounts and authorization
are local. This test stops before funding or settlement.

## Run from the repository root

```sh
stellar contract build --locked
cd examples/reflector-replay
cargo fetch --locked
cargo test --locked --offline --test feeds -- --nocapture
```

The example has its own Cargo workspace. The test imports the local Wasm
and uses Kanatoko's `.offline()` mode. No RPC, wallet or deployment is
needed for replay.

The current escrow Wasm exceeds the SDK's 128 KiB code entry limit.
This replay allows 256 KiB for the code entry because the host checks its
size on reads too. It raises the write budget to 256 KiB only during local
deployment and restores the default before `initialize`. A passing replay
does not establish that the Wasm fits a network deployment.

## Snapshot

[The fixture](reflector-6304213.json) was captured with Kanatoko 30.1.1
using read-only Testnet RPC. It includes both oracle instances and the
same [Reflector Wasm](../../contracts/escrow/tests/wasm/README.md)
already pinned in the escrow tests. Five keys were absent at capture.
The final replay read zero keys from RPC.

- Ledger hash `3bbb4773bfafe1ae80a231223a9dfe1ba0c4eb6cb3eb8d5f0f8b78facacf8d06`
- Fixture SHA-256 `a6efebf9ed424bb7ae73b81ebd593f4e857c8670ba6fee832c0d9d8d4e5de136`
