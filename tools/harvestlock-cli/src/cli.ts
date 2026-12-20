import { readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

import { rpc } from "@stellar/stellar-sdk";

import { COMMANDS, UsageError, parseArgs, type Command } from "./args.ts";
import type { Chain, ServerLike } from "./chain.ts";
import * as commands from "./commands.ts";
import type { Io, Output } from "./commands.ts";
import { resolveNetwork, type Network } from "./network.ts";
import { stringify } from "./render.ts";
import { defaultRunner } from "./signer.ts";

export const USAGE = `Usage: harvestlock <command> [options]

Inspect and act on HarvestLock escrow commitments.

Commands:
  inspect [CONTRACT_ID]           Show the commitment: status, parties, terms, funding
  actions [CONTRACT_ID]           List what can be done now, by whom, and by when
  timeline [CONTRACT_ID]          Print the commitment's events in ledger order
  build METHOD                    Build and simulate a transaction; prints unsigned XDR
  sign [XDR]                      Sign a transaction (or read it from --file / stdin)
  submit [XDR]                    Submit a signed transaction and wait for the result

Options:
  -c, --contract-id ID            Commitment contract (or HARVESTLOCK_CONTRACT_ID)
  -n, --network NAME              testnet (default), futurenet, mainnet, standalone, or custom
      --rpc-url URL               Soroban RPC endpoint (required for mainnet and custom)
      --passphrase TEXT           Network passphrase (required for custom)
      --json                      Machine-readable output on stdout
  -h, --help                      Show this help
  -V, --version                   Show the version

build:
      --source G...               Account that will submit the transaction (or HARVESTLOCK_SOURCE)
      --arg NAME=VALUE            An argument; repeatable. VALUE is JSON when it parses, else text
      --args-json JSON            All arguments as one JSON object (structs, vectors, big numbers)
      --fee STROOPS               Base fee (default 100)
      --timeout SECONDS           Transaction time bound (default 300)
      --out FILE                  Write the XDR to FILE instead of stdout
      --no-check                  Do not warn when METHOD is not in available_actions

sign:
      --signer SPEC               env:NAME  secret key in environment variable NAME
                                  key:NAME  a Stellar CLI identity (incl. OS keychain)
                                  ledger    a Ledger device
      --file FILE                 Read the XDR from FILE
      --auth-ledgers N            Ledgers an authorization signature stays valid (default 100)
      --hd-path N                 HD path index for a Ledger or seed phrase
      --stellar-bin PATH          Stellar CLI used by key: and ledger (default: stellar)

submit:
      --wait SECONDS              How long to wait for confirmation (default 30)

timeline:
      --start-ledger N            First ledger to read (default: latest - --lookback)
      --lookback N                Ledgers to look back (default 20000)
      --limit N                   Events per RPC page (default 100)

Exit status: 0 success, 1 the operation failed, 2 bad usage.
See the manual: man harvestlock (or man -l man/harvestlock.1).
`;

export function defaultIo(): Io {
  return {
    env: process.env,
    readStdin: async () => {
      const chunks: Buffer[] = [];
      for await (const chunk of process.stdin) chunks.push(chunk as Buffer);
      return Buffer.concat(chunks).toString("utf8");
    },
    readFile: (path) => readFile(path, "utf8"),
    writeFile: (path, data) => writeFile(path, data, "utf8"),
    runStellar: defaultRunner,
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    now: () => Date.now(),
  };
}

export interface RunDeps {
  io: Io;
  stdout: (text: string) => void;
  stderr: (text: string) => void;
  makeServer: (network: Network) => ServerLike;
}

export function defaultDeps(): RunDeps {
  return {
    io: defaultIo(),
    stdout: (text) => process.stdout.write(text),
    stderr: (text) => process.stderr.write(text),
    makeServer: (network) => new rpc.Server(network.rpcUrl, { allowHttp: network.rpcUrl.startsWith("http://") }),
  };
}

async function version(): Promise<string> {
  const path = fileURLToPath(new URL("../package.json", import.meta.url));
  return (JSON.parse(await readFile(path, "utf8")) as { version: string }).version;
}

const HANDLERS: Record<Command, (chain: Chain, args: ReturnType<typeof parseArgs>, io: Io) => Promise<Output>> = {
  inspect: commands.inspect,
  actions: commands.actions,
  timeline: commands.timeline,
  build: commands.build,
  sign: commands.sign,
  submit: commands.submit,
};

/** Runs the CLI and returns its exit status. Never calls `process.exit`. */
export async function run(argv: string[], deps: RunDeps = defaultDeps()): Promise<number> {
  try {
    const args = parseArgs(argv);
    if (args.flags.has("version")) {
      deps.stdout(`${await version()}\n`);
      return 0;
    }
    if (args.flags.has("help")) {
      deps.stdout(USAGE);
      return 0;
    }
    if (!args.command) {
      deps.stderr(USAGE);
      return 2;
    }
    if (!(COMMANDS as readonly string[]).includes(args.command)) {
      throw new UsageError(`unknown command: ${args.command}`);
    }

    const network = resolveNetwork(args, deps.io.env);
    const chain: Chain = { server: deps.makeServer(network), network };
    const output = await HANDLERS[args.command](chain, args, deps.io);

    for (const note of output.notes ?? []) deps.stderr(`${note}\n`);
    deps.stdout(args.flags.has("json") ? `${stringify(output.json)}\n` : output.text);
    return 0;
  } catch (error) {
    if (error instanceof UsageError) {
      deps.stderr(`error: ${error.message}\nRun "harvestlock --help" for usage.\n`);
      return 2;
    }
    deps.stderr(`error: ${error instanceof Error ? error.message : String(error)}\n`);
    return 1;
  }
}
