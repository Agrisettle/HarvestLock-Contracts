// @agrisettle/harvestlock-sdk — high-level lifecycle helpers over the generated
// HarvestLock escrow bindings (#482).

export * from "./index.js";
export * from "./auth.js";
export * from "./errors.js";
export * from "./view.js";

import { Client } from "./index.js";
import type { CommitmentView } from "./index.js";
import type { MethodOptions } from "@stellar/stellar-sdk/contract";
import { AuthSigner, signMultiPartyAuth } from "./auth.js";
import { decodeCommitmentView } from "./view.js";
import { decodeContractError, errorName } from "./errors.js";

export type HarvestLockClientOptions = ConstructorParameters<typeof Client>[0];

/** Typed client over the generated bindings. */
export function createHarvestLockClient(options: HarvestLockClientOptions): Client {
  return new Client(options);
}

export interface HarvestLockSdk {
  client: Client;
  authorizeCancel(signers: AuthSigner[]): Promise<void>;
  authorizeReassignBuyer(newBuyer: string, signers: AuthSigner[]): Promise<void>;
  authorizeResolveDispute(signers: AuthSigner[]): Promise<void>;
  getCommitmentView(options?: MethodOptions): Promise<CommitmentView>;
  decodeError: typeof decodeContractError;
  errorName: typeof errorName;
}

/**
 * Create a client plus the common multi-party authorization flows. Each
 * `authorize*` helper simulates the call, signs every required auth entry
 * with the supplied signers, and leaves the transaction ready to submit.
 */
export function createHarvestLockSdk(options: HarvestLockClientOptions): HarvestLockSdk {
  const client = new Client(options);
  return {
    client,
    async authorizeCancel(signers) {
      const tx = await client.cancel();
      await signMultiPartyAuth(tx, signers);
    },
    async authorizeReassignBuyer(newBuyer, signers) {
      const tx = await client.reassign_buyer({ new_buyer: newBuyer });
      await signMultiPartyAuth(tx, signers);
    },
    async authorizeResolveDispute(signers) {
      const tx = await client.resolve_dispute();
      await signMultiPartyAuth(tx, signers);
    },
    async getCommitmentView(methodOptions?: MethodOptions) {
      const tx = await client.get_commitment_view(methodOptions);
      return decodeCommitmentView(tx.result.unwrap());
    },
    decodeError: decodeContractError,
    errorName,
  };
}
