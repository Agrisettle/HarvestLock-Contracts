#!/usr/bin/env python3
"""Append one commit's per-method resource costs to the cost-trend history (#480).

Input is the JSON array emitted by `tests/budget.rs` when `COST_TREND_JSON` is
set. The output is `docs/cost-trend/data.json`, a list of entries oldest first:

    {"commit": "...", "date": "...", "methods": {"lock": {"cpu": ..., ...}}}

Pure stdlib so CI needs no extra install.
"""

import argparse
import json
import os
import sys


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", required=True, help="JSON emitted by tests/budget.rs")
    parser.add_argument("--history", required=True, help="Existing data.json (may not exist)")
    parser.add_argument("--out", required=True, help="Where to write the updated data.json")
    parser.add_argument("--commit", required=True)
    parser.add_argument("--date", required=True)
    args = parser.parse_args()

    with open(args.input, "r", encoding="utf-8") as fh:
        samples = json.load(fh)
    if not isinstance(samples, list) or not samples:
        print(f"{args.input}: expected a non-empty JSON array", file=sys.stderr)
        return 1

    methods = {}
    for row in samples:
        name = row["method"]
        methods[name] = {
            "cpu": int(row["cpu"]),
            "mem": int(row["mem"]),
            "read_entries": int(row["read_entries"]),
            "write_entries": int(row["write_entries"]),
            "read_bytes": int(row["read_bytes"]),
            "write_bytes": int(row["write_bytes"]),
            "fee_stroops": int(row.get("fee_stroops", 0)),
        }

    history = []
    if os.path.exists(args.history):
        with open(args.history, "r", encoding="utf-8") as fh:
            history = json.load(fh)
        if not isinstance(history, list):
            print(f"{args.history}: expected a JSON array", file=sys.stderr)
            return 1

    # Re-running the workflow for the same commit replaces its entry instead of
    # duplicating it.
    history = [e for e in history if e.get("commit") != args.commit]
    history.append({"commit": args.commit, "date": args.date, "methods": methods})
    history = history[-200:]

    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(history, fh, indent=2, sort_keys=True)
        fh.write("\n")
    print(f"wrote {len(history)} entries to {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
