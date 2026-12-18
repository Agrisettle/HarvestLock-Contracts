#!/usr/bin/env python3
"""Record the live state of the keeper's commitments as notebook fixtures.

    python record_fixtures.py                       # tools/ttl-keeper/contracts.testnet.txt
    python record_fixtures.py C... C...             # these contracts

Reads each commitment's ``get_commitment_view`` and ``available_actions``
through the generated bindings (read-only simulations: nothing is signed or
spent) and writes ``fixtures/testnet-commitments.json``. The notebook runs on
that file, so CI never needs the network.
"""

from __future__ import annotations

import json
import sys
from datetime import datetime, timezone
from pathlib import Path

from stellar_sdk import SorobanServer

from harvestlock_data import FIXTURES, TESTNET_PASSPHRASE, TESTNET_RPC, read_commitment
from harvestlock_escrow.bindings import Client

KEEPER_LIST = Path(__file__).resolve().parents[2] / "tools" / "ttl-keeper" / "contracts.testnet.txt"


def contract_ids(argv: list[str]) -> list[str]:
    if argv:
        return argv
    lines = (line.split("#", 1)[0].strip() for line in KEEPER_LIST.read_text(encoding="utf-8").splitlines())
    return [line for line in lines if line]


def main(argv: list[str]) -> int:
    rpc_url = TESTNET_RPC
    latest = SorobanServer(rpc_url).get_latest_ledger()
    recorded = []
    for contract_id in contract_ids(argv):
        client = Client(contract_id, rpc_url, TESTNET_PASSPHRASE)
        try:
            recorded.append({"contract_id": contract_id, **read_commitment(client)})
            print(f"recorded {contract_id}: {recorded[-1]['view']['status']}")
        except Exception as error:  # noqa: BLE001 - say which one failed and carry on
            print(f"skipped {contract_id}: {error}", file=sys.stderr)

    if not recorded:
        print("nothing recorded", file=sys.stderr)
        return 1
    FIXTURES.parent.mkdir(parents=True, exist_ok=True)
    FIXTURES.write_text(
        json.dumps(
            {
                "network": "testnet",
                "rpc_url": rpc_url,
                "recorded_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
                "latest_ledger": latest.sequence,
                "commitments": recorded,
            },
            indent=1,
            sort_keys=True,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"wrote {len(recorded)} commitment(s) to {FIXTURES}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
