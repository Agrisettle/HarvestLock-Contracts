// A read-only smoke test against a real commitment on public testnet.
//
// Skipped unless HARVESTLOCK_LIVE=1: it needs the network, and the commitment
// it reads is one deployed for the repository's walk-throughs (HANDOFF.md,
// Deployment 12). It spends nothing and signs nothing. If that contract ever
// expires, point HARVESTLOCK_LIVE_CONTRACT at another commitment and adjust
// nothing else: it asserts only that the output is well-formed, not a
// particular state.

import assert from "node:assert/strict";
import test from "node:test";

import { defaultDeps, run } from "../src/cli.ts";

const enabled = process.env.HARVESTLOCK_LIVE === "1";
const contractId = process.env.HARVESTLOCK_LIVE_CONTRACT ?? "CAB6NIVIIGZ47WM3Y3DFMFJCDAXPRMWBTNJBL74JC2LMC4CDBPBR4TI2";

async function harvestlock(...argv: string[]) {
  let stdout = "";
  let stderr = "";
  const deps = defaultDeps();
  deps.stdout = (t) => (stdout += t);
  deps.stderr = (t) => (stderr += t);
  deps.io.env = { ...process.env, HARVESTLOCK_NETWORK: "testnet" };
  const code = await run(argv, deps);
  assert.equal(code, 0, `harvestlock ${argv.join(" ")} exited ${code}: ${stderr}`);
  return stdout;
}

test("reads a live commitment: its view, its actions and its events", { skip: !enabled, timeout: 120_000 }, async () => {
  const view = JSON.parse(await harvestlock("inspect", contractId, "--json")).view;
  assert.match(view.status, /^[A-Z][A-Za-z0-9]+$/, "status decodes to a variant name, not an object");
  assert.match(view.parties.buyer, /^G[A-Z2-7]{55}$/);
  assert.match(view.parties.token, /^C[A-Z2-7]{55}$/);
  assert.equal(typeof view.terms.total_amount, "string", "i128 amounts are decimal strings");

  const actions = JSON.parse(await harvestlock("actions", contractId, "--json")).actions;
  assert.ok(Array.isArray(actions));
  for (const a of actions) {
    assert.match(a.auth, /^[A-Z][A-Za-z]+$/, `auth for ${a.function} decodes to a party name`);
    assert.ok(["none", "inclusive", "exclusive"].includes(a.deadline.kind));
  }

  // Events age out of the RPC after about a week; this must work either way.
  const events = JSON.parse(await harvestlock("timeline", contractId, "--json")).events;
  assert.ok(Array.isArray(events));

  const text = await harvestlock("inspect", contractId);
  assert.match(text, new RegExp(`^status    ${view.status}$`, "m"));
});
