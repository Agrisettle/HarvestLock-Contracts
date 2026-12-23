import assert from "node:assert/strict";
import test from "node:test";

import { Account, Address, Keypair, Networks, StrKey, xdr } from "@stellar/stellar-sdk";

import { ALERT_LABEL, alertMessage, deliverAlerts, type FetchLike } from "./alert.ts";
import {
  LEDGERS_PER_DAY,
  check,
  exitStatus,
  extendWithSdk,
  parseArgs,
  type Options,
  type Extender,
} from "./ttl-keeper.ts";

const ID = StrKey.encodeContract(Buffer.alloc(32, 9));
const ID2 = StrKey.encodeContract(Buffer.alloc(32, 8));
const wasmHash = new xdr.Hash(new Uint8Array(32).fill(7));

/** An RPC double: ledger 1000, with the given persistent-entry lifetimes per contract. */
function fixture(initial: Record<string, { instance: number; code: number } | "missing">) {
  const state = { ...initial };
  const server = {
    async getLedgerEntries(...keys: any[]) {
      // The instance key is the first one, and it names the contract.
      const id = Address.fromScAddress(keys[0].contractData.contract).toString();
      const ttl = state[id];
      if (!ttl || ttl === "missing") return { latestLedger: 1000, entries: [] };
      const instance = {
        key: { type: "contractData" },
        liveUntilLedgerSeq: ttl.instance,
        val: {
          type: "contractData",
          value: { val: { type: "scvContractInstance", value: { executable: { type: "contractExecutableWasm", wasmHash } } } },
        },
      };
      if (keys.length === 1) return { latestLedger: 1000, entries: [instance] };
      return { latestLedger: 1000, entries: [instance, { key: { type: "contractCode" }, liveUntilLedgerSeq: ttl.code }] };
    },
  };
  return { state, server };
}

function options(overrides: Partial<Options> = {}): Options {
  return {
    contractIds: [ID],
    dryRun: false,
    threshold: 100_000,
    ledgersToExtend: 500_000,
    rpcUrl: "https://rpc.test",
    network: "testnet",
    stellarBin: "stellar",
    alertDays: 3,
    alert: false,
    ...overrides,
  };
}

/** Runs `check` against one contract. */
async function checkOne(
  initial: { instance: number; code: number } | "missing",
  extend: Extender,
  overrides: Partial<Options> = {},
) {
  const f = fixture({ [ID]: initial });
  const report = await check(options(overrides), f.server, extend, () => new Date("2026-12-18T00:00:00Z"));
  return { report, state: f.state };
}

const NEAR = { instance: 1000 + 200, code: 1000 + 200 }; // ~1 hour left: inside any alert window
const FAR = { instance: 1000 + 600_000, code: 1000 + 600_000 };
const failing: Extender = async () => {
  throw new Error("stellar contract extend failed: insufficient balance");
};

test("a nearly expired commitment whose extension fails raises an alert and a non-zero exit", async () => {
  const { report } = await checkOne(NEAR, failing);
  const [c] = report.contracts;
  assert.equal(c.outcome, "extension-failed");
  assert.equal(c.alert, "extension_failed");
  assert.match(c.error!, /insufficient balance/);
  assert.equal(report.failures, 1);
  assert.equal(exitStatus(report), 1);
  assert.equal(report.alertWithinLedgers, 3 * LEDGERS_PER_DAY);
  assert.equal(report.checkedAt, "2026-12-18T00:00:00.000Z");
});

test("a nearly expired commitment that is extended is fine", async () => {
  const f = fixture({ [ID]: NEAR });
  const extend: Extender = async () => {
    f.state[ID] = { instance: 1000 + 500_000, code: 1000 + 500_000 };
  };
  const report = await check(options(), f.server, extend);
  assert.equal(report.contracts[0].outcome, "extended");
  assert.equal(report.contracts[0].alert, undefined);
  assert.equal(exitStatus(report), 0);
});

test("an extension that reports success but moves nothing is a failure, not a pass", async () => {
  const { report } = await checkOne(NEAR, async () => {});
  assert.equal(report.contracts[0].outcome, "extension-failed");
  assert.match(report.contracts[0].error!, /not confirmed for both/);
  assert.equal(report.contracts[0].alert, "extension_failed");
});

test("an entry whose TTL is already 0 is described as needing a restore", async () => {
  const { report } = await checkOne({ instance: 0, code: 0 }, failing);
  assert.equal(report.contracts[0].alert, "extension_failed");
  assert.match(alertMessage(report)!.body, /TTL is 0: expired or archived, so it must be restored/);
});

test("a failed extension with plenty of life left fails the run but pages nobody", async () => {
  const { report } = await checkOne(FAR, failing, { threshold: 1_000_000 });
  assert.equal(report.contracts[0].outcome, "extension-failed");
  assert.equal(report.contracts[0].alert, undefined, "600,000 ledgers is far outside the 3-day window");
  assert.equal(exitStatus(report), 1);
});

test("a healthy commitment needs nothing", async () => {
  const { report } = await checkOne(FAR, failing);
  assert.equal(report.contracts[0].outcome, "ok");
  assert.equal(exitStatus(report), 0);
});

test("a dry run near expiry alerts that nothing is keeping it alive; far from expiry it does not", async () => {
  assert.equal((await checkOne(NEAR, failing, { dryRun: true })).report.contracts[0].alert, "not_extended");
  const far = await checkOne(FAR, failing, { dryRun: true, threshold: 1_000_000 });
  assert.equal(far.report.contracts[0].outcome, "would-extend");
  assert.equal(far.report.contracts[0].alert, undefined);
});

test("a commitment that cannot be read is alerted, because that is what an archived one looks like", async () => {
  const { report } = await checkOne("missing", failing);
  assert.equal(report.contracts[0].outcome, "unreadable");
  assert.equal(report.contracts[0].alert, "unreadable");
  assert.equal(exitStatus(report), 1);
});

test("one bad commitment does not stop the others being kept alive", async () => {
  const f = fixture({ [ID]: "missing", [ID2]: NEAR });
  const extend: Extender = async (_options, id) => {
    f.state[id] = { instance: 1000 + 500_000, code: 1000 + 500_000 };
  };
  const report = await check(options({ contractIds: [ID, ID2] }), f.server, extend);
  assert.deepEqual(report.contracts.map((c) => [c.id, c.outcome]), [[ID, "unreadable"], [ID2, "extended"]]);
  assert.equal(report.failures, 1);
  assert.equal(exitStatus(report), 1, "the unreadable one still fails the run");
});

test("new options parse, and a secret-env run needs the variable to exist", () => {
  const parsed = parseArgs(["--alert-days", "5", "--report", "r.json", "--alert", "--secret-env", "K", ID], { K: "S" }) as Options;
  assert.equal(parsed.alertDays, 5);
  assert.equal(parsed.report, "r.json");
  assert.equal(parsed.alert, true);
  assert.equal(parsed.secretEnv, "K");
  assert.throws(() => parseArgs(["--secret-env", "K", ID], {}), /environment variable that is not set/);
  assert.throws(() => parseArgs([ID], {}), /--secret-env/);
  assert.equal((parseArgs(["--dry-run", ID], {}) as Options).alertDays, 3);
});

// ---------------------------------------------------------------------------
// extending through the SDK
// ---------------------------------------------------------------------------

test("the SDK extender builds a signed ExtendFootprintTtl over the instance and code entries", async () => {
  const keeper = Keypair.random();
  const sent: any[] = [];
  const server: any = {
    async getLedgerEntries() {
      return {
        latestLedger: 1000,
        entries: [{
          key: { type: "contractData" },
          liveUntilLedgerSeq: 1100,
          val: { type: "contractData", value: { val: { type: "scvContractInstance", value: { executable: { type: "contractExecutableWasm", wasmHash } } } } },
        }],
      };
    },
    async getAccount(address: string) {
      assert.equal(address, keeper.publicKey());
      return new Account(address, "41");
    },
    async getNetwork() {
      return { passphrase: Networks.TESTNET };
    },
    async prepareTransaction(tx: unknown) {
      return tx;
    },
    async sendTransaction(tx: unknown) {
      sent.push(tx);
      return { status: "PENDING", hash: "abc" };
    },
    async getTransaction() {
      return { status: "SUCCESS" };
    },
  };

  await extendWithSdk(options({ secretEnv: "K", ledgersToExtend: 123_456 }), ID, server, { K: keeper.secret() });

  const [tx] = sent;
  assert.equal(tx.operations[0].type, "extendFootprintTtl");
  assert.equal(tx.operations[0].extendTo, 123_456);
  assert.equal(tx.signatures.length, 1);
  const footprint = tx.toEnvelope().v1.tx.ext.value.resources.footprint;
  assert.equal(footprint.readOnly.length, 2, "the instance entry and the Wasm-code entry");
  assert.deepEqual(footprint.readOnly.map((k: any) => k.type), ["contractData", "contractCode"]);
  assert.equal(footprint.readWrite.length, 0);
});

test("the SDK extender reports a rejected or failed transaction", async () => {
  const keeper = Keypair.random();
  const base: any = {
    async getLedgerEntries() {
      return {
        latestLedger: 1,
        entries: [{ key: { type: "contractData" }, liveUntilLedgerSeq: 5, val: { type: "contractData", value: { val: { type: "scvContractInstance", value: { executable: { type: "contractExecutableWasm", wasmHash } } } } } }],
      };
    },
    async getAccount(a: string) { return new Account(a, "1"); },
    async getNetwork() { return { passphrase: Networks.TESTNET }; },
    async prepareTransaction(tx: unknown) { return tx; },
  };
  const env = { K: keeper.secret() };
  await assert.rejects(
    extendWithSdk(options({ secretEnv: "K" }), ID, { ...base, sendTransaction: async () => ({ status: "ERROR", hash: "h" }) }, env),
    /network rejected the extension/,
  );
  await assert.rejects(
    extendWithSdk(options({ secretEnv: "K" }), ID, { ...base, sendTransaction: async () => ({ status: "PENDING", hash: "h" }), getTransaction: async () => ({ status: "FAILED" }) }, env),
    /failed on-chain/,
  );
  await assert.rejects(extendWithSdk(options({ secretEnv: "K" }), ID, base, {}), /is not set/);
});

// ---------------------------------------------------------------------------
// alert delivery
// ---------------------------------------------------------------------------

function failingReport() {
  return checkOne(NEAR, failing).then((r) => r.report);
}
async function healthyReport() {
  return (await checkOne(FAR, failing)).report;
}

/** A GitHub double that remembers its issues. */
function github(openIssues: Array<{ number: number; pull_request?: unknown }> = []) {
  const calls: Array<{ method: string; url: string; body?: any }> = [];
  const fetchFn: FetchLike = async (url, init) => {
    const body = init.body ? JSON.parse(init.body) : undefined;
    calls.push({ method: init.method, url, body });
    const respond = (status: number, json: unknown) => ({ ok: status < 400, status, json: async () => json, text: async () => JSON.stringify(json) });
    if (url.includes("/issues?")) return respond(200, openIssues);
    if (url.endsWith("/labels")) return respond(201, {});
    if (init.method === "POST" && url.endsWith("/issues")) return respond(201, { number: 77 });
    return respond(200, {});
  };
  return { calls, fetchFn };
}

const ENV = { GITHUB_TOKEN: "tkn", GITHUB_REPOSITORY: "Agrisettle/HarvestLock-Contracts" };

test("the alert message names the commitment, why, and how long it has", async () => {
  const message = alertMessage(await failingReport())!;
  assert.match(message.body, new RegExp(ID));
  assert.match(message.body, /extension failed and expiry is close/);
  assert.match(message.body, /insufficient balance/);
  assert.equal(alertMessage(await healthyReport()), null);
});

test("a failing run opens one labelled issue, and a second run comments on it instead", async () => {
  const report = await failingReport();

  const first = github([]);
  const log1 = await deliverAlerts(report, ENV, first.fetchFn);
  assert.deepEqual(log1, ["opened alert issue #77"]);
  const created = first.calls.find((c) => c.method === "POST" && c.url.endsWith("/issues"))!;
  assert.deepEqual(created.body.labels, [ALERT_LABEL]);
  assert.ok(first.calls.some((c) => c.url.endsWith("/labels")), "the label is created if it is missing");
  assert.ok(first.calls[0].url.startsWith("https://api.github.com/repos/Agrisettle/HarvestLock-Contracts/"));

  const second = github([{ number: 12 }, { number: 13, pull_request: {} }]);
  const log2 = await deliverAlerts(report, ENV, second.fetchFn);
  assert.deepEqual(log2, ["commented on alert issue #12"]);
  assert.ok(!second.calls.some((c) => c.method === "POST" && c.url.endsWith("/issues")), "no duplicate issue");
});

test("a healthy run closes an open alert issue and otherwise stays quiet", async () => {
  const report = await healthyReport();
  const open = github([{ number: 12 }]);
  assert.deepEqual(await deliverAlerts(report, ENV, open.fetchFn), ["closed alert issue #12: everything recovered"]);
  assert.deepEqual(open.calls.at(-1)!.body, { state: "closed", state_reason: "completed" });

  const none = github([]);
  assert.deepEqual(await deliverAlerts(report, ENV, none.fetchFn), ["no alerts, and no open alert issue"]);
  assert.equal(none.calls.length, 1, "only the lookup");
});

test("the webhook gets a Slack-compatible message, and its URL never appears in an error", async () => {
  const report = await failingReport();
  const posted: any[] = [];
  const ok: FetchLike = async (url, init) => {
    posted.push({ url, body: JSON.parse(init.body!) });
    return { ok: true, status: 200, json: async () => ({}), text: async () => "" };
  };
  const env = { TTL_ALERT_WEBHOOK: "https://hooks.example/secret-path" };
  assert.deepEqual(await deliverAlerts(report, env, ok), ["posted to the alert webhook"]);
  assert.match(posted[0].body.text, /TTL keeper/);

  const down: FetchLike = async () => ({ ok: false, status: 500, json: async () => ({}), text: async () => "" });
  await assert.rejects(deliverAlerts(report, env, down), (error: Error) => {
    assert.match(error.message, /could not deliver the alert: webhook: HTTP 500/);
    assert.doesNotMatch(error.message, /secret-path/);
    return true;
  });
});

test("an alert with nowhere to go is an error, not silence", async () => {
  await assert.rejects(deliverAlerts(await failingReport(), {}, github().fetchFn), /no alert channel is configured/);
  assert.deepEqual(await deliverAlerts(await healthyReport(), {}, github().fetchFn), ["no alerts, and no alert channel configured"]);
});

test("a GitHub failure surfaces instead of being swallowed", async () => {
  const forbidden: FetchLike = async () => ({ ok: false, status: 403, json: async () => ({}), text: async () => "Resource not accessible by integration" });
  await assert.rejects(deliverAlerts(await failingReport(), ENV, forbidden), /GitHub GET .* failed: 403 Resource not accessible/);
});
