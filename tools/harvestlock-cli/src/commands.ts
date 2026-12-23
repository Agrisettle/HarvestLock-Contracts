import {
  Contract,
  Keypair,
  TransactionBuilder,
  Transaction,
  FeeBumpTransaction,
  rpc,
  scValToNative,
  xdr,
  BASE_FEE,
} from "@stellar/stellar-sdk";

import { UsageError, integerOption, optionValue, type ParsedArgs } from "./args.ts";
import {
  ChainError,
  explainFailure,
  loadSpec,
  readMethod,
  readTimeline,
  requireContractId,
  type Chain,
} from "./chain.ts";
import { actionRow, renderActions, renderTimeline, renderView, toPlain } from "./render.ts";
import { parseSigner, signWithSecret, signWithStellarCli, type Runner } from "./signer.ts";

export interface Io {
  env: NodeJS.ProcessEnv;
  readStdin(): Promise<string>;
  readFile(path: string): Promise<string>;
  writeFile(path: string, data: string): Promise<void>;
  runStellar: Runner;
  sleep(ms: number): Promise<void>;
  /** Wall clock in milliseconds. */
  now(): number;
}

/** What a command produces: text for people, data for `--json`. */
export interface Output {
  text: string;
  json: unknown;
  /** Notes for stderr: they must not pollute stdout, which is often piped. */
  notes?: string[];
}

function contractIdFrom(args: ParsedArgs, io: Io, positional: string | undefined): string {
  return requireContractId(
    positional ?? optionValue(args, "contract-id") ?? io.env.HARVESTLOCK_CONTRACT_ID,
  );
}

// ---------------------------------------------------------------------------
// inspect / actions / timeline
// ---------------------------------------------------------------------------

export async function inspect(chain: Chain, args: ParsedArgs, io: Io): Promise<Output> {
  const contractId = contractIdFrom(args, io, args.positionals[0]);
  const spec = await loadSpec(chain, contractId);
  const view = await readMethod(chain, spec, contractId, "get_commitment_view");
  return {
    text: renderView(contractId, chain.network.name, view),
    json: { contract_id: contractId, network: chain.network.name, view: toPlain(view) },
  };
}

export async function actions(chain: Chain, args: ParsedArgs, io: Io): Promise<Output> {
  const contractId = contractIdFrom(args, io, args.positionals[0]);
  const spec = await loadSpec(chain, contractId);
  const list = (await readMethod(chain, spec, contractId, "available_actions")) as unknown[];
  const rows = list.map(actionRow);
  return {
    text: renderActions(rows),
    json: { contract_id: contractId, network: chain.network.name, actions: rows },
  };
}

export async function timeline(chain: Chain, args: ParsedArgs, io: Io): Promise<Output> {
  const contractId = contractIdFrom(args, io, args.positionals[0]);
  const spec = await loadSpec(chain, contractId);
  const limit = integerOption(args, "limit", 100);
  if (limit === 0) throw new UsageError("--limit must be greater than zero");
  const startOption = optionValue(args, "start-ledger");
  const { entries, startLedger, latestLedger } = await readTimeline(chain, spec, contractId, {
    startLedger: startOption === undefined ? undefined : integerOption(args, "start-ledger", 0),
    lookback: integerOption(args, "lookback", 20_000),
    limit,
  });
  return {
    text: renderTimeline(contractId, entries, startLedger, latestLedger),
    json: { contract_id: contractId, network: chain.network.name, events: entries.map((e) => toPlain(e)) },
  };
}

// ---------------------------------------------------------------------------
// build
// ---------------------------------------------------------------------------

/** `--arg name=value`: JSON when it parses (numbers, booleans, null), else text. */
export function parseArgPair(pair: string): [string, unknown] {
  const eq = pair.indexOf("=");
  if (eq <= 0) throw new UsageError(`--arg expects name=value, got "${pair}"`);
  const name = pair.slice(0, eq);
  const raw = pair.slice(eq + 1);
  try {
    return [name, JSON.parse(raw)];
  } catch {
    return [name, raw];
  }
}

/**
 * i128/u64 values in `--args-json` arrive as JSON numbers or strings; a
 * string of digits is the only way to write one above 2^53 safely.
 */
function reviveBigInts(value: unknown): unknown {
  if (typeof value === "string" && /^-?\d{16,}$/.test(value)) return BigInt(value);
  if (Array.isArray(value)) return value.map(reviveBigInts);
  if (value && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, reviveBigInts(v)]));
  }
  return value;
}

export async function build(chain: Chain, args: ParsedArgs, io: Io): Promise<Output> {
  const method = args.positionals[0];
  if (!method) throw new UsageError("build needs a method name, e.g. `harvestlock build lock --source G...`");
  const contractId = contractIdFrom(args, io, undefined);
  const source = optionValue(args, "source") ?? io.env.HARVESTLOCK_SOURCE;
  if (!source) throw new UsageError("build needs --source: the account that will submit the transaction");

  const spec = await loadSpec(chain, contractId);
  const known = spec.funcs().map((f) => String(f.name));
  if (!known.includes(method)) {
    throw new UsageError(`${contractId} has no method "${method}". Methods: ${known.sort().join(", ")}`);
  }

  const notes: string[] = [];
  if (!args.flags.has("no-check")) {
    // A mistake here costs a failed transaction, so say so before building.
    try {
      const current = (await readMethod(chain, spec, contractId, "available_actions")) as unknown[];
      if (!current.map(actionRow).some((a) => a.function === method)) {
        notes.push(
          `warning: "${method}" is not in available_actions for the commitment's current state; ` +
            "simulation will probably fail. Pass --no-check to skip this check.",
        );
      }
    } catch {
      // A contract without the view (an older deployment) is still buildable.
    }
  }

  const named: Record<string, unknown> = args.values.has("args-json")
    ? (reviveBigInts(JSON.parse(optionValue(args, "args-json")!)) as Record<string, unknown>)
    : {};
  for (const pair of args.values.get("arg") ?? []) {
    const [name, value] = parseArgPair(pair);
    named[name] = value;
  }

  let scArgs: xdr.ScVal[];
  try {
    scArgs = spec.funcArgsToScVals(method, named);
  } catch (error) {
    const wanted = spec
      .getFunc(method)
      .inputs.map((i) => String(i.name))
      .join(", ");
    throw new UsageError(
      `could not encode the arguments of ${method}: ${error instanceof Error ? error.message : String(error)}` +
        (wanted ? ` (expects: ${wanted})` : " (it takes no arguments)"),
    );
  }

  const account = await chain.server.getAccount(source);
  const tx = new TransactionBuilder(account, {
    fee: optionValue(args, "fee") ?? BASE_FEE,
    networkPassphrase: chain.network.passphrase,
  })
    .addOperation(new Contract(contractId).call(method, ...scArgs))
    .setTimeout(integerOption(args, "timeout", 300))
    .build();

  let prepared: Transaction | FeeBumpTransaction;
  try {
    prepared = await chain.server.prepareTransaction(tx);
  } catch (error) {
    throw new ChainError(
      `simulation of ${method} failed: ${explainFailure(spec, error instanceof Error ? error.message : String(error))}`,
    );
  }

  const encoded = prepared.toXDR();
  const out = optionValue(args, "out");
  if (out) {
    await io.writeFile(out, `${encoded}\n`);
    notes.push(`wrote the unsigned transaction to ${out}`);
  }
  return {
    text: out ? "" : `${encoded}\n`,
    json: { contract_id: contractId, method, source, xdr: encoded },
    notes,
  };
}

// ---------------------------------------------------------------------------
// sign / submit
// ---------------------------------------------------------------------------

async function transactionInput(args: ParsedArgs, io: Io): Promise<string> {
  const file = optionValue(args, "file");
  const given = args.positionals[0];
  let raw: string;
  if (file) raw = await io.readFile(file);
  else if (given && given !== "-") raw = given;
  else raw = await io.readStdin();
  const trimmed = raw.trim();
  if (!trimmed) throw new UsageError("no transaction given: pass base64 XDR, --file, or pipe it on stdin");
  return trimmed;
}

export async function sign(chain: Chain, args: ParsedArgs, io: Io): Promise<Output> {
  const signer = parseSigner(optionValue(args, "signer"));
  const input = await transactionInput(args, io);
  const warnings: string[] = [];

  let result;
  if (signer.kind === "env") {
    const secret = io.env[signer.name];
    if (!secret) throw new UsageError(`environment variable ${signer.name} is not set`);
    let keypair: Keypair;
    try {
      keypair = Keypair.fromSecret(secret.trim());
    } catch {
      throw new UsageError(`${signer.name} does not hold a valid secret key (S...)`);
    }
    result = await signWithSecret(chain, input, keypair, integerOption(args, "auth-ledgers", 100), warnings);
  } else {
    result = await signWithStellarCli(chain, input, signer, {
      bin: optionValue(args, "stellar-bin") ?? io.env.STELLAR_BIN ?? "stellar",
      hdPath: optionValue(args, "hd-path"),
      run: io.runStellar,
    });
  }

  const notes = warnings.map((w) => `warning: ${w}`);
  if (signer.kind === "env") {
    notes.push(
      `signed ${result.authEntries} authorization entr${result.authEntries === 1 ? "y" : "ies"}` +
        `${result.envelope ? " and the transaction envelope" : ""}`,
    );
  }
  return {
    text: `${result.xdr}\n`,
    json: { xdr: result.xdr, signed_auth_entries: result.authEntries, signed_envelope: result.envelope },
    notes,
  };
}

function resultCode(b64: string | undefined): string | undefined {
  if (!b64) return undefined;
  try {
    return xdr.TransactionResult.fromXDR(b64, "base64").result.type;
  } catch {
    return undefined;
  }
}

export async function submit(chain: Chain, args: ParsedArgs, io: Io): Promise<Output> {
  const input = await transactionInput(args, io);
  const tx = TransactionBuilder.fromXDR(input, chain.network.passphrase);
  const waitSeconds = integerOption(args, "wait", 30);

  const sent = await chain.server.sendTransaction(tx);
  if (sent.status === "ERROR" || sent.status === "TRY_AGAIN_LATER") {
    const code = resultCode(sent.errorResult?.toXDR("base64"));
    throw new ChainError(
      `the network rejected the transaction (${sent.status}${code ? `: ${code}` : ""}). ` +
        "Check that every required party has signed, and that the source account's sequence is current.",
    );
  }

  const deadline = io.now() + waitSeconds * 1000;
  let final = await chain.server.getTransaction(sent.hash);
  while (final.status === rpc.Api.GetTransactionStatus.NOT_FOUND && io.now() < deadline) {
    await io.sleep(1000);
    final = await chain.server.getTransaction(sent.hash);
  }

  if (final.status === rpc.Api.GetTransactionStatus.NOT_FOUND) {
    return {
      text: `pending ${sent.hash}\nnot confirmed within ${waitSeconds}s; check again with the hash above\n`,
      json: { hash: sent.hash, status: "PENDING" },
    };
  }
  if (final.status === rpc.Api.GetTransactionStatus.FAILED) {
    const code = resultCode(final.resultXdr?.toXDR("base64"));
    throw new ChainError(`transaction ${sent.hash} failed on-chain${code ? ` (${code})` : ""}`);
  }

  const returned =
    final.returnValue === undefined ? undefined : toPlain(scValToNative(final.returnValue));
  return {
    text:
      `success ${sent.hash}\nledger ${final.ledger}\n` +
      (returned === undefined || returned === null ? "" : `returned ${JSON.stringify(returned)}\n`),
    json: { hash: sent.hash, status: "SUCCESS", ledger: final.ledger, returned },
  };
}
