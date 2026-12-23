#!/usr/bin/env python3
"""Self-tests for interface_spec.py (#488): the doc rewrite and its checks
without needing a built WASM. Run with:

    python3 -B .github/scripts/test_interface_spec.py
"""

import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import interface_spec as ispec  # noqa: E402

SPEC = {
    "methods": [
        {"name": "lock", "args": [], "returns": "Result<(), Error>"},
        {
            "name": "claim_advance",
            "args": [{"name": "tranche", "type": "u32"}],
            "returns": "Result<(), Error>",
        },
    ],
    "events": [
        {
            "name": "status_changed",
            "topics": ["status_changed"],
            "fields": [{"name": "to", "type": "Status", "location": "topic"}],
            "data_format": "map",
        }
    ],
    "errors": [{"name": "InvalidState", "code": 2}],
    "types": {},
}


def block(name, args, returns, errors='["InvalidState"]'):
    return (
        "```json\n{\n"
        f'  "name": "{name}",\n  "args": {args},\n  "returns": "{returns}",\n'
        f'  "errors": {errors},\n  "state_transition": null,\n'
        '  "auth_requirement": "permissionless"\n}\n```\n'
    )


LOCK = block("lock", "[]", "Result<(), Error>")
CLAIM = block(
    "claim_advance",
    '[\n    { "name": "tranche", "type": "u32" }\n  ]',
    "Result<(), Error>",
)
DOC = "# Spec\n\n## Method Specifications\n\n" + LOCK + "\n" + CLAIM


class ApplyToDoc(unittest.TestCase):
    def test_in_sync_doc_only_gains_the_generated_tables(self):
        new, problems = ispec.apply_to_doc(DOC, SPEC)
        self.assertEqual(problems, [])
        self.assertIn(ispec.BEGIN, new)
        self.assertIn("| 2 | `claim_advance` | `tranche: u32` |", new)
        # Idempotent: a second pass changes nothing.
        again, _ = ispec.apply_to_doc(new, SPEC)
        self.assertEqual(new, again)

    def test_drifted_argument_type_is_rewritten(self):
        stale = DOC.replace('"type": "u32"', '"type": "u64"')
        new, problems = ispec.apply_to_doc(stale, SPEC)
        self.assertEqual(problems, [])
        self.assertIn('{ "name": "tranche", "type": "u32" }', new)
        self.assertNotIn('"u64"', new)

    def test_drifted_return_type_is_rewritten(self):
        stale = DOC.replace('"returns": "Result<(), Error>"', '"returns": "bool"', 1)
        new, _ = ispec.apply_to_doc(stale, SPEC)
        self.assertEqual(json.loads(new.split("```json\n")[1].split("\n```")[0])["returns"], "Result<(), Error>")

    def test_hand_written_fields_are_kept(self):
        custom = DOC.replace('"state_transition": null', '"state_transition": { "from": "Draft", "to": "Locked" }', 1)
        new, _ = ispec.apply_to_doc(custom, SPEC)
        self.assertIn('"state_transition": { "from": "Draft", "to": "Locked" }', new)

    def test_unknown_error_name_is_reported(self):
        bad = DOC.replace('["InvalidState"]', '["Nope"]', 1)
        _, problems = ispec.apply_to_doc(bad, SPEC)
        self.assertTrue(any("unknown error `Nope`" in p for p in problems))

    def test_missing_and_extra_sections_are_reported(self):
        _, missing = ispec.apply_to_doc(DOC.replace(CLAIM, ""), SPEC)
        self.assertTrue(any("`claim_advance` has 0 sections" in p for p in missing))
        extra = DOC + "\n" + block("ghost", "[]", "bool")
        _, problems = ispec.apply_to_doc(extra, SPEC)
        self.assertTrue(any("`ghost`" in p for p in problems))


if __name__ == "__main__":
    unittest.main()
