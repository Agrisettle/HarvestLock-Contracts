// Multi-party Soroban auth helpers for the HarvestLock escrow SDK (#482).
//
// The escrow deduplicates signers with `require_once_each`, so when buyer and
// cooperative share one address only one auth entry is needed. These helpers
// ask the assembled transaction which addresses still need to sign and let the
// caller supply one signer callback per address.

import type { AssembledTransaction } from "@stellar/stellar-sdk/contract";

/** One address's signer; `signAuthEntry` is passed straight to the SDK. */
export interface AuthSigner {
  address: string;
  signAuthEntry: any;
}

/** The distinct addresses required for a call, in a stable order. */
export function expectedSigners(...addresses: string[]): string[] {
  return [...new Set(addresses)].sort();
}

/**
 * Sign every non-invoker auth entry on `tx` with the signer whose address
 * matches. Throws if an address has no signer or if entries remain unsigned.
 */
export async function signMultiPartyAuth(
  tx: AssembledTransaction<unknown>,
  signers: AuthSigner[],
): Promise<void> {
  const byAddress = new Map(signers.map((signer) => [signer.address, signer]));
  const needed = tx.needsNonInvokerSigningBy();
  for (const address of needed) {
    const signer = byAddress.get(address);
    if (!signer) {
      throw new Error(`No signer configured for required address ${address}`);
    }
    await tx.signAuthEntries({
      address,
      signAuthEntry: signer.signAuthEntry,
    });
  }
  const remaining = tx.needsNonInvokerSigningBy();
  if (remaining.length > 0) {
    throw new Error(`Unsigned auth entries remain for: ${remaining.join(", ")}`);
  }
}
