# Stellar Asset Contract (SAC) & Trustline Prerequisites

This document outlines the asset custody requirements and per-role trustline
prerequisites when running the HarvestLock Escrow Contract on Stellar with
issued classic assets (e.g. USDC, HLUSD) rather than native XLM.

---

## 1. Native XLM SAC vs. Issued Classic Asset SAC

All previous benchmark walkthroughs (such as those in [`docs/gas-costs.md`](./gas-costs.md))
standardized on the **native XLM SAC** (`CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`).

While convenient for resource-metering sessions, using native XLM hides a critical
protocol mechanic:

- **Native XLM**: Balances are held directly in every Stellar account's base account
  record (`AccountEntry`). No trustlines are needed or allowed for native XLM.
- **Issued Classic Assets (e.g., USDC, EURC, pilot tokens like HLUSD)**: Balances
  are held in **trustline entries** (`TrustLineEntry`). Under Stellar protocol rules
  (and SEP-41), an account **cannot receive, hold, or be paid** any amount of an
  issued asset unless that account has explicitly established a trustline to the
  asset's issuer (`stellar tx new change-trust`).

In a real pilot or production deployment, contracts settle in an issued stablecoin
or asset, so counterparties must satisfy the trustline prerequisites before
transactions can proceed.

---

## 2. Per-Role Trustline Prerequisites

| Role | Address Type | Trustline Required? | Why / Critical Operations |
|---|---|:---:|---|
| **Buyer** (`buyer`) | Stellar Account (`G...`) | **YES** | • Must hold trustline to receive minted tokens from issuer.<br>• Funds the escrow deposit in `lock()` (SEP-41 `transfer`).<br>• Must keep trustline to receive refunds on `cancel()`, `reclaim_advance_1()`, `reclaim_advance_2()`, `reclaim_on_nondelivery()`, or surplus refunds at `settle()`. |
| **Cooperative** (`cooperative`) | Stellar Account (`G...`) | **YES** | • Must hold trustline before claiming advances or settlement.<br>• Receives payouts in `claim_advance_1()`, `claim_advance_2()`, and `settle()`.<br>• Receives forfeited funds in `expire_remainder_window()` and `expire_fx_shortfall_window()`.<br>• **Without a trustline, any claim or settlement transfer fails with a host error, blocking fund release.** |
| **Escrow Contract Instance** | Soroban Contract (`C...`) | **NO** | • Contract instances are Soroban contracts, not classic Stellar accounts.<br>• The SAC tracks contract balances in Soroban contract storage entries.<br>• No classic trustline or 0.5 XLM base reserve is required for contract instances. |
| **Warehouse Operator** (`warehouse_operator`) | Stellar Account (`G...`) | **NO** | • Pure attestation and dispute gating role (`mark_checkpoint`, `confirm_delivery`, `flag_dispute`).<br>• Moves zero settlement tokens. |
| **Deployer / Stranger** | Stellar Account (`G...`) | **NO** | • Deploys instance and can trigger permissionless clock calls (`release_advance_1`, `release_advance_2`) or timeout sweeps.<br>• Moves zero settlement tokens. |
| **Asset Issuer** (`issuer`) | Stellar Account (`G...`) | **NO** | • Issues the asset; cannot hold a trustline to its own issued asset.<br>• Distributes initial balances by paying accounts that hold trustlines. |

> [!IMPORTANT]
> **Cooperative Trustline Failure Mode:**
> If a commitment is initialized with an issued asset SAC and the cooperative has
> not established a trustline for that asset, `lock()` and `release_advance_1()`
> will still succeed (because they do not transfer funds to the cooperative). However,
> the moment the cooperative calls `claim_advance_1()`, the SAC cross-contract
> `transfer(from: contract, to: cooperative, amount)` call will fail at the token
> contract layer with a missing trustline error, halting the transaction and unwinding
> all state changes. The cooperative must configure its trustline before calling
> `claim_advance_*` or `settle`.

---

## 3. Issuer Flags & Threat Model Considerations

Stellar classic asset issuers can set authorization flags on the issuing account via
`stellar tx new set-options`:

1. **`AUTH_REVOCABLE` (`0x2`)**:
   Allows the issuing account to freeze an existing trustline, preventing the
   account from transferring or receiving the asset.
2. **`AUTH_CLAWBACK_ENABLED` (`0x8`)**:
   Allows the issuing account to claw back (burn) the asset from any account's
   balance or claimable balance.

### Threat Model Alignment
As documented in [`docs/threat-model.md`](./threat-model.md) (§Actor Table & Threat 30):
- **Contract Isolation**: The escrow contract does not hold issuer keys and has no
  admin role. It relies on standard SEP-41 transfer semantics.
- **Counterparty Risk**: If an issued asset has clawback or revocable flags set, the
  external issuer possesses protocol-level power over non-escrowed account balances.
  Parties entering into a commitment must verify the issuer's flags and trust assumptions
  prior to signing `initialize`.
- **Pre-payout authorization checks (#494)**: For a Stellar Asset Contract token that
  exposes `authorized(address)`, value-moving paths check the escrow address and the
  payout recipient before changing state. A frozen escrow returns
  `Error::EscrowTokenUnauthorized`; a frozen recipient returns
  `Error::RecipientTokenUnauthorized`. Non-SAC tokens without `authorized` skip the
  check. Use the permissionless `get_token_authorization` view to inspect the escrow
  address's token, whether `authorized` is available, and its current authorization
  state before retrying.

---

## 4. Automation: `scripts/test-asset.sh`

The [`scripts/test-asset.sh`](../scripts/test-asset.sh) script automates the complete
lifecycle for local and testnet verification:

1. Generates and funds the issuer, buyer, and cooperative testnet identities (if not already existing).
2. Optionally configures `AUTH_REVOCABLE` and `AUTH_CLAWBACK_ENABLED` on the issuer.
3. Deploys the Soroban Asset Contract (SAC) for the classic asset using `stellar contract asset deploy`.
4. Establishes the required trustlines for both the `buyer` and `cooperative`.
5. Mints the initial settlement balance to the buyer.
6. Prints the SAC Contract ID to be passed as `--token` to `initialize`.

### Usage

```bash
# Basic setup on testnet (issues HLUSD with 7 decimals):
scripts/test-asset.sh

# Quiet mode (prints ONLY the SAC contract ID):
TOKEN=$(scripts/test-asset.sh --quiet)

# With issuer flags enabled:
scripts/test-asset.sh --asset-code HLUSD --all-flags --amount 100000000
```

---

## 5. Live Testnet Walkthrough with an Issued Asset

Below is a complete, live-verified testnet sequence demonstrating deployment,
initialization with an issued asset SAC, deposit locking, advance release, and
successful advance claiming by the cooperative:

```bash
# 1. Issue asset, set up trustlines, and obtain SAC contract ID
TOKEN=$(scripts/test-asset.sh --asset-code HLUSD --quiet)

BUYER=$(stellar keys address buyer)
COOP=$(stellar keys address cooperative)
WAREHOUSE=$(stellar keys address warehouse)

# 2. Build and upload escrow contract WASM
stellar contract build --locked
WASM_HASH=$(stellar contract upload \
  --wasm target/wasm32v1-none/release/harvestlock_escrow.wasm \
  --source-account deployer --network testnet)

# 3. Deploy escrow instance
ESCROW_ID=$(stellar contract deploy \
  --wasm-hash "$WASM_HASH" \
  --source-account deployer --network testnet)

# 4. Initialize commitment using the issued asset SAC as --token
stellar contract invoke --id "$ESCROW_ID" --source-account buyer --network testnet -- \
  initialize \
  --buyer "$BUYER" --cooperative "$COOP" --warehouse-operator "$WAREHOUSE" \
  --token "$TOKEN" \
  --total-amount 100000000 --advance1-bps 1500 --advance2-bps 2000 \
  --claim-window-secs 3600 --remainder-window-secs 3600 --delivery-window-secs 86400 \
  --contracted-quantity 1000 --grade-price-bps '[10000,9000,7500]' --oracle-config null

# 5. Lock commitment (buyer transfers deposit to contract)
stellar contract invoke --id "$ESCROW_ID" --source-account buyer --network testnet -- lock

# 6. Release advance 1 (moves state to Advance1Released)
stellar contract invoke --id "$ESCROW_ID" --source-account deployer --network testnet -- release_advance_1

# 7. Cooperative claims advance 1 (transfers 15,000,000 stroops to cooperative)
#    Succeeds because cooperative holds the required trustline!
stellar contract invoke --id "$ESCROW_ID" --source-account cooperative --network testnet -- claim_advance_1

# 8. Verify cooperative balance on the SAC
stellar contract invoke --id "$TOKEN" --source-account cooperative --network testnet -- balance --id "$COOP"
# → "15000000"
```

---

## 6. Sponsored member claims: a claim from a zero-XLM account (#458)

A farmer with a phone-provisioned wallet usually holds **no XLM**. A Soroban
claim needs three things a brand-new Stellar account does not have by default:
account reserves, a trustline to the settlement asset, and a transaction fee in
XLM. A sponsor (a relayer account operated by the cooperative or HarvestLock)
can supply all three without ever holding the member's key or becoming an
authorizer of the claim.

### 6.1 Contract side: only the member signs the claim

Every claim entry point (`claim_advance_1`, `claim_advance_2`,
`claim_all_open_tranches`) calls exactly one `require_auth()`: the
cooperative's. **It never requires the sponsor's, relayer's or fee-bump
source's auth.** The sponsor can pay reserves and fees without being able to
redirect the payout.

The strict-`mock_auths` regression test
`claim_advance_requires_only_the_claimants_auth_never_a_sponsor` in
`contracts/escrow/src/test.rs` pins this: a sponsor-only auth entry is
rejected, and the member's (cooperative's) own signature alone succeeds.

### 6.2 Sponsored reserves for the account and trustline

Before the first claim, the sponsor funds the member account's reserves and
creates the trustline with **sponsored reserves** (CAP-33). The member's
account pays no XLM for the base reserve or the trustline reserve.

```sh
# Fresh member key, never funded (balance 0 XLM).
stellar keys generate --global member-zero --network testnet --fund false
MEMBER=$(stellar keys address member-zero)
SPONSOR=$(stellar keys address sponsor)

# Create the trustline on behalf of the member, with the sponsor paying the
# reserve. The member still signs the trustline operation; the sponsor only
# pays the reserve and must not hold the member's key.
stellar tx new set-trustline \
  --source-account member-zero \
  --asset "USDC:<issuer>" \
  --sponsored-by "$SPONSOR" \
  --network testnet
```

If the trustline is created without sponsorship, the member account needs the
base + trustline reserve in XLM before any claim can land.

### 6.3 Relayer fee-bumps the claim

The member signs the claim invocation in their wallet. Their wallet submits,
or hands to the relayer, the contract call to be wrapped; the relayer runs
`scripts/fee-bump-submit.mjs`, which builds and submits the fee-bump
transaction paid by the sponsor account:

```sh
INNER_SOURCE_SECRET="$MEMBER_SECRET" \
SPONSOR_SECRET="$SPONSOR_SECRET" \
  node scripts/fee-bump-submit.mjs "$ESCROW_ID" claim_all_open_tranches
```

The script allows `claim_advance_1`, `claim_advance_2`,
`claim_all_open_tranches` and the two-party `cancel`. The inner source signs
the contract auth entry; the sponsor is a distinct account and only pays the
fee and Soroban resource fee. The script refuses to run if the sponsor and
inner source are the same key (or, for `cancel`, if the sponsor is one of the
cancel parties).

### 6.4 Abuse limits per member

Sponsorship is not free to the operator, so the off-chain sponsor service
must cap its exposure per member:

- **One claim per open tranche per commitment.** On-chain, a tranche can be
  claimed once (`AlreadyClaimed`); the service should deduplicate by
  `(contract_id, tranche)` before paying a fee.
- **Rate limit per member address**: e.g. at most N sponsored transactions
  per rolling 24h, and at most one in-flight fee-bump per member wallet.
- **Allow-list contract calls**: only fee-bump the claim methods above (and
  `cancel` if the service supports it) on allow-listed contract IDs. Refuse
  arbitrary invocations.
- **Fee cap per transaction**: reject inner transactions whose fee or
  resource footprint exceeds a fixed budget.
- **Reserve sponsorship cap**: sponsor trustlines only for the settlement
  asset, never arbitrary assets, with a per-member sponsored-reserve cap.
- **Revocable sponsorship**: the sponsor can stop sponsoring future claims at
  any time without affecting the member's existing funds or claim rights.

These limits live in the relayer service (off-chain), not in the escrow
contract — the contract has no admin surface by design (PRD §4.5).

### 6.5 Testnet transcript — claim from a zero-XLM account

The acceptance criterion for #458 is a testnet transcript of a claim from an
account holding **zero XLM**. It needs testnet access and a funded sponsor
key; capture it as follows:

```sh
# 1. Fresh member key, never funded (balance 0 XLM).
stellar keys generate --global member-zero --network testnet --fund false
stellar account balance --account "$(stellar keys address member-zero)" \
  --network testnet          # expect: account not found / 0 XLM

# 2. Sponsor funds the account reserve and sponsored trustline, then the
#    member signs the claim invocation (via a staging service or wallet).

# 3. Relayer fee-bumps and submits:
INNER_SOURCE_SECRET="$MEMBER_SECRET" SPONSOR_SECRET="$SPONSOR_SECRET" \
  node scripts/fee-bump-submit.mjs "$ESCROW_ID" claim_advance_1

# 4. Record: inner tx hash, fee-bump tx hash, explorer links, member
#    balance before (0 XLM, 0 USDC) and after (0 XLM, claim amount USDC).
```

Paste the resulting hashes and stellar.expert links into the PR before
merging so the criterion is verifiably met.
