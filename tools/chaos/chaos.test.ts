import { test } from "node:test";
import assert from "node:assert/strict";
import { runChaos, reportMarkdown, DEFAULTS, type ChaosConfig } from "./chaos.ts";

function cfg(over: Partial<ChaosConfig> = {}): ChaosConfig {
  return { ...DEFAULTS, ...over };
}

test("100-commitment chaos run never breaks conservation and never wedges", () => {
  const r = runChaos(cfg({ commitments: 100, seed: 7 }));
  assert.equal(r.conservationBreaks, 0, "money conservation must hold on every step");
  assert.equal(r.wedged, 0, "no commitment may be left with no legal move");
  // sanity: keepers and parties actually did work
  assert.ok(r.keeperActions > 0);
  assert.ok(r.partyActions > 0);
});

test("chaos run is deterministic for a given seed", () => {
  const a = reportMarkdown(runChaos(cfg({ seed: 42, commitments: 50 })));
  const b = reportMarkdown(runChaos(cfg({ seed: 42, commitments: 50 })));
  assert.equal(a, b);
});

test("different seeds explore different outcome distributions", () => {
  const a = runChaos(cfg({ seed: 1, commitments: 200 }));
  const b = runChaos(cfg({ seed: 2, commitments: 200 }));
  assert.notDeepEqual(a.terminals, b.terminals);
});

test("invariants hold across many seeds", () => {
  for (let seed = 1; seed <= 25; seed++) {
    const r = runChaos(cfg({ seed, commitments: 100 }));
    assert.equal(r.conservationBreaks, 0, `seed ${seed}: conservation`);
    assert.equal(r.wedged, 0, `seed ${seed}: wedge`);
  }
});

test("a well-behaved run reaches at least some happy-path settlements", () => {
  // With high cooperation probabilities, Settled should appear.
  const r = runChaos(
    cfg({
      seed: 3,
      commitments: 300,
      pCoopClaims: 0.95,
      pBuyerFundsRemainder: 0.95,
      pCoopReadies: 0.95,
      pOperatorCheckpoints: 0.95,
      pOperatorConfirms: 0.95,
      pDispute: 0,
      pCancel: 0,
    }),
  );
  assert.ok((r.terminals["Settled"] ?? 0) > 0, "expected some Settled outcomes");
});
