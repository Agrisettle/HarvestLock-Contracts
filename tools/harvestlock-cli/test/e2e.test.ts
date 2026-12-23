// End-to-end: drives a real Soroban network through the CLI.
//
// Skipped unless HARVESTLOCK_E2E=1, because it needs a network and the escrow
// WASM built:
//
//   stellar contract build                                              # repo root
//   docker run --rm -p 8000:8000 stellar/quickstart --local --enable rpc
//   HARVESTLOCK_E2E=1 npm run test:e2e
//
// The default network is a local quickstart node (`standalone`), where fees
// are cheap. Public testnet is possible with HARVESTLOCK_E2E_NETWORK=testnet
// but, at the testnet fee rates seen in December 2026, `initialize` of the
// current contract needs a resource fee above what a transaction's 32-bit fee
// field can hold (the contract extends its own TTL, which is rented by size),
// so the run stops at `build initialize` with that error.
//
// A fresh escrow is deployed and then handled only through `harvestlock`:
// the three-party `initialize` (cooperative and warehouse sign their own
// authorization entries, the buyer signs the envelope last), `lock`, and the
// read commands in between. The deploy itself uses the SDK, since the CLI
// acts on existing commitments.

import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  Address,
  Asset,
  BASE_FEE,
  Keypair,
  Operation,
  TransactionBuilder,
  contract,
  rpc,
  scValToNative,
} from "@stellar/stellar-sdk";

import { defaultDeps, run } from "../src/cli.ts";
import { PRESETS } from "../src/network.ts";

const enabled = process.env.HARVESTLOCK_E2E === "1";
const networkName = process.env.HARVESTLOCK_E2E_NETWORK ?? "standalone";
const preset = PRESETS[networkName];
const wasmPath =
  process.env.HARVESTLOCK_E2E_WASM ??
  fileURLToPath(new URL("../../../target/wasm32v1-none/release/harvestlock_escrow.wasm", import.meta.url));

const rpcUrl = process.env.STELLAR_RPC_URL ?? preset.rpcUrl!;
const server = new rpc.Server(rpcUrl, { allowHttp: rpcUrl.startsWith("http://") });

async function confirm(hash: string) {
  for (let i = 0; i < 60; i += 1) {
    const result = await server.getTransaction(hash);
    if (result.status !== rpc.Api.GetTransactionStatus.NOT_FOUND) {
      assert.equal(result.status, rpc.Api.GetTransactionStatus.SUCCESS, `transaction ${hash} did not succeed`);
      return result;
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
  throw new Error(`transaction ${hash} was not confirmed in time`);
}

async function sdkSend(source: Keypair, operation: ReturnType<typeof Operation.invokeHostFunction>) {
  const tx = new TransactionBuilder(await server.getAccount(source.publicKey()), {
    fee: BASE_FEE,
    networkPassphrase: preset.passphrase,
  })
    .addOperation(operation)
    .setTimeout(120)
    .build();
  const prepared = await server.prepareTransaction(tx);
  prepared.sign(source);
  const sent = await server.sendTransaction(prepared);
  assert.notEqual(sent.status, "ERROR", `send failed: ${JSON.stringify(sent.errorResult)}`);
  return confirm(sent.hash);
}

async function fund(account: Keypair) {
  const { friendbotUrl } = await server.getNetwork();
  assert.ok(friendbotUrl, "the network has no friendbot, so test accounts cannot be funded");
  const response = await fetch(`${friendbotUrl.replace(/\/$/, "")}?addr=${account.publicKey()}`);
  assert.ok(response.ok, `friendbot refused ${account.publicKey()}: ${response.status}`);
}

/** Runs the real CLI in-process, with secrets passed only through the environment. */
async function harvestlock(env: Record<string, string>, ...argv: string[]) {
  let stdout = "";
  let stderr = "";
  const deps = defaultDeps();
  deps.stdout = (t) => (stdout += t);
  deps.stderr = (t) => (stderr += t);
  deps.io.env = { ...process.env, ...env, HARVESTLOCK_NETWORK: networkName, STELLAR_RPC_URL: rpcUrl };
  deps.io.readStdin = async () => "";
  const code = await run(argv, deps);
  assert.equal(code, 0, `harvestlock ${argv.join(" ")} exited ${code}: ${stderr}`);
  return { stdout, stderr };
}

test("deploys an escrow and takes it from Draft to Locked through the CLI", { skip: !enabled, timeout: 600_000 }, async () => {
  const buyer = Keypair.random();
  const cooperative = Keypair.random();
  const warehouse = Keypair.random();
  await Promise.all([fund(buyer), fund(cooperative), fund(warehouse)]);

  // The native-asset contract is the settlement token: every funded account holds it.
  const token = Asset.native().contractId(preset.passphrase);
  try {
    await sdkSend(buyer, Operation.createStellarAssetContract({ asset: Asset.native() }));
  } catch {
    // Already deployed, as on testnet.
  }

  const wasm = await readFile(wasmPath);
  const uploaded = await sdkSend(buyer, Operation.uploadContractWasm({ wasm }));
  assert.ok(uploaded.returnValue);
  const wasmHash = Buffer.from(scValToNative(uploaded.returnValue) as Uint8Array);
  const created = await sdkSend(
    buyer,
    Operation.createCustomContract({
      address: new Address(buyer.publicKey()),
      wasmHash,
      salt: randomBytes(32),
    }),
  );
  const contractId = Address.fromScVal(created.returnValue!).toString();

  const env = {
    BUYER: buyer.secret(),
    COOP: cooperative.secret(),
    WAREHOUSE: warehouse.secret(),
  };

  // --- initialize: three parties, signed one after another, source last ---
  // The terms struct has grown over the contract's life, so ask the WASM under
  // test which fields it has instead of hard-coding one version's shape.
  const everyTerm: Record<string, unknown> = {
    total_amount: 100_000_000,
    advance1_bps: 1500,
    advance2_bps: 2000,
    claim_window_secs: 3600,
    remainder_window_secs: 3600,
    delivery_window_secs: 86_400,
    contracted_quantity: 1000,
    grade_price_bps: [10_000, 9000, 7500],
    floor_price_per_unit: 0,
    caller_bounty_bps: 0,
    draft_expiry_secs: 0,
    // Older contracts took an absolute deadline where newer ones take a window.
    delivery_deadline: Math.floor(Date.now() / 1000) + 86_400,
  };
  const spec = contract.Spec.fromWasm(wasm);
  const inputs = spec.getFunc("initialize").inputs.map((i) => String(i.name));
  const pick = (names: string[]) =>
    Object.fromEntries(
      names.map((name) => {
        assert.ok(name in everyTerm, `initialize takes a term this test does not know: ${name}`);
        return [name, everyTerm[name]];
      }),
    );
  const parties = ["buyer", "cooperative", "warehouse_operator", "token", "oracle_config"];
  let termArgs: Record<string, unknown>;
  if (inputs.includes("terms")) {
    // Newer contracts: one `terms` struct.
    const struct = spec.entries.find((e) => e.type === "scSpecEntryUdtStructV0" && String(e.udtStructV0.name) === "CommitmentTerms");
    assert.ok(struct && struct.type === "scSpecEntryUdtStructV0", "the contract has no CommitmentTerms struct");
    termArgs = { terms: pick(struct.udtStructV0.fields.map((f) => String(f.name))) };
  } else {
    // Older contracts: the terms are flat arguments.
    termArgs = pick(inputs.filter((n) => !parties.includes(n)));
  }
  const built = await harvestlock(
    env,
    "build", "initialize",
    "--contract-id", contractId,
    "--source", buyer.publicKey(),
    "--no-check",
    "--args-json", JSON.stringify({
      buyer: buyer.publicKey(),
      cooperative: cooperative.publicKey(),
      warehouse_operator: warehouse.publicKey(),
      token,
      ...termArgs,
      oracle_config: null,
    }),
  );
  let tx = built.stdout.trim();
  for (const signer of ["COOP", "WAREHOUSE", "BUYER"]) {
    tx = (await harvestlock(env, "sign", "--signer", `env:${signer}`, tx)).stdout.trim();
  }
  const initialized = await harvestlock(env, "submit", tx);
  assert.match(initialized.stdout, /^success /);

  // --- read it back ---
  let view = JSON.parse((await harvestlock(env, "inspect", contractId, "--json")).stdout);
  assert.equal(view.view.status, "Draft");
  assert.equal(view.view.parties.buyer, buyer.publicKey());
  assert.equal(view.view.terms.total_amount, "100000000");

  const actions = JSON.parse((await harvestlock(env, "actions", contractId, "--json")).stdout);
  const lock = actions.actions.find((a: { function: string }) => a.function === "lock");
  assert.ok(lock, `lock should be available in Draft, got ${actions.actions.map((a: { function: string }) => a.function)}`);
  assert.equal(lock.auth, "Buyer");

  // --- lock: the buyer signs as the source ---
  const lockTx = (await harvestlock(env, "build", "lock", "--contract-id", contractId, "--source", buyer.publicKey())).stdout.trim();
  const signed = (await harvestlock(env, "sign", "--signer", "env:BUYER", lockTx)).stdout.trim();
  assert.match((await harvestlock(env, "submit", signed)).stdout, /^success /);

  view = JSON.parse((await harvestlock(env, "inspect", contractId, "--json")).stdout);
  assert.equal(view.view.status, "Locked");

  // --- the events tell the same story ---
  const events = JSON.parse((await harvestlock(env, "timeline", contractId, "--json")).stdout).events;
  const names = events.map((e: { event: string }) => e.event);
  assert.ok(names.includes("commitment_created"), `events: ${names}`);
  const transition = events.find((e: { event: string }) => e.event === "status_changed");
  assert.deepEqual([transition.data.from, transition.data.to], ["Draft", "Locked"]);

  // --- a build for an action the state does not allow fails with the contract's own error ---
  await assert.rejects(
    harvestlock(env, "build", "settle", "--contract-id", contractId, "--source", buyer.publicKey()),
    /simulation of settle failed/,
  );
});
