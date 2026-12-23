#!/usr/bin/env -S npx tsx

import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { pathToFileURL } from "node:url";

import {
  BASE_FEE,
  Contract,
  Keypair,
  Operation,
  SorobanDataBuilder,
  StrKey,
  TransactionBuilder,
  rpc,
  xdr,
} from "@stellar/stellar-sdk";

import { deliverAlerts, type AlertReason } from "./alert.ts";

const execFileAsync = promisify(execFile);
const DEFAULT_RPC_URL = "https://soroban-testnet.stellar.org";
const DEFAULT_NETWORK = "testnet";
const DEFAULT_THRESHOLD = 100_000;
const DEFAULT_EXTENSION = 500_000;
/** Ledgers close about every five seconds, so a day is about 17,280 of them. */
export const LEDGERS_PER_DAY = 17_280;
const DEFAULT_ALERT_DAYS = 3;

export type ContractTtl = {
  id: string;
  latestLedger: number;
  instanceLiveUntil: number;
  codeLiveUntil: number;
  instanceRemaining: number;
  codeRemaining: number;
};

export type Options = {
  contractIds: string[];
  file?: string;
  dryRun: boolean;
  threshold: number;
  ledgersToExtend: number;
  rpcUrl: string;
  network: string;
  source?: string;
  stellarBin: string;
  /** Extend through the SDK, signing with the secret key in this environment variable. */
  secretEnv?: string;
  /** Alert when an entry is this many days from expiry and was not kept alive. */
  alertDays: number;
  /** Write a JSON report of the run here. */
  report?: string;
  /** Deliver alerts (GitHub issue and/or webhook) after the run. */
  alert: boolean;
};

type ParsedArgs = Options | { help: true };

function usage(): string {
  return `Usage: ttl-keeper [options] CONTRACT_ID...

Reads the persistent instance and Wasm-code TTL for each contract. Contracts
with either entry below --threshold are extended unless --dry-run is set.

Options:
  --file FILE                  Read one contract ID per line (comments allowed)
  --threshold LEDGERS          Extend below this many ledgers (default: ${DEFAULT_THRESHOLD})
  --ledgers-to-extend LEDGERS  Add this many ledgers when extending (default: ${DEFAULT_EXTENSION})
  --rpc-url URL                Soroban RPC endpoint (default: $STELLAR_RPC_URL or ${DEFAULT_RPC_URL})
  --network NAME               Stellar CLI network name (default: $STELLAR_NETWORK or ${DEFAULT_NETWORK})
  --source IDENTITY            Funded Stellar CLI identity (required unless --dry-run or --secret-env)
  --stellar-bin PATH           Stellar CLI executable (default: stellar)
  --secret-env NAME            Extend through the SDK, signing with the secret key in $NAME;
                               no Stellar CLI needed (this is what the scheduled workflow uses)
  --alert-days DAYS            Alert when an entry is within DAYS of expiry and was not kept
                               alive (default: ${DEFAULT_ALERT_DAYS})
  --report FILE                Write a JSON report of the run to FILE
  --alert                      Deliver alerts: a GitHub issue ($GITHUB_TOKEN, $GITHUB_REPOSITORY)
                               and/or a webhook ($TTL_ALERT_WEBHOOK)
  --dry-run                    Report what would be extended; never submit a transaction
  --help                       Show this help

Environment:
  STELLAR_SOURCE                Source identity used in real runs
  STELLAR_RPC_URL               Overrides the default RPC endpoint
  STELLAR_NETWORK               Overrides the default CLI network name
`;
}

function positiveInteger(value: string, flag: string): number {
  if (!/^\d+$/.test(value)) {
    throw new Error(`${flag} must be a non-negative integer`);
  }
  const parsed = Number(value);
  if (!Number.isSafeInteger(parsed)) {
    throw new Error(`${flag} is too large`);
  }
  return parsed;
}

function requiredValue(args: string[], index: number, flag: string): string {
  const value = args[index + 1];
  if (!value || value.startsWith("--")) {
    throw new Error(`${flag} requires a value`);
  }
  return value;
}

export function parseContractFile(contents: string): string[] {
  return contents
    .split(/\r?\n/)
    .map((line) => line.replace(/#.*/, "").trim())
    .filter(Boolean);
}

export function needsExtension(ttl: ContractTtl, threshold: number): boolean {
  return ttl.instanceRemaining < threshold || ttl.codeRemaining < threshold;
}

export function remainingLedgers(liveUntilLedgerSeq: number, latestLedger: number): number {
  return Math.max(0, liveUntilLedgerSeq - latestLedger);
}

export function parseArgs(args: string[], env = process.env): ParsedArgs {
  const contractIds: string[] = [];
  let file: string | undefined;
  let dryRun = false;
  let threshold = DEFAULT_THRESHOLD;
  let ledgersToExtend = DEFAULT_EXTENSION;
  let rpcUrl: string | undefined;
  let network: string | undefined;
  let sourceArgument: string | undefined;
  let stellarBin = "stellar";
  let secretEnv: string | undefined;
  let alertDays = DEFAULT_ALERT_DAYS;
  let report: string | undefined;
  let alert = false;

  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index];
    switch (arg) {
      case "--help":
      case "-h":
        return { help: true };
      case "--dry-run":
        dryRun = true;
        break;
      case "--file":
        file = requiredValue(args, index, arg);
        index += 1;
        break;
      case "--threshold":
        threshold = positiveInteger(requiredValue(args, index, arg), arg);
        index += 1;
        break;
      case "--ledgers-to-extend":
        ledgersToExtend = positiveInteger(requiredValue(args, index, arg), arg);
        index += 1;
        break;
      case "--rpc-url":
        rpcUrl = requiredValue(args, index, arg);
        index += 1;
        break;
      case "--network":
        network = requiredValue(args, index, arg);
        index += 1;
        break;
      case "--source":
        sourceArgument = requiredValue(args, index, arg);
        index += 1;
        break;
      case "--stellar-bin":
        stellarBin = requiredValue(args, index, arg);
        index += 1;
        break;
      case "--secret-env":
        secretEnv = requiredValue(args, index, arg);
        index += 1;
        break;
      case "--alert-days":
        alertDays = positiveInteger(requiredValue(args, index, arg), arg);
        index += 1;
        break;
      case "--report":
        report = requiredValue(args, index, arg);
        index += 1;
        break;
      case "--alert":
        alert = true;
        break;
      default:
        if (arg.startsWith("--")) {
          throw new Error(`unknown option: ${arg}`);
        }
        contractIds.push(arg);
    }
  }

  const source = sourceArgument || env.STELLAR_SOURCE;
  if (!dryRun && !source && !secretEnv) {
    throw new Error(
      "real runs require --source or STELLAR_SOURCE (a funded stellar CLI identity), or --secret-env; use --dry-run to avoid it",
    );
  }
  if (!dryRun && secretEnv && !env[secretEnv]) {
    throw new Error(`--secret-env ${secretEnv} names an environment variable that is not set`);
  }

  return {
    contractIds,
    file,
    dryRun,
    threshold,
    ledgersToExtend,
    rpcUrl: rpcUrl || env.STELLAR_RPC_URL || DEFAULT_RPC_URL,
    network: network || env.STELLAR_NETWORK || DEFAULT_NETWORK,
    source,
    stellarBin,
    secretEnv,
    alertDays,
    report,
    alert,
  };
}

function liveUntil(entry: any, label: string): number {
  const value = entry?.liveUntilLedgerSeq;
  if (!Number.isSafeInteger(value) || value < 0) {
    throw new Error(`${label} entry did not include a valid liveUntilLedgerSeq`);
  }
  return value;
}

function entryOfType(entries: any[], type: string): any {
  return entries.find((entry) => entry.key?.type === type);
}

export async function readContractTtl(server: { getLedgerEntries: (...keys: any[]) => Promise<any> }, id: string): Promise<ContractTtl> {
  if (!StrKey.isValidContract(id)) {
    throw new Error(`invalid contract ID: ${id}`);
  }

  const instanceKey = new Contract(id).getFootprint();
  const instanceResponse = await server.getLedgerEntries(instanceKey);
  const initialInstance = entryOfType(instanceResponse.entries || [], "contractData");
  if (!initialInstance?.val || initialInstance.val.type !== "contractData") {
    throw new Error(`contract instance not found: ${id}`);
  }

  const instanceValue = initialInstance.val.value?.val?.value;
  const executable = instanceValue?.executable;
  if (!executable || executable.type !== "contractExecutableWasm") {
    throw new Error(`contract is not a Wasm contract: ${id}`);
  }

  const codeKey = xdr.LedgerKey.contractCode(
    new xdr.LedgerKeyContractCode({ hash: executable.wasmHash }),
  );
  const response = await server.getLedgerEntries(instanceKey, codeKey);
  const instance = entryOfType(response.entries || [], "contractData");
  const code = entryOfType(response.entries || [], "contractCode");
  if (!instance || !code) {
    throw new Error(`instance or Wasm-code entry not found: ${id}`);
  }

  const latestLedger = response.latestLedger;
  if (!Number.isSafeInteger(latestLedger)) {
    throw new Error(`RPC response did not include a valid latest ledger: ${id}`);
  }
  const instanceLiveUntil = liveUntil(instance, "instance");
  const codeLiveUntil = liveUntil(code, "code");

  return {
    id,
    latestLedger,
    instanceLiveUntil,
    codeLiveUntil,
    instanceRemaining: remainingLedgers(instanceLiveUntil, latestLedger),
    codeRemaining: remainingLedgers(codeLiveUntil, latestLedger),
  };
}

function formatTtl(ttl: ContractTtl): string {
  return `${ttl.id}: ledger ${ttl.latestLedger}; instance ${ttl.instanceLiveUntil} (${ttl.instanceRemaining} remaining); code ${ttl.codeLiveUntil} (${ttl.codeRemaining} remaining)`;
}

/** The two persistent ledger keys a contract's liveness depends on. */
export async function contractKeys(
  server: { getLedgerEntries: (...keys: any[]) => Promise<any> },
  id: string,
): Promise<{ instanceKey: xdr.LedgerKey; codeKey: xdr.LedgerKey }> {
  const instanceKey = new Contract(id).getFootprint();
  const response = await server.getLedgerEntries(instanceKey);
  const entry = entryOfType(response.entries || [], "contractData");
  const executable = entry?.val?.value?.val?.value?.executable;
  if (!executable || executable.type !== "contractExecutableWasm") {
    throw new Error(`contract instance not found or not a Wasm contract: ${id}`);
  }
  const codeKey = xdr.LedgerKey.contractCode(new xdr.LedgerKeyContractCode({ hash: executable.wasmHash }));
  return { instanceKey, codeKey };
}

/** Extends a contract's instance and code through the Stellar CLI. */
async function extendWithCli(options: Options, id: string): Promise<void> {
  const args = [
    "contract",
    "extend",
    "--id",
    id,
    "--durability",
    "persistent",
    "--ledgers-to-extend",
    String(options.ledgersToExtend),
    "--source",
    options.source!,
    "--network",
    options.network,
  ];
  try {
    const result = await execFileAsync(options.stellarBin, args, { windowsHide: true });
    if (result.stdout.trim()) process.stdout.write(result.stdout);
    if (result.stderr.trim()) process.stderr.write(result.stderr);
  } catch (error: any) {
    const detail = [error?.stdout, error?.stderr, error?.message].filter(Boolean).join("\n");
    throw new Error(`stellar contract extend failed for ${id}: ${detail}`);
  }
}

/**
 * Extends a contract's instance and code with an `ExtendFootprintTtl`
 * operation signed by the key in `options.secretEnv`. Needs no Stellar CLI,
 * which is what lets a scheduled workflow run the keeper.
 */
export async function extendWithSdk(
  options: Options,
  id: string,
  server: rpc.Server,
  env: NodeJS.ProcessEnv = process.env,
): Promise<void> {
  const secret = env[options.secretEnv!];
  if (!secret) throw new Error(`environment variable ${options.secretEnv} is not set`);
  const keypair = Keypair.fromSecret(secret.trim());

  const { instanceKey, codeKey } = await contractKeys(server, id);
  const tx = new TransactionBuilder(await server.getAccount(keypair.publicKey()), {
    fee: BASE_FEE,
    networkPassphrase: (await server.getNetwork()).passphrase,
  })
    .setSorobanData(new SorobanDataBuilder().setReadOnly([instanceKey, codeKey]).build())
    .addOperation(Operation.extendFootprintTtl({ extendTo: options.ledgersToExtend }))
    .setTimeout(120)
    .build();

  let prepared;
  try {
    prepared = await server.prepareTransaction(tx);
  } catch (error: any) {
    throw new Error(`could not prepare the extension of ${id}: ${error?.message || error}`);
  }
  prepared.sign(keypair);
  const sent = await server.sendTransaction(prepared);
  if (sent.status === "ERROR" || sent.status === "TRY_AGAIN_LATER") {
    throw new Error(`the network rejected the extension of ${id} (${sent.status})`);
  }
  for (let attempt = 0; attempt < 60; attempt += 1) {
    const done = await server.getTransaction(sent.hash);
    if (done.status === rpc.Api.GetTransactionStatus.SUCCESS) return;
    if (done.status === rpc.Api.GetTransactionStatus.FAILED) {
      throw new Error(`the extension of ${id} failed on-chain (${sent.hash})`);
    }
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }
  throw new Error(`the extension of ${id} was not confirmed in time (${sent.hash})`);
}

export type Outcome = "ok" | "extended" | "would-extend" | "extension-failed" | "unreadable";

export interface ContractReport {
  id: string;
  outcome: Outcome;
  before?: ContractTtl;
  after?: ContractTtl;
  error?: string;
  /** Set when this contract needs a human: see alert.ts. */
  alert?: AlertReason;
}

export interface Report {
  network: string;
  rpcUrl: string;
  checkedAt: string;
  dryRun: boolean;
  thresholdLedgers: number;
  alertWithinLedgers: number;
  contracts: ContractReport[];
  /** Contracts that could not be read, or whose extension failed or was not confirmed. */
  failures: number;
}

export type Extender = (options: Options, id: string, server: any) => Promise<void>;

const defaultExtender: Extender = (options, id, server) =>
  options.secretEnv ? extendWithSdk(options, id, server) : extendWithCli(options, id);

/** The shortest remaining life of either persistent entry. */
export function shortestRemaining(ttl: ContractTtl): number {
  return Math.min(ttl.instanceRemaining, ttl.codeRemaining);
}

/**
 * Checks every contract and keeps alive the ones below the threshold.
 *
 * An alert is raised when a person has to act, and only then:
 *  - `extension_failed`: the extension failed or was not confirmed, and the
 *    entry is within the alert window of expiry;
 *  - `not_extended`: the entry is within the window and nothing extended it
 *    (a dry run, or no key configured), so nobody is keeping it alive;
 *  - `unreadable`: the entry cannot be read at all, which is what an
 *    archived contract looks like.
 * A failure with plenty of life left is logged and fails the run, but does
 * not page anyone.
 */
export async function check(
  options: Options,
  server: any = new rpc.Server(options.rpcUrl),
  extend: Extender = defaultExtender,
  now: () => Date = () => new Date(),
): Promise<Report> {
  if (options.contractIds.length === 0) {
    throw new Error("provide at least one contract ID, or use --file");
  }
  const alertWithinLedgers = options.alertDays * LEDGERS_PER_DAY;
  const contracts: ContractReport[] = [];

  for (const id of options.contractIds) {
    let before: ContractTtl | undefined;
    try {
      before = await readContractTtl(server, id);
    } catch (error: any) {
      const message = error?.message || String(error);
      console.error(`${id}: ${message}`);
      contracts.push({ id, outcome: "unreadable", error: message, alert: "unreadable" });
      continue;
    }

    const wants = needsExtension(before, options.threshold);
    console.log(`${formatTtl(before)} -> ${wants ? (options.dryRun ? "would extend" : "extend") : "ok"}`);
    if (!wants) {
      contracts.push({ id, outcome: "ok", before });
      continue;
    }

    const close = shortestRemaining(before) <= alertWithinLedgers;
    if (options.dryRun) {
      contracts.push({ id, outcome: "would-extend", before, alert: close ? "not_extended" : undefined });
      continue;
    }

    try {
      await extend(options, id, server);
      const after = await readContractTtl(server, id);
      if (after.instanceLiveUntil <= before.instanceLiveUntil || after.codeLiveUntil <= before.codeLiveUntil) {
        throw new Error("extension was not confirmed for both persistent entries");
      }
      console.log(`confirmed: ${formatTtl(after)}`);
      contracts.push({ id, outcome: "extended", before, after });
    } catch (error: any) {
      const message = error?.message || String(error);
      console.error(`${id}: ${message}`);
      contracts.push({
        id,
        outcome: "extension-failed",
        before,
        error: message,
        alert: close ? "extension_failed" : undefined,
      });
    }
  }

  return {
    network: options.network,
    rpcUrl: options.rpcUrl,
    checkedAt: now().toISOString(),
    dryRun: options.dryRun,
    thresholdLedgers: options.threshold,
    alertWithinLedgers,
    contracts,
    failures: contracts.filter((c) => c.outcome === "unreadable" || c.outcome === "extension-failed").length,
  };
}

/** Process exit status for a report: 1 when anything failed or needs a human. */
export function exitStatus(report: Report): number {
  return report.failures > 0 || report.contracts.some((c) => c.alert) ? 1 : 0;
}

/** Kept for callers of the original API: runs the check and returns an exit status. */
export async function run(options: Options, server: any = new rpc.Server(options.rpcUrl)): Promise<number> {
  return exitStatus(await check(options, server));
}

async function main(): Promise<void> {
  try {
    const options = parseArgs(process.argv.slice(2));
    if ("help" in options) {
      process.stdout.write(usage());
      return;
    }
    const { readFile, writeFile } = await import("node:fs/promises");
    if (options.file) {
      options.contractIds.push(...parseContractFile(await readFile(options.file, "utf8")));
    }
    const report = await check(options);
    if (options.report) await writeFile(options.report, `${JSON.stringify(report, null, 2)}\n`, "utf8");
    if (options.alert) {
      for (const line of await deliverAlerts(report, process.env)) console.log(line);
    }
    process.exitCode = exitStatus(report);
  } catch (error: any) {
    console.error(`error: ${error?.message || error}`);
    console.error("Run with --help for usage.");
    process.exitCode = 2;
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  void main();
}
