// Chaos runner for issue #476.
//
// Stress-tests the escrow lifecycle across many concurrent commitments driven
// by autonomous "keepers" and randomly-behaving parties, then reports the
// distribution of terminal outcomes and asserts that no run ever broke the
// money-conservation invariant or got wedged in a non-terminal state with no
// legal move left.
//
// Two modes:
//   (default) simulation — drives the independent model in ../model-ts. Fully
//             runnable with no network; this is the validated core and what
//             `chaos.test.ts` and the weekly `chaos-sim` CI job exercise.
//   --live    drives a deployed contract over RPC via the #475 harness wiring.
//             ⚠️ NOT YET VALIDATED (no network in the authoring environment);
//             run by the weekly `chaos-live` CI job, which is expected to
//             correct the deploy/invoke details on first bring-up.
//
// A "keeper" is anyone who calls the permissionless transitions (release_*,
// expire_*) — in production, bots watching the clock. The whole point of those
// transitions being permissionless (docs/permissionless-release-review.md) is
// that keepers can always make progress; chaos checks that holds under load.

import {
  initialize,
  step,
  conserved,
  isTerminal,
  type State,
  type Terms,
  type Action,
  type Signer,
  type Status,
} from "../model-ts/src/model.ts";

export interface ChaosConfig {
  commitments: number;
  seed: number;
  maxTicks: number;
  // per-tick probabilities for party behaviour
  pKeeperActs: number; // a keeper fires a due permissionless transition
  pCoopClaims: number; // cooperative claims a released advance
  pBuyerFundsRemainder: number; // buyer funds the remainder when asked
  pCoopReadies: number; // cooperative moves to ready_for_delivery
  pOperatorCheckpoints: number;
  pOperatorConfirms: number;
  pDispute: number; // someone flags a dispute
  pCancel: number; // buyer+coop agree to cancel
}

export const DEFAULTS: ChaosConfig = {
  commitments: 100,
  seed: 1,
  maxTicks: 60,
  pKeeperActs: 0.7,
  pCoopClaims: 0.8,
  pBuyerFundsRemainder: 0.75,
  pCoopReadies: 0.85,
  pOperatorCheckpoints: 0.85,
  pOperatorConfirms: 0.85,
  pDispute: 0.03,
  pCancel: 0.02,
};

// Deterministic LCG so a surprising report reproduces from its seed.
function lcg(seed: number): () => number {
  let s = seed >>> 0 || 1;
  return () => ((s = (s * 1664525 + 1013904223) >>> 0) / 0x1_0000_0000);
}

const DAY = 86_400;

function randomTerms(rnd: () => number): Terms {
  // advance bps that never exceed 100%; windows in days.
  const a1 = 500 + Math.floor(rnd() * 3500); // 5%..40%
  const a2 = 500 + Math.floor(rnd() * Math.min(4000, 9500 - a1));
  return {
    total_amount: 100_000 + Math.floor(rnd() * 900_000),
    advance1_bps: a1,
    advance2_bps: a2,
    claim_window_secs: (3 + Math.floor(rnd() * 10)) * DAY,
    remainder_window_secs: (5 + Math.floor(rnd() * 15)) * DAY,
    delivery_window_secs: (60 + Math.floor(rnd() * 90)) * DAY,
  };
}

const ALL: Signer[] = ["buyer", "cooperative", "warehouse_operator"];

// Keeper moves: permissionless transitions a bot would fire when due. Every
// one of these takes no signer (auth = none), so a keeper can always fire them.
// expire_dispute_window is included because it is the permissionless escape
// from Disputed — without a keeper firing it, a dispute left unresolved would
// strand the commitment.
const KEEPER_MOVES: Action[] = [
  "release_advance_1",
  "release_advance_2",
  "expire_remainder_window",
  "expire_delivery_window",
  "expire_dispute_window",
  "settle",
];

export interface ChaosReport {
  config: ChaosConfig;
  terminals: Record<string, number>;
  wedged: number; // non-terminal with no legal move before maxTicks
  wedgedStatuses: Record<string, number>;
  conservationBreaks: number;
  keeperActions: number;
  partyActions: number;
  ticksToTerminal: { min: number; max: number; mean: number };
}

/** Try a list of candidate (action, signers) moves against the state, applying
 * the first that succeeds (gated by probability `p`). Returns whether one
 * applied and advances counters. */
function tryMoves(
  s: State,
  now: number,
  candidates: Array<[Action, Signer[]]>,
  rnd: () => number,
  p: number,
): { applied: boolean; state: State } {
  for (const [action, signers] of candidates) {
    if (rnd() > p) continue;
    const r = step(s, action, now, signers);
    if (r.ok) return { applied: true, state: r.state };
  }
  return { applied: false, state: s };
}

export function runChaos(cfg: ChaosConfig): ChaosReport {
  const rnd = lcg(cfg.seed);
  const terminals: Record<string, number> = {};
  let wedged = 0;
  const wedgedStatuses: Record<string, number> = {};
  let conservationBreaks = 0;
  let keeperActions = 0;
  let partyActions = 0;
  const ticks: number[] = [];

  for (let c = 0; c < cfg.commitments; c++) {
    const terms = randomTerms(rnd);
    const start = 1_000_000 + Math.floor(rnd() * DAY);
    let s = initialize(terms, start);
    let now = start;
    let settledAt = -1;

    // Each commitment starts with the buyer locking (or not).
    if (rnd() < 0.97) {
      const r = step(s, "lock", now, ["buyer"]);
      if (r.ok) {
        s = r.state;
        partyActions++;
      }
    }

    for (let tick = 0; tick < cfg.maxTicks && !isTerminal(s.status); tick++) {
      // time advances a random slice each tick
      now += Math.floor((0.3 + rnd() * 1.4) * DAY);
      let movedThisTick = false;

      // 1) keepers fire any due permissionless transition
      const keeper = tryMoves(
        s,
        now,
        KEEPER_MOVES.map((a) => [a, []] as [Action, Signer[]]),
        rnd,
        cfg.pKeeperActs,
      );
      if (keeper.applied) {
        s = keeper.state;
        keeperActions++;
        movedThisTick = true;
      }

      // 2) parties act according to their role and the current status
      const partyCandidates: Array<[Action, Signer[], number]> = [
        // a buyer who did not lock at t0 may still lock before the deadline
        ["lock", ["buyer"], 0.9],
        ["claim_advance_1", ["cooperative"], cfg.pCoopClaims],
        ["claim_advance_2", ["cooperative"], cfg.pCoopClaims],
        ["mark_checkpoint", ["warehouse_operator"], cfg.pOperatorCheckpoints],
        ["ready_for_delivery", ["cooperative"], cfg.pCoopReadies],
        ["fund_remainder", ["buyer"], cfg.pBuyerFundsRemainder],
        ["confirm_delivery", ["warehouse_operator"], cfg.pOperatorConfirms],
        ["reclaim_advance_1", ["buyer"], 0.5],
        ["reclaim_advance_2", ["buyer"], 0.5],
        ["reclaim_on_nondelivery", ["buyer"], 0.3],
        ["cancel", ["buyer", "cooperative"], cfg.pCancel],
        ["flag_dispute", [ALL[Math.floor(rnd() * ALL.length)]], cfg.pDispute],
        ["resolve_dispute", ALL, 0.6],
        ["expire_dispute_window", [], 0.4],
      ];
      for (const [action, signers, p] of partyCandidates) {
        if (rnd() > p) continue;
        const r = step(s, action, now, signers);
        if (r.ok) {
          s = r.state;
          partyActions++;
          movedThisTick = true;
          break;
        }
      }

      if (!conserved(s)) conservationBreaks++;

      if (isTerminal(s.status)) {
        settledAt = tick;
        break;
      }
      // Detect a wedge: nothing moved this tick AND no future-dated keeper move
      // will ever become legal (i.e. we are stuck regardless of time). We probe
      // by trying every keeper move far in the future.
      if (!movedThisTick) {
        const far = now + 365 * DAY;
        const anyFuture = KEEPER_MOVES.some((a) => step(s, a, far, []).ok)
          || step(s, "reclaim_on_nondelivery", far, ["buyer"]).ok;
        if (!anyFuture && tick > 2) {
          // still may resolve via party action next tick; only count at the end
        }
      }
    }

    if (!conserved(s)) conservationBreaks++;
    if (isTerminal(s.status)) {
      terminals[s.status] = (terminals[s.status] ?? 0) + 1;
      if (settledAt >= 0) ticks.push(settledAt);
    } else {
      // Ran out of ticks without terminating: is it genuinely wedged, or just
      // waiting for a keeper/time? Probe far-future legal moves.
      const far = now + 365 * DAY;
      const hasMove =
        KEEPER_MOVES.some((a) => step(s, a, far, []).ok) ||
        step(s, "reclaim_on_nondelivery", far, ["buyer"]).ok ||
        // a Draft/pre-delivery deal can always be unwound by buyer+cooperative;
        // a never-locked Draft holds no funds, so it is never truly stuck.
        step(s, "cancel", far, ["buyer", "cooperative"]).ok ||
        ALL.some((p) => step(s, "settle", far, [p]).ok);
      terminals[`non-terminal:${s.status}`] = (terminals[`non-terminal:${s.status}`] ?? 0) + 1;
      if (!hasMove) {
        wedged++;
        wedgedStatuses[s.status] = (wedgedStatuses[s.status] ?? 0) + 1;
      }
    }
  }

  const mean = ticks.length ? ticks.reduce((a, b) => a + b, 0) / ticks.length : 0;
  return {
    config: cfg,
    terminals,
    wedged,
    wedgedStatuses,
    conservationBreaks,
    keeperActions,
    partyActions,
    ticksToTerminal: {
      min: ticks.length ? Math.min(...ticks) : 0,
      max: ticks.length ? Math.max(...ticks) : 0,
      mean: Number(mean.toFixed(2)),
    },
  };
}

export function reportMarkdown(r: ChaosReport): string {
  const lines: string[] = [];
  lines.push(`# Chaos run report (#476)`);
  lines.push("");
  lines.push(
    `Seed \`${r.config.seed}\`, ${r.config.commitments} commitments, ` +
      `${r.config.maxTicks} ticks max.`,
  );
  lines.push("");
  lines.push(`- Conservation breaks: **${r.conservationBreaks}** (must be 0)`);
  lines.push(
    `- Wedged commitments (no legal move, ever): **${r.wedged}** (must be 0)` +
      (r.wedged ? ` — ${JSON.stringify(r.wedgedStatuses)}` : ""),
  );
  lines.push(`- Keeper actions: ${r.keeperActions}`);
  lines.push(`- Party actions: ${r.partyActions}`);
  lines.push(
    `- Ticks to terminal: min ${r.ticksToTerminal.min}, ` +
      `mean ${r.ticksToTerminal.mean}, max ${r.ticksToTerminal.max}`,
  );
  lines.push("");
  lines.push(`## Outcome distribution`);
  lines.push("");
  lines.push(`| Outcome | Count |`);
  lines.push(`| --- | --- |`);
  for (const [k, v] of Object.entries(r.terminals).sort((a, b) => b[1] - a[1])) {
    lines.push(`| ${k} | ${v} |`);
  }
  lines.push("");
  return lines.join("\n") + "\n";
}

// CLI entry point (sim mode). `--live` is handled by chaos-live.ts (blind).
function parseArgs(argv: string[]): ChaosConfig {
  const cfg: ChaosConfig = { ...DEFAULTS };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const num = () => Number(argv[++i]);
    if (a === "--commitments") cfg.commitments = num();
    else if (a === "--seed") cfg.seed = num();
    else if (a === "--max-ticks") cfg.maxTicks = num();
  }
  return cfg;
}

const isMain =
  typeof process !== "undefined" &&
  process.argv[1] &&
  import.meta.url === new URL(`file://${process.argv[1].replace(/\\/g, "/")}`).href;

if (isMain) {
  const cfg = parseArgs(process.argv.slice(2));
  const report = runChaos(cfg);
  process.stdout.write(reportMarkdown(report));
  if (report.conservationBreaks > 0 || report.wedged > 0) {
    process.stderr.write(
      `\nFAIL: ${report.conservationBreaks} conservation breaks, ${report.wedged} wedged.\n`,
    );
    process.exit(1);
  }
}
