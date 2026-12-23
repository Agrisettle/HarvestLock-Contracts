"""Reading HarvestLock commitments for analysis.

Thin helpers over the generated bindings in ``harvestlock_escrow`` (see
README.md): turn what the typed client returns into plain dictionaries,
read a commitment's view and available actions, and compute a funder's
exposure and the outcomes across a set of commitments.

Nothing here signs or submits anything. Every call is a read-only simulation.
"""

from __future__ import annotations

import json
from enum import Enum
from pathlib import Path
from typing import Any, Iterable

TESTNET_RPC = "https://soroban-testnet.stellar.org"
TESTNET_PASSPHRASE = "Test SDF Network ; September 2015"

#: Where a commitment can no longer move: money has been paid out for good.
TERMINAL = {"Settled", "SettledBySplit", "Cancelled", "Defaulted", "Forfeited"}

#: How each terminal status reads for a portfolio.
OUTCOME = {
    "Settled": "settled",
    "SettledBySplit": "settled",
    "Cancelled": "cancelled",
    "Defaulted": "failed",
    "Forfeited": "failed",
}


def to_plain(value: Any) -> Any:
    """Turn a generated-bindings value into plain JSON-compatible data.

    The bindings model a Rust enum as a small class with a ``kind`` (and a
    payload when the variant carries one). A unit variant becomes its name; one
    with a payload becomes ``{name: payload}``. Amounts stay Python ints, which
    are exact however large (an i128 does not fit a float).
    """
    # Imported here so the pure-data helpers below work without the SDK.
    try:
        from stellar_sdk import Address
    except ImportError:  # pragma: no cover
        Address = ()  # type: ignore[assignment]

    if isinstance(value, Enum):
        return value.value
    if isinstance(value, (bool, int, float, str)) or value is None:
        return value
    if isinstance(value, bytes):
        return value.hex()
    if Address and isinstance(value, Address):
        return value.address
    if isinstance(value, (list, tuple)):
        return [to_plain(v) for v in value]
    if isinstance(value, dict):
        return {str(k): to_plain(v) for k, v in value.items()}
    if hasattr(value, "__dict__"):
        fields = {k: to_plain(v) for k, v in vars(value).items() if not k.startswith("_")}
        if "kind" in fields:
            payload = {k: v for k, v in fields.items() if k != "kind" and v is not None}
            return fields["kind"] if not payload else {fields["kind"]: payload}
        return fields
    return str(value)


def deadline_of(action: dict) -> tuple[str, int | None]:
    """``("none"|"inclusive"|"exclusive", timestamp)`` for one available action."""
    deadline = action["deadline"]
    if isinstance(deadline, dict):
        kind, payload = next(iter(deadline.items()))
        at = payload.get("inclusive", payload.get("exclusive"))
        return kind.lower(), at
    return "none", None


def read_commitment(client: Any) -> dict:
    """The view and the available actions of one commitment, as plain data.

    ``client`` is a ``harvestlock_escrow.Client``. Both calls are simulated; the
    default source is the all-zero account, which needs no funds and signs
    nothing.
    """
    view = to_plain(client.get_commitment_view().result())
    actions = [
        {"function": a["function"], "auth": a["auth"], "deadline": a["deadline"]}
        for a in to_plain(client.available_actions().result())
    ]
    return {"view": view, "actions": actions}


# ---------------------------------------------------------------------------
# Fixtures
# ---------------------------------------------------------------------------

FIXTURES = Path(__file__).parent / "fixtures" / "testnet-commitments.json"


def load_fixtures(path: Path | str = FIXTURES) -> dict:
    """The recorded commitments: ``{"recorded_at", "network", "commitments": [...]}``."""
    return json.loads(Path(path).read_text(encoding="utf-8"))


# ---------------------------------------------------------------------------
# Exposure and outcomes
#
# Derived from a commitment's view alone, not from token balances, so they are a
# model of where the money should be given the contract's rules, not an audit of
# where it is.
# ---------------------------------------------------------------------------

BPS = 10_000


def _share(total: int, bps: int) -> int:
    return total * bps // BPS


def exposure(view: dict) -> dict:
    """Where one commitment's money stands, in the settlement token's smallest unit.

    * ``committed``: the agreed ``total_amount``.
    * ``funded``: what the buyer has put into escrow. Nothing in ``Draft``; the
      deposit (``advance1_bps + advance2_bps`` of the total) once locked; the
      whole amount once the remainder is funded.
    * ``advanced``: tranches the cooperative has already claimed. This has left
      escrow *before* delivery, so it is the funder's money at risk on the
      cooperative performing.
    * ``in_escrow``: still held by the contract.

    A terminal commitment has paid everything out, so nothing is held or at
    risk in it any more.
    """
    status = view["status"]
    terms = view["terms"]
    total = int(terms["total_amount"])
    a1 = _share(total, int(terms["advance1_bps"]))
    a2 = _share(total, int(terms["advance2_bps"]))

    if status == "Draft":
        funded = 0
    elif view["funding"]["remainder_funded"]:
        funded = total
    else:
        funded = a1 + a2

    advanced = (a1 if view["tranches"]["advance1"]["claimed"] else 0) + (
        a2 if view["tranches"]["advance2"]["claimed"] else 0
    )
    if status in TERMINAL:
        return {"committed": total, "funded": funded, "advanced": 0, "in_escrow": 0, "terminal": True}
    return {
        "committed": total,
        "funded": funded,
        "advanced": advanced,
        "in_escrow": funded - advanced,
        "terminal": False,
    }


def portfolio(commitments: Iterable[dict]) -> dict:
    """Roll a set of recorded commitments up by token, and tally outcomes."""
    by_token: dict[str, dict[str, int]] = {}
    outcomes: dict[str, int] = {}
    by_status: dict[str, int] = {}
    for c in commitments:
        view = c["view"]
        status = view["status"]
        by_status[status] = by_status.get(status, 0) + 1
        outcomes[OUTCOME.get(status, "open")] = outcomes.get(OUTCOME.get(status, "open"), 0) + 1
        token = view["parties"]["token"]
        row = by_token.setdefault(token, {"commitments": 0, "committed": 0, "funded": 0, "advanced": 0, "in_escrow": 0})
        e = exposure(view)
        row["commitments"] += 1
        for key in ("committed", "funded", "advanced", "in_escrow"):
            row[key] += e[key]
    return {"by_token": by_token, "outcomes": outcomes, "by_status": by_status}


def format_amount(smallest_units: int, decimals: int = 7) -> str:
    """``150000000`` -> ``"15.0000000"`` for a 7-decimal token (XLM's)."""
    whole, frac = divmod(abs(smallest_units), 10**decimals)
    sign = "-" if smallest_units < 0 else ""
    return f"{sign}{whole}.{frac:0{decimals}d}"
