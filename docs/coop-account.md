# Cooperative smart account (`contracts/coop-account`)

Issues: #459 (passkey account), #460 (time-locked recovery), #461 (spending
policy), #462 (escrow lifecycle with the account as `cooperative`).

The decision record is
[`HarvestLock/docs/cooperative-wallet-recovery.md`](https://github.com/Agrisettle/HarvestLock/blob/main/docs/cooperative-wallet-recovery.md),
and PRD §4.6 is the requirement. This crate is §4 of that record, with two
changes the later issues asked for: recovery is time-locked instead of
atomic (#460), and there is a spending policy (#461). §4.2 of the record said
to leave limits and time locks out of v1. #460 and #461 are the maintainers
asking for them, so they are in.

## 1. What it is

A Soroban custom account. Its `C...` address is the cooperative. The escrow
stores that address as `cooperative` and calls `require_auth()` on it like on
any other address. The host then calls the account's `__check_auth`, which
decides if the signatures are enough. **The escrow needs no change.**
`contracts/coop-account/tests/escrow_lifecycle.rs` proves that at unit level
(§7 covers testnet).

Because the escrow only knows the `C...` address, a commitment survives the
lead changing phones or leaving. Recovery swaps the key inside the account
and the address stays the same. `the_commitment_survives_a_lead_key_rotation`
runs exactly that: first advance claimed with the old passkey, recovery,
second advance claimed with the new one.

## 2. Signers

| who | key | used for |
|-----|-----|----------|
| lead | WebAuthn passkey (P-256) on the lead's phone | everyday cooperative calls, alone |
| co-signer | passkey or ed25519 | second signature on anything outside the lead's allowance; also a recovery signer |
| warehouse operator | passkey or ed25519 (an institution may keep an organisational key, §4.2) | recovery |
| further officer | passkey or ed25519 | recovery |

`Config` holds the lead, the recovery set (up to 5), the recovery threshold
(the design uses 2 of 3), which recovery signer is the co-signer (an index),
the recovery delay, and the SHA-256 of the WebAuthn RP ID. All of it is set
by `__constructor` in the deploy transaction, so nobody can initialise the
account with their own keys first (§4.1).

Each signer can have `expires_at_ledger`. After that ledger it does not
count. That is for a throwaway key, like the one §4.4 uses for the onboarding
rotation drill.

An auth entry's signature is a `Vec<Approval>`. Each approval names a role
(`Lead` or `Recovery(i)`) and carries a proof: a WebAuthn assertion for a
passkey, or a raw ed25519 signature over the payload for an ed25519 key. A
role can appear once. A wrong proof type, an unknown index or an expired
signer is refused before any signature is checked.

Signatures expire on their own as well: the host puts
`signature_expiration_ledger` into the signed payload and refuses the entry
after that ledger. The host also consumes the entry's nonce, so an entry
cannot be replayed. Both are tested in `tests/check_auth.rs`.

## 3. WebAuthn checks

A passkey signs `authenticatorData || SHA-256(clientDataJSON)`, not the
Soroban payload. The payload goes in as the WebAuthn challenge. The account
checks, in this order:

1. `authenticatorData` is 37 bytes to 1 KiB.
2. It starts with the stored RP ID hash.
3. Flags have User Present and User Verified. UV means a fingerprint, face
   or PIN check happened. Without it anyone with the unlocked phone could
   sign, so it is required.
4. `clientDataJSON` is at most 1 KiB and contains `"type":"webauthn.get"`.
5. `clientDataJSON` contains `"challenge":"<base64url(payload)>"`, closing
   quote included.
6. The P-256 signature verifies (host `secp256r1_verify`).

Steps 4 and 5 are a byte search, not a JSON parser. That is safe because the
browser escapes every `"` inside a string value, so `"challenge":"` with
plain quotes can only be the real key. A test smuggles both texts inside
another field and checks they are not accepted. Key order is not assumed,
because Chrome sometimes adds an extra field.

`origin` and `crossOrigin` are not checked on chain. The browser already
binds the origin to the RP ID, and step 2 checks the RP ID.

**Fixtures.** `tests/webauthn_vectors.rs` runs every ES256 assertion from the
W3C WebAuthn L3 spec's test vectors (§16) through `__check_auth`. The five
with UV pass. The four without UV are refused. Four of the five UV signatures
have a high `s` and are refused until normalised (see §6). The host-bound
tests use a software authenticator that builds the same bytes a phone does,
because a phone cannot sign inside `cargo test` and every host payload is
different.

## 4. Spending policy (#461)

Every context the account is asked to authorise is checked on its own, and
the signatures must cover all of them.

| context | needs |
|---------|-------|
| account's `initiate_recovery` / `cancel_recovery` | recovery threshold (lead not counted) |
| account's `veto_recovery` | lead |
| any other call on the account (`set_policy`) | lead + co-signer |
| `transfer(from = account, to, amount)` | lead alone if `to` is allow-listed and the rolling 24 h total for that asset stays within its limit, otherwise lead + co-signer |
| `approve` / `burn` from the account | lead + co-signer |
| function in `policy.lead_functions`, any other contract | lead |
| anything else, contract creation included | lead + co-signer |

Notes:

- The outflow rows come first. Putting `transfer` in `lead_functions` does
  not make transfers lead-only (tested).
- The window is rolling: a spend at time `t` counts until `t + 24 h`. Two
  transfers in one auth entry count together. Co-signed transfers do not use
  the lead's allowance. An asset with no limit cannot leave on the lead's
  signature at all. At most 32 lead-alone spends per asset are kept in the
  window; the 33rd needs the co-signer even under the limit.
- A muxed `to` is matched on its underlying address.
- `lead_functions` matches by name on any contract. A per-address list would
  need lead + co-signer for every new escrow the factory deploys. A name match
  cannot move the cooperative's money by itself: a token leaving the account
  is always a separate `transfer` context on the token contract, and the
  outflow rows apply to it.
- `set_policy` replaces the whole policy and needs lead + co-signer.

### Recommended `lead_functions`

These are the escrow's cooperative entry points that either pay the
cooperative's own address, or change the commitment without changing where
the cooperative's or its members' money goes. Several of them also need the
buyer's signature. The list lives in `tests/common/mod.rs` as
`RECOMMENDED_LEAD_FUNCTIONS`; keep the two the same.

`claim_advance_1`, `claim_advance_2`, `claim_advance`,
`claim_all_open_tranches`, `set_allocation`, `set_allocation_root`,
`ready_for_delivery`, `consent_multi_commitment`, `set_buyer_approval`,
`extend_delivery_deadline`, `flag_dispute`, `flag_dispute_with_reason`,
`add_evidence`, `resolve_dispute`, `resolve_dispute_split`, `cancel`,
`reassign_buyer`.

Left out on purpose, so they need the co-signer:

- `bind_member_wallet`: decides where a member's share is paid.
- `assign_receivable`, `revoke_receivable`: sell or take back the
  settlement proceeds.
- `cancel_with_unwind`, `add_tranche`, `configure_yield`, `set_cover`,
  `set_member_registry`, `reassign_operator`, `replace_oracle_config`,
  `configure_arbiter`, `configure_arbiter_panel`, `configure_arbitration`,
  `configure_depeg_breaker`: change money terms or who has power over the
  commitment.
- `fund_arbiter_fee`: pulls tokens from the cooperative (and the transfer
  inside it goes through the outflow rule anyway).

When the escrow gains a new cooperative entry point, it needs the co-signer
until someone adds it to the list. That is the safe default.

## 5. Budget (#459)

From `tests/budget.rs` (`cargo test -p harvestlock-coop-account --test budget
-- --nocapture`). Native host metering, same caveat as the escrow's
`tests/budget.rs`: the P-256 check, SHA-256 and storage are host functions and
are metered as on chain; the account's own byte handling is not metered in
native runs. The mainnet per-transaction limit is 400,000,000 instructions.

| case | CPU instructions | % of mainnet tx limit | memory bytes |
|------|-----------------:|----------------------:|-------------:|
| `__check_auth`: 1 passkey (lead) | 3,237,302 | 0.81% | 99,170 |
| `__check_auth`: 2 passkeys (lead + co-signer) | 6,277,290 | 1.57% | 99,720 |
| `__check_auth`: passkey + ed25519 (lead + operator) | 3,945,234 | 0.99% | 73,147 |
| invocation: escrow-style call, 1 passkey | 3,289,417 | 0.82% | 117,752 |
| invocation: co-signed call, 2 passkeys | 6,333,451 | 1.58% | 119,579 |
| invocation: SAC transfer within allowance, 1 passkey | 3,572,220 | 0.89% | 219,200 |

Each passkey costs about 3 million instructions, almost all of it the P-256
verification. Two cost twice one. The test fails if any case goes over 5% of
the limit or two signatures cost 2.5× one.

## 6. Notes for the coop-pwa (#462)

Things a client has to get right. Most of them fail closed, so a mistake
shows up as a refused auth, not a security hole.

1. **Turn the DER signature into raw low-`s`.** The browser returns ASN.1 DER.
   Send 64 bytes `r || s`, and if `s > n/2` send `n - s`. The host refuses a
   high-`s` signature, and real authenticators produce one about half the
   time. Skipping this fails about every second sign-in.
2. **The challenge is the Soroban payload.** Simulate, take the
   `SorobanAuthorizationEntry` for the account, pick a random nonce and the
   expiration ledger, hash the `HashIdPreimage::SorobanAuthorization`, and pass
   those 32 bytes as `challenge` to `navigator.credentials.get()`.
3. **Send `authenticatorData` and `clientDataJSON` exactly as returned.** Do
   not re-serialise the JSON.
4. **Ask for user verification.** `userVerification: "required"`. Without the
   UV flag the account refuses the assertion.
5. **Fix the RP ID before deploy.** `rp_id_hash` is SHA-256 of the RP ID
   (the coop-pwa's domain). Passkeys are bound to it too, so a new domain
   means new passkeys and a new account.
6. **Get the public key at registration.** Request ES256 (`alg: -7`) only.
   `response.getPublicKey()` returns SPKI DER; for P-256 the last 65 bytes are
   the uncompressed point the account stores.
7. **Simulate twice.** The first simulation records which auth is needed. It
   does not run `__check_auth`, so it misses the account's own reads, the
   spend record it may write, and the P-256 cost. Simulate again with the
   signed entry attached to get the real footprint and fee.
8. **Keep the expiration short.** A few hundred ledgers is plenty for a
   phone prompt. A long one only gives a stolen entry more time.
9. **Someone else pays the fee.** The account cannot be a transaction source.
   The API's fee payer (see `scripts/fee-bump-submit.mjs`) submits; the lead
   never needs XLM.
10. **SMS on recovery events.** `recovery_initiated`, `recovery_vetoed`,
    `recovery_cancelled`, `recovery_executed`, each with the attempt id as a
    topic. On `recovery_initiated` the lead should hear first, because the
    veto only works until `executable_at`.

## 7. Testnet run (#462, second half) — not done yet

`cargo test` cannot hold a phone. This is what the live run has to show, in
order, recorded as a transcript in `transcripts/` like the other e2e runs:

1. Register a passkey on a real phone for the coop-pwa's RP ID and read its
   public key (§6 point 6).
2. Deploy `harvestlock-coop-account` with that key as lead and a recovery set
   (any keys will do for the run), using the same `lead_functions` as §4.
3. Deploy an escrow with the account's `C...` address as `cooperative`
   (`scripts/deploy.sh`), and drive it to `release_advance_1` with the
   existing e2e identities for buyer and warehouse.
4. Build `claim_advance_1`, simulate, sign the cooperative's auth entry with
   the phone (§6 points 1–4), re-simulate, submit through the fee payer.
   Record the transaction hash and the account's balance change.
5. Optional but worth it: one refused attempt (no UV, or a high-`s`
   signature) to show the failure the client sees.

Whatever breaks on the client side goes into §6.

## 8. Open questions and limits

- **A compromised lead can veto every recovery.** The veto protects an honest
  lead from a colluding recovery set, and a time lock cannot tell the two
  apart. Options: a unanimous recovery set skips the veto; or vetoes are
  limited (for example one per 30 days). Both are policy choices for the
  maintainers; #465's recovery drill is the place to decide.
- **The recovery set cannot change.** Replacing a departed officer or a new
  warehouse operator means a new account. This is §7 question 1 of the
  decision record.
- **The co-signer is an index into the recovery set.** Same fix as above if
  the set ever becomes changeable.
- **No upgrade path.** Like the escrow, a new version is a new account.
- **Delays use ledger time.** `recovery_delay_secs` and the spend window
  compare against the ledger's close time, the same clock the escrow uses for
  its deadlines.
