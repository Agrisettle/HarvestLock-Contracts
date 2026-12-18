#!/usr/bin/env python3
"""Diff coverage gate for issue #478.

Reads an LCOV tracefile and a unified `git diff`, and reports what fraction of
the lines *this change adds or edits* are covered by the test suite. This is the
PR gate: it never punishes a PR for legacy untested code (that is what the
absolute-coverage report is for), only for shipping new lines with no test.

Usage:
    diff_coverage.py --lcov lcov.info --diff pr.diff [--min 90] [--out comment.md]

Exit status is non-zero if coverage of changed lines is below --min (unless
there are no coverable changed lines, which always passes). Pure stdlib.
"""
from __future__ import annotations

import argparse
import os
import re
import sys
from collections import defaultdict


def parse_lcov(path: str) -> dict[str, dict[int, int]]:
    """file -> {line_number: hit_count} from an LCOV tracefile."""
    hits: dict[str, dict[int, int]] = defaultdict(dict)
    current: str | None = None
    with open(path, encoding="utf-8", errors="replace") as fh:
        for raw in fh:
            line = raw.strip()
            if line.startswith("SF:"):
                current = _norm(line[3:])
            elif line.startswith("DA:") and current is not None:
                num, _, count = line[3:].partition(",")
                count = count.split(",")[0]  # drop optional checksum field
                try:
                    hits[current][int(num)] = int(count)
                except ValueError:
                    continue
            elif line == "end_of_record":
                current = None
    return hits


_HUNK = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@")


def parse_diff(path: str) -> dict[str, set[int]]:
    """file -> set of added/changed line numbers on the new side of the diff."""
    added: dict[str, set[int]] = defaultdict(set)
    current: str | None = None
    new_line = 0
    with open(path, encoding="utf-8", errors="replace") as fh:
        for raw in fh:
            if raw.startswith("+++ "):
                target = raw[4:].strip()
                if target == "/dev/null":
                    current = None
                else:
                    # strip the "b/" prefix git adds
                    current = _norm(target[2:] if target.startswith("b/") else target)
                continue
            if raw.startswith("@@"):
                m = _HUNK.match(raw)
                new_line = int(m.group(1)) if m else 0
                continue
            if current is None:
                continue
            if raw.startswith("+") and not raw.startswith("+++"):
                added[current].add(new_line)
                new_line += 1
            elif raw.startswith("-") and not raw.startswith("---"):
                pass  # removed line: does not advance the new-side counter
            else:
                new_line += 1  # context line
    return added


def _norm(p: str) -> str:
    return os.path.normpath(p).replace("\\", "/")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--lcov", required=True)
    ap.add_argument("--diff", required=True)
    ap.add_argument("--min", type=float, default=90.0)
    ap.add_argument("--out", default=None)
    ap.add_argument("--only", default=".rs", help="only count files ending with this suffix")
    args = ap.parse_args()

    hits = parse_lcov(args.lcov)
    added = parse_diff(args.diff)

    covered = 0
    missed = 0
    missed_lines: dict[str, list[int]] = defaultdict(list)

    for path, lines in added.items():
        if args.only and not path.endswith(args.only):
            continue
        file_hits = _match(hits, path)
        if file_hits is None:
            continue  # file has no coverage data (e.g. not instrumented)
        for ln in sorted(lines):
            if ln not in file_hits:
                continue  # not an executable line (comment/blank/brace)
            if file_hits[ln] > 0:
                covered += 1
            else:
                missed += 1
                missed_lines[path].append(ln)

    coverable = covered + missed
    pct = 100.0 if coverable == 0 else 100.0 * covered / coverable

    lines_md = [
        "### Diff coverage (#478)",
        "",
        f"**{pct:.1f}%** of changed, coverable lines are tested "
        f"({covered}/{coverable}); gate is **{args.min:.0f}%**.",
    ]
    if coverable == 0:
        lines_md.append("")
        lines_md.append("_No coverable Rust lines changed — gate passes._")
    if missed_lines:
        lines_md.append("")
        lines_md.append("<details><summary>Uncovered changed lines</summary>")
        lines_md.append("")
        for path in sorted(missed_lines):
            rng = ", ".join(str(n) for n in missed_lines[path])
            lines_md.append(f"- `{path}`: {rng}")
        lines_md.append("")
        lines_md.append("</details>")
    report = "\n".join(lines_md) + "\n"

    sys.stdout.write(report)
    if args.out:
        with open(args.out, "w", encoding="utf-8") as fh:
            fh.write(report)

    if coverable > 0 and pct + 1e-9 < args.min:
        print(f"::error::Diff coverage {pct:.1f}% is below the {args.min:.0f}% gate", file=sys.stderr)
        return 1
    return 0


def _match(hits: dict[str, dict[int, int]], path: str):
    """LCOV paths may be absolute or workspace-relative; match by suffix."""
    if path in hits:
        return hits[path]
    for sf, data in hits.items():
        if sf.endswith(path) or path.endswith(sf):
            return data
    return None


if __name__ == "__main__":
    raise SystemExit(main())
