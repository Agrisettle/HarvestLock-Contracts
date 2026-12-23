"""Tests for the analysis helpers, the generated bindings and the recorded fixtures."""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harvestlock_data import (  # noqa: E402
    OUTCOME,
    TERMINAL,
    deadline_of,
    exposure,
    format_amount,
    load_fixtures,
    portfolio,
    to_plain,
)
from harvestlock_escrow import bindings  # noqa: E402

TOKEN = "C" + "A" * 55


def view(status="Locked", total=100_000_000, a1=1500, a2=2000, claimed1=False, claimed2=False, remainder=False):
    return {
        "status": status,
        "terms": {"total_amount": total, "advance1_bps": a1, "advance2_bps": a2},
        "tranches": {"advance1": {"claimed": claimed1}, "advance2": {"claimed": claimed2}},
        "funding": {"remainder_funded": remainder},
        "parties": {"token": TOKEN},
    }


# ---------------------------------------------------------------------------
# the generated bindings
# ---------------------------------------------------------------------------


def test_the_generated_client_has_the_read_methods_the_analysis_uses():
    for name in ("get_commitment_view", "available_actions", "get_status"):
        assert callable(getattr(bindings.Client, name)), name


def test_bindings_types_convert_to_plain_data():
    assert to_plain(bindings.Status(bindings.StatusKind.Locked)) == "Locked"
    assert to_plain(bindings.StatusKind.Settled) == "Settled"
    assert to_plain(bindings.ActionDeadline(bindings.ActionDeadlineKind.None_)) == "None"
    exclusive = bindings.ActionDeadline(bindings.ActionDeadlineKind.Exclusive, exclusive=1_800_000_000)
    assert to_plain(exclusive) == {"Exclusive": {"exclusive": 1_800_000_000}}
    assert to_plain(10**30) == 10**30, "an i128 stays an exact int"
    assert to_plain(b"\x01\xff") == "01ff"


def test_a_stellar_address_becomes_its_string():
    from stellar_sdk import Address, StrKey

    contract_id = StrKey.encode_contract(b"\x07" * 32)
    assert to_plain(Address(contract_id)) == contract_id


def test_deadlines_read_as_kind_and_time():
    assert deadline_of({"deadline": "None"}) == ("none", None)
    assert deadline_of({"deadline": {"Exclusive": {"exclusive": 7}}}) == ("exclusive", 7)
    assert deadline_of({"deadline": {"Inclusive": {"inclusive": 9}}}) == ("inclusive", 9)


# ---------------------------------------------------------------------------
# exposure
# ---------------------------------------------------------------------------


def test_a_draft_has_committed_nothing_into_escrow():
    assert exposure(view("Draft")) == {"committed": 100_000_000, "funded": 0, "advanced": 0, "in_escrow": 0, "terminal": False}


def test_a_locked_commitment_holds_the_deposit():
    e = exposure(view("Locked"))
    assert e["funded"] == 35_000_000, "15% + 20% of the total"
    assert e["in_escrow"] == 35_000_000 and e["advanced"] == 0


def test_claimed_tranches_have_left_escrow_and_are_the_funders_risk():
    e = exposure(view("Advance1Released", claimed1=True))
    assert e["advanced"] == 15_000_000
    assert e["in_escrow"] == 20_000_000
    assert e["funded"] == e["advanced"] + e["in_escrow"]


def test_funding_the_remainder_escrows_the_whole_amount():
    e = exposure(view("ReadyForDelivery", claimed1=True, claimed2=True, remainder=True))
    assert e["funded"] == 100_000_000
    assert (e["advanced"], e["in_escrow"]) == (35_000_000, 65_000_000)


@pytest.mark.parametrize("status", sorted(TERMINAL))
def test_a_terminal_commitment_holds_nothing(status):
    e = exposure(view(status, claimed1=True, remainder=True))
    assert (e["advanced"], e["in_escrow"], e["terminal"]) == (0, 0, True)


def test_amounts_above_two_to_the_53_stay_exact():
    big = 9_007_199_254_740_993_000
    e = exposure(view("Locked", total=big, a1=5000, a2=5000))
    assert e["funded"] == big, "integer maths throughout, never a float"


def test_amounts_format_for_a_seven_decimal_token():
    assert format_amount(150_000_000) == "15.0000000"
    assert format_amount(5) == "0.0000005"
    assert format_amount(-12_345_678) == "-1.2345678"


# ---------------------------------------------------------------------------
# portfolio
# ---------------------------------------------------------------------------


def test_a_portfolio_rolls_up_by_token_and_tallies_outcomes():
    rows = [
        {"view": view("Settled")},
        {"view": view("Defaulted")},
        {"view": view("Forfeited")},
        {"view": view("Advance1Released", claimed1=True)},
        {"view": view("Locked")},
    ]
    p = portfolio(rows)
    assert p["outcomes"] == {"settled": 1, "failed": 2, "open": 2}
    assert p["by_status"]["Defaulted"] == 1
    row = p["by_token"][TOKEN]
    assert row["commitments"] == 5
    assert row["committed"] == 500_000_000
    assert row["advanced"] == 15_000_000
    assert row["in_escrow"] == 20_000_000 + 35_000_000, "only the two open commitments hold anything"


# ---------------------------------------------------------------------------
# the recorded fixtures
# ---------------------------------------------------------------------------


def test_the_recorded_commitments_are_real_and_well_formed():
    data = load_fixtures()
    assert data["network"] == "testnet"
    assert data["commitments"], "the fixture must not be empty"
    known = {kind.value for kind in bindings.StatusKind}
    for c in data["commitments"]:
        v = c["view"]
        assert c["contract_id"].startswith("C") and len(c["contract_id"]) == 56
        assert v["status"] in known
        assert v["parties"]["token"].startswith("C")
        assert isinstance(v["terms"]["total_amount"], int)
        assert 0 <= v["terms"]["advance1_bps"] + v["terms"]["advance2_bps"] <= 10_000
        e = exposure(v)
        assert e["in_escrow"] >= 0 and e["funded"] <= e["committed"]
        if v["status"] in TERMINAL:
            assert v["status"] in OUTCOME


def test_the_fixture_covers_more_than_one_outcome():
    statuses = {c["view"]["status"] for c in load_fixtures()["commitments"]}
    assert len(statuses) >= 3, f"a portfolio analysis needs variety, got {statuses}"
