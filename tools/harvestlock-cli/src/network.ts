import { Networks } from "@stellar/stellar-sdk";

import { UsageError, optionValue, type ParsedArgs } from "./args.ts";

export interface Network {
  name: string;
  rpcUrl: string;
  passphrase: string;
}

interface Preset {
  /** Absent when the network has no public RPC the SDF operates. */
  rpcUrl?: string;
  passphrase: string;
}

export const PRESETS: Record<string, Preset> = {
  testnet: { rpcUrl: "https://soroban-testnet.stellar.org", passphrase: Networks.TESTNET },
  futurenet: { rpcUrl: "https://rpc-futurenet.stellar.org", passphrase: Networks.FUTURENET },
  // The SDF does not run a public mainnet RPC; operators bring their own.
  mainnet: { passphrase: Networks.PUBLIC },
  // The stellar/quickstart image: `docker run -p 8000:8000 stellar/quickstart --local`.
  standalone: {
    rpcUrl: "http://localhost:8000/rpc",
    passphrase: "Standalone Network ; February 2017",
  },
};

const ALIASES: Record<string, string> = { public: "mainnet", pubnet: "mainnet", local: "standalone" };

/**
 * Picks the network from `--network`, then `HARVESTLOCK_NETWORK` or
 * `STELLAR_NETWORK`, defaulting to testnet. `--rpc-url` and `--passphrase`
 * override the preset, which is also how a custom network is described.
 */
export function resolveNetwork(args: ParsedArgs, env: NodeJS.ProcessEnv): Network {
  const asked =
    optionValue(args, "network") ?? env.HARVESTLOCK_NETWORK ?? env.STELLAR_NETWORK ?? "testnet";
  const name = ALIASES[asked] ?? asked;
  const preset = PRESETS[name];

  const rpcUrl = optionValue(args, "rpc-url") ?? env.STELLAR_RPC_URL ?? preset?.rpcUrl;
  const passphrase = optionValue(args, "passphrase") ?? env.STELLAR_NETWORK_PASSPHRASE ?? preset?.passphrase;

  if (!preset && (!optionValue(args, "rpc-url") || !optionValue(args, "passphrase"))) {
    throw new UsageError(
      `unknown network "${asked}"; use one of ${Object.keys(PRESETS).join(", ")}, ` +
        "or describe a custom one with both --rpc-url and --passphrase",
    );
  }
  if (!rpcUrl) {
    throw new UsageError(`--network ${name} needs --rpc-url (or STELLAR_RPC_URL): there is no public RPC for it`);
  }
  if (!passphrase) {
    throw new UsageError("a network passphrase is required (--passphrase)");
  }
  return { name, rpcUrl, passphrase };
}
