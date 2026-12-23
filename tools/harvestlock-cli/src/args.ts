// Argument parsing. Hand-rolled, like the other tools in this repo, so the CLI
// adds no dependency beyond the Stellar SDK.

export const COMMANDS = ["inspect", "actions", "timeline", "build", "sign", "submit"] as const;
export type Command = (typeof COMMANDS)[number];

/** Options that take a value. Anything else starting with `-` must be a flag. */
const VALUE_OPTIONS = new Set([
  "network",
  "rpc-url",
  "passphrase",
  "contract-id",
  "source",
  "arg",
  "args-json",
  "out",
  "file",
  "signer",
  "stellar-bin",
  "hd-path",
  "start-ledger",
  "lookback",
  "limit",
  "fee",
  "timeout",
  "wait",
  "auth-ledgers",
]);

const FLAG_OPTIONS = new Set(["json", "help", "version", "no-check"]);

const ALIASES: Record<string, string> = {
  c: "contract-id",
  contract: "contract-id",
  n: "network",
  h: "help",
  V: "version",
};

export class UsageError extends Error {}

export interface ParsedArgs {
  command: Command | undefined;
  positionals: string[];
  /** Every value given for an option, in order (`--arg` is repeatable). */
  values: Map<string, string[]>;
  flags: Set<string>;
}

export function parseArgs(argv: string[]): ParsedArgs {
  const values = new Map<string, string[]>();
  const flags = new Set<string>();
  const positionals: string[] = [];

  for (let i = 0; i < argv.length; i += 1) {
    const raw = argv[i];
    if (raw === "--") {
      positionals.push(...argv.slice(i + 1));
      break;
    }
    if (!raw.startsWith("-") || raw === "-") {
      positionals.push(raw);
      continue;
    }

    const body = raw.replace(/^-{1,2}/, "");
    const eq = body.indexOf("=");
    const given = eq === -1 ? body : body.slice(0, eq);
    const inline = eq === -1 ? undefined : body.slice(eq + 1);
    const name = ALIASES[given] ?? given;

    if (FLAG_OPTIONS.has(name)) {
      if (inline !== undefined) throw new UsageError(`--${name} does not take a value`);
      flags.add(name);
      continue;
    }
    if (!VALUE_OPTIONS.has(name)) {
      throw new UsageError(`unknown option: ${raw.split("=")[0]}`);
    }

    let value: string | undefined;
    if (inline !== undefined) {
      value = inline;
    } else {
      value = argv[i + 1];
      if (value === undefined || (value.startsWith("--") && value.length > 2)) {
        throw new UsageError(`--${name} requires a value`);
      }
      i += 1;
    }
    values.set(name, [...(values.get(name) ?? []), value]);
  }

  const [first, ...rest] = positionals;
  let command: Command | undefined;
  if (first !== undefined) {
    if (!(COMMANDS as readonly string[]).includes(first)) {
      throw new UsageError(`unknown command: ${first}`);
    }
    command = first as Command;
  }
  return { command, positionals: rest, values, flags };
}

export function optionValue(args: ParsedArgs, name: string): string | undefined {
  const all = args.values.get(name);
  return all?.[all.length - 1];
}

export function integerOption(args: ParsedArgs, name: string, fallback: number): number {
  const raw = optionValue(args, name);
  if (raw === undefined) return fallback;
  if (!/^\d+$/.test(raw)) throw new UsageError(`--${name} must be a non-negative integer`);
  const n = Number(raw);
  if (!Number.isSafeInteger(n)) throw new UsageError(`--${name} is too large`);
  return n;
}
