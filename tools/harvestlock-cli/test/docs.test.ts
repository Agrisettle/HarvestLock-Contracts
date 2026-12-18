import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { COMMANDS } from "../src/args.ts";
import { USAGE } from "../src/cli.ts";

const manual = await readFile(new URL("../man/harvestlock.1", import.meta.url), "utf8");

// roff writes a hyphen as `\-`; compare on the plain text.
const manualText = manual.replace(/\\-/g, "-").replace(/\\f[BIRP]/g, "");

test("every command is in --help and in the manual", () => {
  for (const command of COMMANDS) {
    assert.match(USAGE, new RegExp(`^  ${command}\\b`, "m"), `${command} missing from --help`);
    assert.match(manualText, new RegExp(`\\b${command}\\b`), `${command} missing from the manual`);
  }
});

test("every long option in --help is documented in the manual", () => {
  const options = new Set([...USAGE.matchAll(/--([a-z][a-z-]*)/g)].map((m) => m[1]));
  assert.ok(options.size > 15, "expected the help text to list the options");
  for (const option of options) {
    assert.ok(manualText.includes(`--${option}`), `--${option} is in --help but not in the manual`);
  }
});

test("the manual documents every signer and the exit statuses", () => {
  for (const needle of ["env:", "key:", "ledger", "EXIT STATUS", "ENVIRONMENT", "EXAMPLES"]) {
    assert.ok(manualText.includes(needle), `${needle} missing from the manual`);
  }
});
