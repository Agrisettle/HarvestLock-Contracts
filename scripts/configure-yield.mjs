#!/usr/bin/env node
// scripts/configure-yield.mjs -- send `configure_yield`, which needs both the
// buyer's and the cooperative's signature. stellar-cli signs auth entries only
// for identities named among the call's arguments, and this call names none.
//
// Usage: BUYER_SECRET=S... COOP_SECRET=S... \
//          node scripts/configure-yield.mjs <escrow> <pool-adapter>
//
// Testnet keys only. Prints the transaction hash on stdout. The terms are the
// ones scripts/blend-e2e.sh uses: full utilisation, yield and loss to the buyer.
import { Keypair, Networks, contract } from "@stellar/stellar-sdk";

const [contractId, pool] = process.argv.slice(2);
const { BUYER_SECRET, COOP_SECRET } = process.env;
if (!contractId || !pool || !BUYER_SECRET || !COOP_SECRET) {
  console.error("usage: BUYER_SECRET=S... COOP_SECRET=S... configure-yield.mjs <escrow> <pool-adapter>");
  process.exit(2);
}
const networkPassphrase = Networks.TESTNET;
const buyer = Keypair.fromSecret(BUYER_SECRET);
const coop = Keypair.fromSecret(COOP_SECRET);
const signer = (keypair) =>
  contract.basicNodeSigner(keypair, networkPassphrase);

const client = await contract.Client.from({
  contractId,
  networkPassphrase,
  rpcUrl: process.env.STELLAR_RPC_URL ?? "https://soroban-testnet.stellar.org",
  publicKey: buyer.publicKey(),
  ...signer(buyer),
});
const tx = await client.configure_yield({
  config: {
    pool,
    max_utilisation_bps: 10_000,
    recipient: { tag: "Buyer" },
    loss_bearer: { tag: "Buyer" },
  },
});
await tx.signAuthEntries({
  address: coop.publicKey(),
  signAuthEntry: signer(coop).signAuthEntry,
});
const sent = await tx.signAndSend();
sent.result.unwrap();
console.log(sent.sendTransactionResponse.hash);
