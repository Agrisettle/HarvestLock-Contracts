/**
 * HarvestLock: a member claims their share with a Merkle proof (#389).
 *
 * This is `docs/transparency-ladder.md` §12 as runnable code — the Rung 2
 * pull path end to end, from the member's phone wallet:
 *
 *   1. read the committed allocation root from the chain,
 *   2. fetch the cooperative's member list from the API,
 *   3. rebuild the tree locally and **check it against the root**,
 *   4. build this member's proof,
 *   5. simulate the claim so the member sees the amount before signing,
 *   6. sign with the member's own key and submit.
 *
 * Step 3 is the one that matters and the one a naive client skips. The list
 * comes from the API; the root comes from the chain. Rebuilding and comparing
 * is what makes a wrong — or compromised — API detectable instead of
 * authoritative. A mismatch is a hard stop here, before anything is signed.
 *
 * ## Why the client is built from the contract's own spec
 *
 * `contract.Client.from()` fetches the deployed contract's spec and builds the
 * typed client from it, which is the same spec
 * `stellar contract bindings typescript` emits into `bindings/`. Reading it
 * from the network means this example is always in step with the contract it
 * is talking to, including a contract deployed from a newer WASM than the
 * committed bindings were generated from. `scripts/gen-bindings.sh --check`
 * remains the guard on the committed copy.
 */
import { Keypair, Networks, rpc, contract } from '@stellar/stellar-sdk';
import { buildAllocationTree, leafHash, rootFromProof, type Member } from './merkle.ts';

type AllocationCommitment = {
  root: Buffer;
  member_count: number;
  total_share_bps: number;
};

/** One row of the member list the API serves. */
type ApiMember = {
  member_hash: string; // 64 hex characters
  share_bps: number;
  wallet: string;
};

function requireEnv(name: string): string {
  const value = process.env[name];
  if (!value) {
    throw new Error(`Missing ${name}. See README.md.`);
  }
  return value;
}

function hex(buffer: Buffer): string {
  return buffer.toString('hex');
}

/**
 * The cooperative's member list.
 *
 * In production this is an API call; the shape is what matters, and it is the
 * same list the cooperative hashed into the root. `MEMBER_LIST_URL` points at
 * a real endpoint, `MEMBER_LIST_JSON` inlines the list for a local run against
 * the quickstart container.
 */
async function fetchMemberList(): Promise<ApiMember[]> {
  const inline = process.env.MEMBER_LIST_JSON;
  if (inline) return JSON.parse(inline) as ApiMember[];

  const url = process.env.MEMBER_LIST_URL;
  if (!url) {
    throw new Error('Set MEMBER_LIST_JSON or MEMBER_LIST_URL. See README.md.');
  }
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`member list: ${response.status} ${response.statusText}`);
  }
  return (await response.json()) as ApiMember[];
}

function toMembers(rows: ApiMember[]): Member[] {
  return rows.map((row) => {
    const memberHash = Buffer.from(row.member_hash, 'hex');
    if (memberHash.length !== 32) {
      throw new Error(`member_hash must be 32 bytes of hex, got "${row.member_hash}"`);
    }
    return { memberHash, shareBps: row.share_bps, wallet: row.wallet };
  });
}

async function main(): Promise<void> {
  const contractId = requireEnv('CONTRACT_ID');
  const rpcUrl = requireEnv('RPC_URL');
  const networkPassphrase = process.env.NETWORK_PASSPHRASE ?? Networks.STANDALONE;
  const member = Keypair.fromSecret(requireEnv('MEMBER_SECRET'));

  const server = new rpc.Server(rpcUrl, { allowHttp: rpcUrl.startsWith('http://') });
  await server.getHealth();

  // The client is built from the deployed contract's own spec.
  const client = await contract.Client.from({
    contractId,
    rpcUrl,
    networkPassphrase,
    allowHttp: rpcUrl.startsWith('http://'),
    publicKey: member.publicKey(),
    signTransaction: contract.basicNodeSigner(member, networkPassphrase).signTransaction,
    signAuthEntry: contract.basicNodeSigner(member, networkPassphrase).signAuthEntry,
  });
  const calls = client as unknown as Record<string, (...args: unknown[]) => Promise<
    contract.AssembledTransaction<unknown>
  >>;

  // ---- 1. the committed root, from the chain -----------------------------
  const rootResult = await (
    await calls.get_allocation_root()
  ).result as { unwrap?: () => AllocationCommitment | undefined } | AllocationCommitment | undefined;
  const committed =
    rootResult && typeof (rootResult as { unwrap?: unknown }).unwrap === 'function'
      ? (rootResult as { unwrap: () => AllocationCommitment | undefined }).unwrap()
      : (rootResult as AllocationCommitment | undefined);
  if (!committed) {
    throw new Error(
      'This commitment has no allocation root: it settles Rung 1, so there is nothing to claim. ' +
        'See docs/transparency-ladder.md §1.',
    );
  }
  const committedRoot = Buffer.from(committed.root);
  console.log(`contract:      ${contractId}`);
  console.log(`committed root: ${hex(committedRoot)}`);
  console.log(`members:        ${committed.member_count}`);
  console.log(`allocated bps:  ${committed.total_share_bps}`);

  // ---- 2 & 3. the list, verified against the root -------------------------
  const rows = await fetchMemberList();
  const members = toMembers(rows);
  if (members.length !== committed.member_count) {
    throw new Error(
      `the API served ${members.length} members but the chain commits to ${committed.member_count}: ` +
        'the list is truncated or belongs to another commitment',
    );
  }
  const { root, proofs } = buildAllocationTree(members);
  if (!root.equals(committedRoot)) {
    // The hard stop. Everything below would be built on a list the cooperative
    // never committed to.
    throw new Error(
      `the member list does not match the committed root\n` +
        `  rebuilt:   ${hex(root)}\n` +
        `  on chain:  ${hex(committedRoot)}\n` +
        'Do not sign anything. Report this to the cooperative.',
    );
  }
  console.log('list verified: rebuilt root matches the chain');

  // ---- 4. this member's proof --------------------------------------------
  const mine = proofs.find((p) => p.member.wallet === member.publicKey());
  if (!mine) {
    throw new Error(
      `${member.publicKey()} is not in this allocation. ` +
        'A member whose wallet was not committed claims through the cooperative (Rung 1).',
    );
  }
  // Belt and braces: prove locally before paying for a transaction that would
  // otherwise fail with InvalidProof.
  if (!rootFromProof(leafHash(mine.member), mine.proof).equals(committedRoot)) {
    throw new Error('local proof check failed — this is a bug in the tree builder');
  }
  console.log(
    `proof built:   ${mine.proof.length} sibling(s) for ${hex(mine.member.memberHash)}`,
  );

  // ---- 5. simulate, so the amount is visible before signing ---------------
  const claim = await calls.claim_share({
    member_hash: mine.member.memberHash,
    share_bps: mine.member.shareBps,
    wallet: member.publicKey(),
    proof: mine.proof,
  });
  const simulated = claim.result;
  const amount =
    simulated && typeof (simulated as { unwrap?: unknown }).unwrap === 'function'
      ? (simulated as { unwrap: () => bigint }).unwrap()
      : (simulated as bigint);
  console.log(`simulated:     ${amount} (what signing will pay)`);

  // ---- 6. sign and submit -------------------------------------------------
  // The member signs their own claim: `claim_share` calls
  // `wallet.require_auth()` on the address committed in the leaf, so a correct
  // proof from any other signer is refused.
  const sent = await claim.signAndSend();
  console.log(`claimed:       ${amount}`);
  console.log(`tx:            ${sent.getTransactionResponse?.txHash ?? '(see RPC)'}`);
}

main().catch((error) => {
  console.error(`\n${error instanceof Error ? error.message : error}`);
  process.exit(1);
});
