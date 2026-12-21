#!/usr/bin/env python3
"""Generate the escrow contract's machine-readable interface spec (#488).

`docs/0002-interface-spec.md` used to be hand-maintained and drifted (#310).
The contract's own `contractspecv0` section is the source of truth for every
fact that can be read off the WASM, so this script reads it with the decoder in
`interface_snapshot.py` and:

  * writes `docs/interface-spec.json`: methods (name, args, return type),
    events, errors and user-defined types;
  * rewrites the `"args"` and `"returns"` of each per-method JSON block in
    `docs/0002-interface-spec.md` from that data, and the generated tables
    between the `BEGIN/END GENERATED` markers (method index, events, errors).

Facts the WASM cannot carry (per-method `errors`, `state_transition`,
`auth_requirement`, prose) stay hand-written. `check` still validates them
against the spec: every listed error must exist in the `Error` enum, and
every method needs exactly one block.

Usage:
    interface_spec.py update <wasm>   # rewrite the JSON and the doc
    interface_spec.py check  <wasm>   # exit 1 on any drift

Needs only Python 3 and a built WASM (see check_interface_snapshot.sh).
"""

import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import interface_snapshot as snap  # noqa: E402

DOC = "docs/0002-interface-spec.md"
JSON_OUT = "docs/interface-spec.json"
BEGIN = "<!-- BEGIN GENERATED: interface tables (python .github/scripts/interface_spec.py update) -->"
END = "<!-- END GENERATED: interface tables -->"

BLOCK = re.compile(r"```json\n(\{\n  \"name\".*?\n\})\n```", re.S)
ARGS_RETURNS = re.compile(
    r'(  "args": )(\[\]|\[\n(?:    \{.*\},?\n)+  \])(,\n  "returns": )"([^"]*)"'
)


def build_spec(wasm_bytes):
    functions, events, udts = snap.read_entries(snap.spec_section(wasm_bytes))
    spec = {
        "contract": "HarvestLockEscrow",
        "generated_from": "contractspecv0 of harvestlock_escrow.wasm",
        "methods": [
            {
                "name": name,
                "args": [{"name": n, "type": snap.fmt_type(t)} for n, t in inputs],
                "returns": snap.fmt_type(outputs[0]) if outputs else "()",
            }
            for name, inputs, outputs in sorted(functions, key=lambda f: f[0])
        ],
        "events": [
            {
                "name": name,
                "topics": list(prefix),
                "fields": [
                    {"name": n, "type": snap.fmt_type(t), "location": loc}
                    for n, t, loc in params
                ],
                "data_format": fmt,
            }
            for name, prefix, params, fmt in sorted(events, key=lambda e: e[0])
        ],
        "errors": [],
        "types": {},
    }
    for name in sorted(udts):
        kind, body = udts[name]
        if kind == "error":
            spec["errors"] += [
                {"name": c, "code": v} for c, v in sorted(body, key=lambda x: x[1])
            ]
        elif kind == "struct":
            spec["types"][name] = {
                "kind": "struct",
                "fields": [{"name": f, "type": snap.fmt_type(t)} for f, t in body],
            }
        elif kind == "union":
            spec["types"][name] = {
                "kind": "union",
                "cases": [
                    {"name": c, "types": None if ts is None else [snap.fmt_type(t) for t in ts]}
                    for c, ts in body
                ],
            }
        else:
            spec["types"][name] = {
                "kind": "enum",
                "cases": [{"name": c, "value": v} for c, v in body],
            }
    return spec


def render_json(spec):
    return json.dumps(spec, indent=2) + "\n"


def _cell(text):
    return text.replace("|", "\\|")


def render_tables(spec):
    out = [BEGIN, "", "### Method index", "",
           "| # | method | arguments | returns |", "|---|---|---|---|"]
    for i, m in enumerate(spec["methods"], 1):
        args = ", ".join(f"{a['name']}: {a['type']}" for a in m["args"]) or "none"
        out.append(f"| {i} | `{m['name']}` | `{_cell(args)}` | `{_cell(m['returns'])}` |")
    out += ["", "### Events", "",
            "| event | topics | fields (location) | data format |", "|---|---|---|---|"]
    for e in spec["events"]:
        fields = ", ".join(f"{f['name']}: {f['type']} ({f['location']})" for f in e["fields"]) or "none"
        out.append(
            f"| `{e['name']}` | {', '.join(f'`{t}`' for t in e['topics']) or 'none'}"
            f" | `{_cell(fields)}` | {e['data_format']} |"
        )
    out += ["", "### Errors", "", "| code | name |", "|---|---|"]
    for er in spec["errors"]:
        out.append(f"| {er['code']} | `{er['name']}` |")
    out += ["", END]
    return "\n".join(out)


def _arg_lines(args):
    if not args:
        return "[]"
    body = ",\n".join(
        f'    {{ "name": "{a["name"]}", "type": "{a["type"]}" }}' for a in args
    )
    return "[\n" + body + "\n  ]"


def apply_to_doc(doc, spec):
    """Return (new_doc, problems)."""
    by_name = {m["name"]: m for m in spec["methods"]}
    error_names = {e["name"] for e in spec["errors"]}
    problems, seen = [], []

    def fix_block(match):
        block = match.group(1)
        name = json.loads(block)["name"]
        seen.append(name)
        m = by_name.get(name)
        if m is None:
            problems.append(f"doc documents `{name}`, which is not in the WASM spec")
            return match.group(0)
        for err in json.loads(block).get("errors", []):
            if err not in error_names:
                problems.append(f"`{name}` lists unknown error `{err}`")
        new_block = ARGS_RETURNS.sub(
            lambda r: f'{r.group(1)}{_arg_lines(m["args"])}{r.group(3)}"{m["returns"]}"',
            block,
            count=1,
        )
        return "```json\n" + new_block + "\n```"

    new = BLOCK.sub(fix_block, doc)
    for name in by_name:
        if seen.count(name) != 1:
            problems.append(f"`{name}` has {seen.count(name)} sections in the doc, expected 1")

    tables = render_tables(spec)
    if BEGIN in new and END in new:
        head, rest = new.split(BEGIN, 1)
        _, tail = rest.split(END, 1)
        new = head + tables + tail
    else:
        marker = "## Method Specifications"
        if marker not in new:
            problems.append(f"doc has no `{marker}` heading to place the generated tables before")
        else:
            new = new.replace(marker, tables + "\n\n---\n\n" + marker, 1)
    return new, problems


def main(argv):
    if len(argv) != 3 or argv[1] not in ("update", "check"):
        print(__doc__)
        return 2
    mode, wasm_path = argv[1], argv[2]
    with open(wasm_path, "rb") as f:
        spec = build_spec(f.read())
    with open(DOC, encoding="utf-8", newline="") as f:
        doc = f.read()
    eol = "\r\n" if "\r\n" in doc else "\n"
    new_doc, problems = apply_to_doc(doc.replace("\r\n", "\n"), spec)
    new_doc = new_doc.replace("\n", eol)
    new_json = render_json(spec)
    if mode == "update":
        if problems:
            print("error:\n  " + "\n  ".join(problems), file=sys.stderr)
            return 1
        with open(DOC, "w", encoding="utf-8", newline="") as f:
            f.write(new_doc)
        with open(JSON_OUT, "w", encoding="utf-8", newline="") as f:
            f.write(new_json)
        print(f"wrote {JSON_OUT} and updated {DOC}")
        return 0
    drift = list(problems)
    if new_doc != doc:
        drift.append(f"{DOC} is out of step with the WASM spec")
    try:
        with open(JSON_OUT, encoding="utf-8", newline="") as f:
            if f.read().replace("\r\n", "\n") != new_json:
                drift.append(f"{JSON_OUT} is out of date")
    except FileNotFoundError:
        drift.append(f"{JSON_OUT} is missing")
    if drift:
        print("error: interface spec drift:\n  " + "\n  ".join(drift), file=sys.stderr)
        print("fix: bash .github/scripts/check_interface_spec_generated.sh --update", file=sys.stderr)
        return 1
    print("interface spec is up to date")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
