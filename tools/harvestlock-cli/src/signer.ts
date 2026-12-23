// Signing. Three ways to produce a signature, none of which takes a secret on
// the command line (it would land in shell history and `ps`):
//
//   env:NAME   a secret key (S...) read from the environment variable NAME.
//   key:NAME   an identity of the `stellar` CLI, including keys held in the OS
//              keychain, signed by `stellar tx sign --sign-with-key NAME`.
//   ledger     a Ledger device, via `stellar tx sign --sign-with-ledger`.
//
// The last two delegate, so the key never enters this process and Ledger
// transport support is the Stellar CLI's, not a second copy here.

import { spawn } from "node:child_process";

import {
  Address,
  FeeBumpTransaction,
  Keypair,
  Transaction,
  TransactionBuilder,
  authorizeEntry,
  xdr,
} from "@stellar/stellar-sdk";

import { UsageError } from "./args.ts";
import { ChainError, type Chain } from "./chain.ts";

export type SignerSpec =
  | { kind: "env"; name: string }
  | { kind: "key"; name: string }
  | { kind: "ledger" };

export function parseSigner(raw: string | undefined): SignerSpec {
  if (!raw) {
    throw new UsageError("--signer is required: env:NAME, key:NAME or ledger");
  }
  if (raw === "ledger") return { kind: "ledger" };
  const colon = raw.indexOf(":");
  const kind = colon === -1 ? raw : raw.slice(0, colon);
  const name = colon === -1 ? "" : raw.slice(colon + 1);
  if ((kind === "env" || kind === "key") && name) return { kind, name };
  if (/^S[A-Z2-7]{55}$/.test(raw)) {
    throw new UsageError("a secret key must not be passed on the command line; use --signer env:NAME");
  }
  throw new UsageError(`unrecognised signer "${raw}": use env:NAME, key:NAME or ledger`);
}

export interface RunResult {
  code: number;
  stdout: string;
  stderr: string;
}

/** Runs a process with `input` on stdin. Injected so tests need no real CLI. */
export type Runner = (bin: string, args: string[], input: string) => Promise<RunResult>;

export const defaultRunner: Runner = (bin, args, input) =>
  new Promise((resolve, reject) => {
    const child = spawn(bin, args, { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (d) => (stdout += d));
    child.stderr.on("data", (d) => (stderr += d));
    child.on("error", reject);
    child.on("close", (code) => resolve({ code: code ?? 1, stdout, stderr }));
    child.stdin.end(input);
  });

export interface SignOutcome {
  xdr: string;
  /** How many Soroban authorization entries this key signed. */
  authEntries: number;
  /** Whether this key signed the transaction envelope. */
  envelope: boolean;
}

function sameAddress(credentialAddress: xdr.ScAddress, publicKey: string): boolean {
  try {
    return Address.fromScAddress(credentialAddress).toString() === publicKey;
  } catch {
    return false;
  }
}

/**
 * Signs with a secret key held in this process.
 *
 * A HarvestLock action can need several parties (`reassign_buyer` needs the
 * buyer, the cooperative and the incoming buyer). Simulation returns one
 * authorization entry per non-source party; each party signs its own entry,
 * and the source account signs the envelope. The envelope signature covers
 * the authorization entries, so the source must sign last: signing an entry
 * after that invalidates it, and any envelope signature already present is
 * dropped (reported in `warnings`).
 */
export async function signWithSecret(
  chain: Chain,
  xdrBase64: string,
  keypair: Keypair,
  authLedgers: number,
  warnings: string[],
): Promise<SignOutcome> {
  const parsed = TransactionBuilder.fromXDR(xdrBase64, chain.network.passphrase);
  const publicKey = keypair.publicKey();

  if (parsed instanceof FeeBumpTransaction) {
    if (parsed.feeSource !== publicKey) {
      throw new ChainError("this fee-bump transaction is paid by a different account than the signing key");
    }
    parsed.sign(keypair);
    return { xdr: parsed.toXDR(), authEntries: 0, envelope: true };
  }

  const tx: Transaction = parsed;
  const envelope = tx.toEnvelope();
  if (envelope.type !== "envelopeTypeTx") {
    throw new ChainError("only version-1 transaction envelopes can be signed");
  }
  const operations = envelope.v1.tx.operations;
  let authEntries = 0;
  let validUntil: number | undefined;

  for (let i = 0; i < operations.length; i += 1) {
    const body = operations[i].body;
    if (body.type !== "invokeHostFunction") continue;
    const entries = body.invokeHostFunctionOp.auth;
    for (let j = 0; j < entries.length; j += 1) {
      const credentials = entries[j].credentials;
      if (credentials.type !== "sorobanCredentialsAddress" && credentials.type !== "sorobanCredentialsAddressV2") {
        continue; // source-account credentials ride on the envelope signature
      }
      if (!sameAddress(credentials.value.address, publicKey)) continue;
      if (credentials.value.signature.type !== "scvVoid") continue; // already signed
      if (validUntil === undefined) {
        validUntil = (await chain.server.getLatestLedger()).sequence + authLedgers;
      }
      entries[j] = await authorizeEntry(entries[j], keypair, validUntil, chain.network.passphrase);
      authEntries += 1;
    }
  }

  const isSource = tx.source === publicKey;
  if (authEntries === 0 && !isSource) {
    throw new ChainError(
      `${publicKey} has nothing to sign in this transaction: it is neither the source account nor ` +
        "a party with an unsigned authorization entry",
    );
  }

  if (authEntries > 0 && envelope.v1.signatures.length > 0) {
    warnings.push(
      "dropped the envelope signature(s) already on this transaction: signing an authorization entry " +
        "changes what they cover. The source account must sign last.",
    );
    envelope.v1.signatures.splice(0);
  }
  const rebuilt = new Transaction(envelope, chain.network.passphrase);

  let signedEnvelope = false;
  if (isSource) {
    rebuilt.sign(keypair);
    signedEnvelope = true;
  }
  return { xdr: rebuilt.toXDR(), authEntries, envelope: signedEnvelope };
}

/** Signs by handing the transaction to `stellar tx sign`. */
export async function signWithStellarCli(
  chain: Chain,
  xdrBase64: string,
  signer: Extract<SignerSpec, { kind: "key" | "ledger" }>,
  options: { bin: string; hdPath?: string; run: Runner },
): Promise<SignOutcome> {
  const args = ["tx", "sign"];
  if (signer.kind === "key") args.push("--sign-with-key", signer.name);
  else args.push("--sign-with-ledger");
  if (options.hdPath !== undefined) args.push("--hd-path", options.hdPath);
  args.push("--network-passphrase", chain.network.passphrase, "--rpc-url", chain.network.rpcUrl);

  let result: RunResult;
  try {
    result = await options.run(options.bin, args, xdrBase64);
  } catch (error) {
    throw new ChainError(
      `could not run "${options.bin}": ${error instanceof Error ? error.message : String(error)}. ` +
        "Install the Stellar CLI, or point --stellar-bin at it.",
    );
  }
  const signed = result.stdout.trim().split(/\r?\n/).filter(Boolean).pop();
  if (result.code !== 0 || !signed) {
    throw new ChainError(`stellar tx sign failed (exit ${result.code}): ${result.stderr.trim() || "no output"}`);
  }
  // The CLI reports what it signed on its own; the XDR is the source of truth.
  return { xdr: signed, authEntries: 0, envelope: true };
}
