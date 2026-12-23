"""Writes portfolio.ipynb. Edit the cells here, run this, commit the notebook.

Keeping the cells in a script keeps the notebook's diff readable; the notebook
is the artefact people open and CI runs.
"""

import nbformat as nbf

nb = nbf.v4.new_notebook()
nb.metadata["kernelspec"] = {"display_name": "Python 3", "language": "python", "name": "python3"}

cells = []
md = lambda s: cells.append(nbf.v4.new_markdown_cell(s.strip("\n")))
code = lambda s: cells.append(nbf.v4.new_code_cell(s.strip("\n")))

md("""
# HarvestLock portfolio: exposure and outcomes

How much money is committed, how much has been advanced before delivery, and
how commitments end, across a set of HarvestLock commitments on Stellar testnet.

It reads the contract's own read model (`get_commitment_view` and
`available_actions`) through the generated Python bindings in
`harvestlock_escrow`. By default it runs on **recorded fixtures**
(`fixtures/testnet-commitments.json`), so it needs no network and runs the same
every time, including in CI. Set `LIVE = True` below to read the chain instead.

> **Read the numbers as a demonstration.** The recorded commitments are the
> repository's own walk-through deployments: one happy path, one buyer default,
> one seller non-delivery, one left open. The outcome mix says nothing about how
> real commitments end; point `LIVE` at real ones to learn that.
>
> Exposure here is a *model* computed from each commitment's terms and status
> under the contract's rules. It is not an audit of token balances.
""")

code("""
from datetime import datetime, timezone

from harvestlock_data import (
    OUTCOME, TERMINAL, deadline_of, exposure, format_amount, load_fixtures, portfolio,
)

LIVE = False   # True: read the commitments from testnet instead of the recorded file
""")

md("## The commitments")

code("""
if LIVE:
    from record_fixtures import contract_ids
    from harvestlock_data import TESTNET_PASSPHRASE, TESTNET_RPC, read_commitment
    from harvestlock_escrow.bindings import Client

    commitments = []
    for contract_id in contract_ids([]):
        try:
            commitments.append({"contract_id": contract_id, **read_commitment(Client(contract_id, TESTNET_RPC, TESTNET_PASSPHRASE))})
        except Exception as error:  # an older deployment without the view
            print("skipped", contract_id[:8], error)
    source = "live testnet"
else:
    data = load_fixtures()
    commitments = data["commitments"]
    source = f"recorded {data['recorded_at']} (ledger {data['latest_ledger']})"

print(f"{len(commitments)} commitments, {source}")
for c in commitments:
    v = c["view"]
    e = exposure(v)
    print(f"{c['contract_id'][:8]}…  {v['status']:<17} committed {format_amount(e['committed']):>14}  "
          f"{OUTCOME.get(v['status'], 'open')}")
""")

md("""
## Exposure by token

Amounts are in the settlement token's smallest unit and are exact integers
(an `i128` does not fit a float). All of these use a 7-decimal token, so they
print with seven decimals.

* **committed**: the agreed total.
* **funded**: what the buyer has put into escrow.
* **advanced**: tranches the cooperative has already claimed. It has left escrow
  before delivery, so it is the funder's money at risk on the cooperative performing.
* **in escrow**: still held by the contract.
""")

code("""
p = portfolio(commitments)

print(f"{'token':<10} {'n':>3} {'committed':>16} {'funded':>16} {'advanced':>16} {'in escrow':>16}")
for token, row in p["by_token"].items():
    print(f"{token[:8]}…  {row['commitments']:>3} {format_amount(row['committed']):>16} "
          f"{format_amount(row['funded']):>16} {format_amount(row['advanced']):>16} {format_amount(row['in_escrow']):>16}")

# The roll-up must account for every commitment and every unit.
assert sum(r["commitments"] for r in p["by_token"].values()) == len(commitments)
assert sum(p["by_status"].values()) == len(commitments)
for row in p["by_token"].values():
    assert row["funded"] >= row["advanced"] + row["in_escrow"] - 0, "funded covers what is out and what is held"
""")

md("""
## How commitments end

Terminal statuses are `Settled` (delivered and paid), `Cancelled`, and the two
failures: `Defaulted` (the buyer did not fund) and `Forfeited` (the seller did
not deliver). Anything else is still open.
""")

code("""
outcomes = p["outcomes"]
for name in ("settled", "failed", "cancelled", "open"):
    print(f"{name:<10} {outcomes.get(name, 0)}")

decided = outcomes.get("settled", 0) + outcomes.get("failed", 0)
if decided:
    rate = outcomes.get("settled", 0) / decided
    print(f"\\nof the {decided} that reached a verdict, {rate:.0%} settled and {1 - rate:.0%} failed")
    assert 0.0 <= rate <= 1.0

print("\\nby status:", dict(sorted(p["by_status"].items())))
assert set(p["outcomes"]) <= {"settled", "failed", "cancelled", "open"}
""")

md("""
## What can be done to the open ones

`available_actions` is the contract's own answer to "who can call what, and by
when", so it is a direct list of the live obligations and deadlines.
""")

code("""
now = datetime.now(timezone.utc)
open_ones = [c for c in commitments if c["view"]["status"] not in TERMINAL]
print(f"{len(open_ones)} open commitment(s)\\n")
for c in open_ones:
    print(c["contract_id"][:8] + "…", c["view"]["status"])
    for a in c["actions"]:
        kind, at = deadline_of(a)
        when = "no deadline" if at is None else f"{kind} {datetime.fromtimestamp(at, timezone.utc):%Y-%m-%d %H:%M} UTC"
        print(f"   {a['function']:<24} {a['auth']:<30} {when}")
    assert all(a["function"] for a in c["actions"])
""")

nb.cells = cells
nbf.write(nb, "portfolio.ipynb")
print("wrote portfolio.ipynb with", len(cells), "cells")
