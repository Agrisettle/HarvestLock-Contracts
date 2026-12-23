import assert from "node:assert/strict";
import test from "node:test";

import {
  Account,
  Address,
  Keypair,
  Networks,
  Operation,
  TransactionBuilder,
  nativeToScVal,
  xdr,
} from "@stellar/stellar-sdk";

import { UsageError, parseArgs } from "../src/args.ts";
import { USAGE, run, type RunDeps } from "../src/cli.ts";
import { actionRow, renderActions, renderTree, toPlain, variantName } from "../src/render.ts";
import { parseArgPair } from "../src/commands.ts";
import { resolveNetwork } from "../src/network.ts";
import { parseSigner, signWithSecret, signWithStellarCli } from "../src/signer.ts";
import { documentedName, type Chain } from "../src/chain.ts";

const CONTRACT = Address.contract(Buffer.alloc(32, 7)).toString();

// ---------------------------------------------------------------------------
// arguments and networks
// ---------------------------------------------------------------------------

test("parses commands, options, repeated --arg and inline values", () => {
  const args = parseArgs(["build", "reassign_buyer", "--arg", "new_buyer=GABC", "--arg=x=1", "-c", CONTRACT, "--json"]);
  assert.equal(args.command, "build");
  assert.deepEqual(args.positionals, ["reassign_buyer"]);
  assert.deepEqual(args.values.get("arg"), ["new_buyer=GABC", "x=1"]);
  assert.deepEqual(args.values.get("contract-id"), [CONTRACT]);
  assert.ok(args.flags.has("json"));
});

test("rejects unknown commands and options, and a missing value", () => {
  assert.throws(() => parseArgs(["frobnicate"]), UsageError);
  assert.throws(() => parseArgs(["inspect", "--bogus"]), /unknown option: --bogus/);
  assert.throws(() => parseArgs(["inspect", "--network"]), /requires a value/);
  assert.throws(() => parseArgs(["inspect", "--json=1"]), /does not take a value/);
});

test("resolves networks from flags, then environment, defaulting to testnet", () => {
  const none = parseArgs(["inspect"]);
  assert.equal(resolveNetwork(none, {}).name, "testnet");
  assert.equal(resolveNetwork(none, { HARVESTLOCK_NETWORK: "local" }).name, "standalone");
  assert.equal(resolveNetwork(parseArgs(["inspect", "-n", "futurenet"]), { HARVESTLOCK_NETWORK: "local" }).name, "futurenet");
  assert.equal(resolveNetwork(parseArgs(["inspect", "--rpc-url", "http://x/rpc"]), {}).rpcUrl, "http://x/rpc");
});

test("mainnet and custom networks insist on the details no preset can supply", () => {
  assert.throws(() => resolveNetwork(parseArgs(["inspect", "-n", "mainnet"]), {}), /needs --rpc-url/);
  assert.equal(resolveNetwork(parseArgs(["inspect", "-n", "mainnet", "--rpc-url", "https://rpc"]), {}).passphrase, Networks.PUBLIC);
  assert.throws(() => resolveNetwork(parseArgs(["inspect", "-n", "nowhere"]), {}), /unknown network/);
  const custom = resolveNetwork(
    parseArgs(["inspect", "-n", "mine", "--rpc-url", "http://h/rpc", "--passphrase", "My Net"]),
    {},
  );
  assert.deepEqual(custom, { name: "mine", rpcUrl: "http://h/rpc", passphrase: "My Net" });
});

// ---------------------------------------------------------------------------
// rendering
// ---------------------------------------------------------------------------

test("normalises decoded values: bigints, bytes, maps and enum variants", () => {
  assert.equal(toPlain(10n ** 20n), "100000000000000000000");
  assert.equal(toPlain(new Uint8Array([1, 255])), "01ff");
  assert.deepEqual(toPlain(new Map([["a", 1n]])), { a: "1" });
  assert.equal(toPlain({ tag: "Locked", values: undefined }), "Locked");
  // What the SDK really returns for a unit variant (seen on testnet): no `values` key at all.
  assert.equal(toPlain({ tag: "Advance1Released" }), "Advance1Released");
  assert.deepEqual(toPlain({ status: { tag: "Locked" }, tag: "not an enum, it has other fields", x: 1 }), {
    status: "Locked",
    tag: "not an enum, it has other fields",
    x: 1,
  });
  assert.deepEqual(toPlain({ tag: "Inclusive", values: [5n] }), { Inclusive: ["5"] });
  assert.equal(variantName({ tag: "Buyer", values: [] }), "Buyer");
});

test("turns an Action into a row with a readable deadline", () => {
  const inclusive = actionRow({
    function: "claim_advance_1",
    auth: { tag: "Cooperative", values: [] },
    deadline: { tag: "Inclusive", values: [1_800_000_000n] },
  });
  assert.equal(inclusive.function, "claim_advance_1");
  assert.equal(inclusive.auth, "Cooperative");
  assert.deepEqual(inclusive.deadline, { kind: "inclusive", at: "1800000000", iso: "2027-01-15T08:00:00.000Z" });

  const none = actionRow({ function: "lock", auth: { tag: "Buyer" }, deadline: { tag: "None" } });
  assert.deepEqual(none.deadline, { kind: "none" });

  const text = renderActions([inclusive, none]);
  assert.match(text, /claim_advance_1\s+Cooperative\s+until 2027-01-15T08:00:00.000Z \(inclusive\)/);
  assert.match(text, /lock\s+Buyer\s+-/);
  assert.match(renderActions([]), /No action is available/);
});

test("renders nested data as indented lines and annotates timestamps", () => {
  const text = renderTree({ status: { tag: "Locked", values: [] }, created_at: 1_800_000_000n, parties: { buyer: "GBUYER" }, empty: [] });
  assert.match(text, /^status: Locked$/m);
  assert.match(text, /^created_at: 1800000000  \(2027-01-15T08:00:00.000Z\)$/m);
  assert.match(text, /^parties:\n  buyer: GBUYER$/m);
  assert.match(text, /^empty: \(none\)$/m);
});

test("--arg values are JSON when they parse and text otherwise", () => {
  assert.deepEqual(parseArgPair("n=42"), ["n", 42]);
  assert.deepEqual(parseArgPair("flag=true"), ["flag", true]);
  assert.deepEqual(parseArgPair("who=GABC"), ["who", "GABC"]);
  assert.deepEqual(parseArgPair("eq=a=b"), ["eq", "a=b"]);
  assert.throws(() => parseArgPair("novalue"), /name=value/);
});

test("an event is named by its topic-0 symbol, as docs/events.md has it, not by its Rust type", () => {
  assert.equal(documentedName(xdr.ScVal.scvSymbol("status_changed"), "StatusChanged"), "status_changed");
  assert.equal(documentedName(xdr.ScVal.scvU32(1), "StatusChanged"), "StatusChanged", "a non-symbol first topic falls back");
  assert.equal(documentedName(undefined, "StatusChanged"), "StatusChanged");
});

// ---------------------------------------------------------------------------
// signers
// ---------------------------------------------------------------------------

test("accepts env:, key: and ledger signers, and refuses a secret key on the command line", () => {
  assert.deepEqual(parseSigner("env:BUYER_SECRET"), { kind: "env", name: "BUYER_SECRET" });
  assert.deepEqual(parseSigner("key:alice"), { kind: "key", name: "alice" });
  assert.deepEqual(parseSigner("ledger"), { kind: "ledger" });
  assert.throws(() => parseSigner(undefined), /--signer is required/);
  assert.throws(() => parseSigner("env:"), /unrecognised signer/);
  assert.throws(() => parseSigner(Keypair.random().secret()), /must not be passed on the command line/);
});

function chainWith(latest = 1000): Chain {
  return {
    network: { name: "testnet", rpcUrl: "https://rpc.test", passphrase: Networks.TESTNET },
    server: { getLatestLedger: async () => ({ id: "x", protocolVersion: 30, sequence: latest }) } as unknown as Chain["server"],
  };
}

/** A contract-call transaction with one address-credential auth entry per signer. */
function transactionNeedingAuth(source: Keypair, parties: Keypair[]): string {
  const args = new xdr.InvokeContractArgs({
    contractAddress: new Address(CONTRACT).toScAddress(),
    functionName: "reassign_buyer",
    args: [],
  });
  const entry = (who: Keypair) =>
    new xdr.SorobanAuthorizationEntry({
      credentials: xdr.SorobanCredentials.sorobanCredentialsAddress(
        new xdr.SorobanAddressCredentials({
          address: new Address(who.publicKey()).toScAddress(),
          nonce: xdr.Int64.fromString("1"),
          signatureExpirationLedger: 0,
          signature: xdr.ScVal.scvVoid(),
        }),
      ),
      rootInvocation: new xdr.SorobanAuthorizedInvocation({
        function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(args),
        subInvocations: [],
      }),
    });
  return new TransactionBuilder(new Account(source.publicKey(), "7"), { fee: "100", networkPassphrase: Networks.TESTNET })
    .addOperation(Operation.invokeHostFunction({ func: xdr.HostFunction.hostFunctionTypeInvokeContract(args), auth: parties.map(entry) }))
    .setTimeout(60)
    .build()
    .toXDR();
}

function authState(xdrBase64: string) {
  const tx = TransactionBuilder.fromXDR(xdrBase64, Networks.TESTNET) as import("@stellar/stellar-sdk").Transaction;
  const auth = (tx.operations[0] as { auth: xdr.SorobanAuthorizationEntry[] }).auth;
  return {
    signedEntries: auth.filter((e) => (e.credentials as any).value.signature.type !== "scvVoid").length,
    envelopeSignatures: tx.signatures.length,
    expiries: auth.map((e) => (e.credentials as any).value.signatureExpirationLedger as number),
  };
}

test("signs each party's own authorization entry, then the source signs the envelope last", async () => {
  const source = Keypair.random();
  const buyer = Keypair.random();
  const coop = Keypair.random();
  const chain = chainWith(1000);
  const warnings: string[] = [];

  let current = transactionNeedingAuth(source, [buyer, coop]);
  let outcome = await signWithSecret(chain, current, buyer, 100, warnings);
  assert.deepEqual([outcome.authEntries, outcome.envelope], [1, false]);
  current = outcome.xdr;

  outcome = await signWithSecret(chain, current, coop, 100, warnings);
  assert.deepEqual([outcome.authEntries, outcome.envelope], [1, false]);
  current = outcome.xdr;

  let state = authState(current);
  assert.equal(state.signedEntries, 2);
  assert.equal(state.envelopeSignatures, 0);
  assert.deepEqual(state.expiries, [1100, 1100], "signatures stay valid for --auth-ledgers past the latest ledger");

  outcome = await signWithSecret(chain, current, source, 100, warnings);
  assert.deepEqual([outcome.authEntries, outcome.envelope], [0, true]);
  state = authState(outcome.xdr);
  assert.equal(state.signedEntries, 2);
  assert.equal(state.envelopeSignatures, 1);
  assert.deepEqual(warnings, []);
});

test("a party who signs after the source invalidates the envelope signature, so it is dropped with a warning", async () => {
  const source = Keypair.random();
  const buyer = Keypair.random();
  const chain = chainWith();
  const warnings: string[] = [];

  const sourceFirst = (await signWithSecret(chain, transactionNeedingAuth(source, [buyer]), source, 100, warnings)).xdr;
  assert.equal(authState(sourceFirst).envelopeSignatures, 1);

  const after = await signWithSecret(chain, sourceFirst, buyer, 100, warnings);
  assert.equal(authState(after.xdr).envelopeSignatures, 0);
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /source account must sign last/);
});

test("refuses a key that has nothing to sign, and does not re-sign an entry", async () => {
  const source = Keypair.random();
  const buyer = Keypair.random();
  const stranger = Keypair.random();
  const chain = chainWith();

  await assert.rejects(signWithSecret(chain, transactionNeedingAuth(source, [buyer]), stranger, 100, []), /has nothing to sign/);

  const once = (await signWithSecret(chain, transactionNeedingAuth(source, [buyer]), buyer, 100, [])).xdr;
  await assert.rejects(signWithSecret(chain, once, buyer, 100, []), /has nothing to sign/);
});

test("key: and ledger signers hand the transaction to `stellar tx sign` over stdin", async () => {
  const calls: Array<{ bin: string; args: string[]; input: string }> = [];
  const runner = async (bin: string, args: string[], input: string) => {
    calls.push({ bin, args, input });
    return { code: 0, stdout: "a line before\nSIGNEDXDR\n", stderr: "" };
  };
  const chain = chainWith();

  const viaKey = await signWithStellarCli(chain, "UNSIGNED", { kind: "key", name: "alice" }, { bin: "stellar", run: runner });
  assert.equal(viaKey.xdr, "SIGNEDXDR");
  assert.deepEqual(calls[0].args, [
    "tx", "sign", "--sign-with-key", "alice",
    "--network-passphrase", Networks.TESTNET, "--rpc-url", "https://rpc.test",
  ]);
  assert.equal(calls[0].input, "UNSIGNED");

  await signWithStellarCli(chain, "UNSIGNED", { kind: "ledger" }, { bin: "/opt/stellar", hdPath: "2", run: runner });
  assert.equal(calls[1].bin, "/opt/stellar");
  assert.deepEqual(calls[1].args.slice(0, 5), ["tx", "sign", "--sign-with-ledger", "--hd-path", "2"]);
});

test("reports a failing or missing Stellar CLI plainly", async () => {
  const chain = chainWith();
  await assert.rejects(
    signWithStellarCli(chain, "X", { kind: "ledger" }, { bin: "stellar", run: async () => ({ code: 1, stdout: "", stderr: "device locked" }) }),
    /stellar tx sign failed \(exit 1\): device locked/,
  );
  await assert.rejects(
    signWithStellarCli(chain, "X", { kind: "key", name: "a" }, { bin: "nope", run: async () => { throw new Error("spawn nope ENOENT"); } }),
    /Install the Stellar CLI/,
  );
});

// ---------------------------------------------------------------------------
// the command line as a whole
// ---------------------------------------------------------------------------

function harness(env: NodeJS.ProcessEnv = {}, stdin = "") {
  const out: string[] = [];
  const err: string[] = [];
  const deps: RunDeps = {
    stdout: (t) => out.push(t),
    stderr: (t) => err.push(t),
    // Like the real rpc.Server, creating it does nothing; using it fails.
    makeServer: () =>
      new Proxy({}, {
        get: () => async () => {
          throw new Error("no network in this test");
        },
      }) as never,
    io: {
      env,
      readStdin: async () => stdin,
      readFile: async () => "",
      writeFile: async () => {},
      runStellar: async () => ({ code: 0, stdout: "", stderr: "" }),
      sleep: async () => {},
      now: () => 0,
    },
  };
  return { deps, out: () => out.join(""), err: () => err.join("") };
}

test("--help and --version exit 0; no command is a usage error", async () => {
  let h = harness();
  assert.equal(await run(["--help"], h.deps), 0);
  assert.equal(h.out(), USAGE);

  h = harness();
  assert.equal(await run(["--version"], h.deps), 0);
  assert.match(h.out(), /^\d+\.\d+\.\d+\n$/);

  h = harness();
  assert.equal(await run([], h.deps), 2);
  assert.match(h.err(), /Usage: harvestlock/);
});

test("usage errors exit 2, operational failures exit 1", async () => {
  let h = harness();
  assert.equal(await run(["inspect", "--bogus"], h.deps), 2);
  assert.match(h.err(), /unknown option/);

  h = harness();
  assert.equal(await run(["inspect"], h.deps), 2);
  assert.match(h.err(), /a contract ID is required/);

  h = harness();
  assert.equal(await run(["inspect", "NOTACONTRACT"], h.deps), 2);

  h = harness();
  assert.equal(await run(["inspect", CONTRACT], h.deps), 1, "the fake server throws, which is a runtime failure");
  assert.match(h.err(), /no network in this test/);
});

test("sign reads a transaction from stdin and a secret from the named variable only", async () => {
  const source = Keypair.random();
  const unsigned = transactionNeedingAuth(source, []);
  const fakeServer = { getLatestLedger: async () => ({ sequence: 5 }) } as never;

  const secretSet = harness({ SRC: source.secret() }, `${unsigned}\n`);
  secretSet.deps.makeServer = () => fakeServer;
  assert.equal(await run(["sign", "--signer", "env:SRC"], secretSet.deps), 0);
  assert.equal(authState(secretSet.out().trim()).envelopeSignatures, 1);
  assert.match(secretSet.err(), /signed 0 authorization entries and the transaction envelope/);

  const secretMissing = harness({}, unsigned);
  secretMissing.deps.makeServer = () => fakeServer;
  assert.equal(await run(["sign", "--signer", "env:SRC"], secretMissing.deps), 2);
  assert.match(secretMissing.err(), /SRC is not set/);

  const notAKey = harness({ SRC: "hunter2" }, unsigned);
  notAKey.deps.makeServer = () => fakeServer;
  assert.equal(await run(["sign", "--signer", "env:SRC"], notAKey.deps), 2);
  assert.doesNotMatch(notAKey.err(), /hunter2/, "a bad secret is never echoed");
});

test("--json prints machine-readable output and keeps notes off stdout", async () => {
  const source = Keypair.random();
  const h = harness({ SRC: source.secret() }, transactionNeedingAuth(source, []));
  h.deps.makeServer = () => ({ getLatestLedger: async () => ({ sequence: 5 }) }) as never;
  assert.equal(await run(["sign", "--signer", "env:SRC", "--json"], h.deps), 0);
  const parsed = JSON.parse(h.out());
  assert.equal(parsed.signed_envelope, true);
  assert.match(h.err(), /^signed /);
});

test("nativeToScVal is available for the build path's argument encoding", () => {
  assert.equal(nativeToScVal(5, { type: "u32" }).type, "scvU32");
});
