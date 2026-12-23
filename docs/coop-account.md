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

The fuller table #464 asked for (1, 2 and 3 passkeys, with and without the
allowance check, against the per-transaction limits) is in
[`gas-costs.md`](./gas-costs.md#cooperative-passkey-account--secp256r1webauthn-verification-464),
generated by `tests/passkey_costs.rs`.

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

## 9. Interface (#466)

| Function | Auth | Does |
|---|---|---|
| `__constructor(config: Config, policy: Policy)` | none (runs once, in the deploy transaction) | sets the lead, recovery set, threshold, co-signer, delay, RP ID hash and policy, or panics with the `AccountError` that makes them invalid |
| `initiate_recovery(new_lead: Signer) -> u32` | `recovery_threshold` recovery signers | records the attempt, returns its id. `RecoveryPending` if one is already pending; `DuplicateSigner` if `new_lead` is already a signer |
| `veto_recovery()` | the lead | removes the pending attempt. `VetoWindowClosed` from `executable_at` on |
| `cancel_recovery()` | `recovery_threshold` recovery signers | removes the pending attempt at any time before it executes |
| `execute_recovery()` | none | from `executable_at`, makes `new_lead` the lead. The old key never signs again |
| `set_policy(policy: Policy)` | lead + co-signer | replaces the whole spending policy |
| `config() -> Config` | none | signers and recovery settings |
| `policy() -> Policy` | none | the spending policy |
| `pending_recovery() -> Option<PendingRecovery>` | none | `{ id, new_lead, initiated_at, executable_at }` |
| `spent_in_window(asset) -> i128` | none | what the lead has sent alone of `asset` in the rolling 24 h |
| `__check_auth(payload, Vec<Approval>, contexts)` | called by the host | §2–§4 |

Events, each with the attempt id as a topic: `recovery_initiated`
(`new_lead`, `initiated_at`, `executable_at`), `recovery_vetoed`,
`recovery_cancelled`, `recovery_executed` (`old_lead`, `new_lead`). Also
`policy_updated` (the three list lengths).

Errors (`AccountError`): `InvalidRecoverySet` 1, `InvalidThreshold` 2,
`InvalidCoSigner` 3, `DuplicateSigner` 4, `InvalidSignerKey` 5,
`SignerExpired` 6, `InvalidRecoveryDelay` 7, `InvalidPolicy` 8,
`EmptyContext` 10, `TooManyApprovals` 11, `UnknownSigner` 12,
`DuplicateApproval` 13, `ProofKeyMismatch` 14, `LeadRequired` 20,
`CoSignerRequired` 21, `RecoveryThresholdNotMet` 22,
`MalformedAuthenticatorData` 30, `RpIdMismatch` 31, `UserNotPresent` 32,
`UserNotVerified` 33, `ClientDataTooLong` 34, `WrongClientDataType` 35,
`ChallengeMismatch` 36, `RecoveryPending` 40, `NoPendingRecovery` 41,
`RecoveryNotReady` 42, `VetoWindowClosed` 43. A signature that does not
verify (P-256 or ed25519) has no code: the host aborts the call.

## 10. Recovery drills (#465)

Generated from
[`contracts/coop-account/tests/recovery_drill.rs`](../contracts/coop-account/tests/recovery_drill.rs),
which runs every drill and fails if this table drifts from it. Drills 2 and 4
record the open question in §8 as it behaves today; if the maintainers pick
one of the §8 options, those two tests change with it.

<!-- recovery-drills:begin -->
| # | Scenario | Expected outcome | Residual risk | Test |
|---|---|---|---|---|
| D1 | Lost lead key | Any two of the three recovery signers (here the co-signer's passkey and the warehouse operator's organisational key) start a recovery to a new passkey. Nobody can execute it before the 3-day delay; anyone can after it. The new key then works and the old one is refused. | Nothing that needs the lead can happen during the delay, because the recovery set cannot act as the cooperative. Keep `recovery_delay_secs` shorter than the escrow windows the cooperative must meet (7-day claim windows today). | `recovery_drill.rs::drill_lost_lead_key` |
| D2 | Stolen phone used during the recovery delay | The thief cannot pay themselves: the lead alone can only pay allow-listed destinations, within the daily limit, and calls outside `lead_functions` need the co-signer. But the thief can veto every recovery the set starts, and nothing overrides the veto. | Open, for the maintainers (§8): a thief who keeps the phone and vetoes each attempt before `executable_at` keeps the lead key indefinitely, with the lead's everyday powers (`lead_functions`, the daily limit to allow-listed payees). A thief who misses one veto window loses it. | `recovery_drill.rs::drill_stolen_phone_during_recovery_delay` |
| D3 | Recovery set colludes without the lead | Colluding recovery signers (two, or all three) can start a recovery to their own key, but the lead vetoes it within the delay and nothing changes. They cannot act as the cooperative meanwhile. | The lead has to see `recovery_initiated` before `executable_at`. A lead who is offline for the whole delay loses the account to a colluding set. | `recovery_drill.rs::drill_recovery_set_colludes_without_the_lead` |
| D4 | Lead vetoes a legitimate recovery repeatedly | Every veto inside the window cancels the attempt, round after round. A veto after `executable_at` is refused and the recovery executes. The recovery set can also withdraw its own attempt. | Open, for the maintainers (§8): the veto that protects an honest lead in drill 3 is the same veto that lets a hostile lead block recovery here. The contract cannot tell the two apart. | `recovery_drill.rs::drill_lead_vetoes_a_legitimate_recovery_repeatedly` |
<!-- recovery-drills:end -->

## 11. Auth payload and client signing, step by step (#466)

The account's credential in a `SorobanAuthorizationEntry` is an
`ScVal::Vec` of `Approval`s. Each is a `#[contracttype]` struct, so an
`ScVal::Map` with its keys sorted by name:

| Field | Encoding |
|---|---|
| `proof` | `Proof::WebAuthn(WebAuthnAssertion)` → `Vec[Symbol("WebAuthn"), Map{ authenticator_data: Bytes, client_data_json: Bytes, signature: BytesN<64> }]`, or `Proof::Ed25519(sig)` → `Vec[Symbol("Ed25519"), BytesN<64>]` |
| `role` | `Role::Lead` → `Vec[Symbol("Lead")]`, or `Role::Recovery(i)` → `Vec[Symbol("Recovery"), U32(i)]` |

What is signed:

1. The host computes `payload = SHA-256(XDR(HashIdPreimage::SorobanAuthorization
   { network_id, nonce, signature_expiration_ledger, invocation }))`. The
   invocation is the whole tree the entry authorizes, arguments included.
2. A passkey signs `authenticatorData ‖ SHA-256(clientDataJSON)`, where
   `clientDataJSON` carries `challenge = base64url(payload)`, unpadded (43
   characters). The account checks it as in §3.
3. An ed25519 signer signs the 32-byte `payload` directly.

Steps for one cooperative call, `escrow.claim_advance_1()` for example. §6
has the reasons behind each.

1. Build the transaction and simulate it. Take the auth entry with
   `SorobanCredentials::Address` for the account.
2. Pick the nonce and set `signature_expiration_ledger` a few hundred ledgers
   ahead (§6.8). A co-signed call needs enough time to pass the entry to the
   second phone.
3. Compute `payload` as in step 1 above, from the entry's own fields.
4. On each signer's phone, call `navigator.credentials.get` with
   `challenge = payload` (the 32 raw bytes), `rpId` = the coop app's RP ID,
   `allowCredentials` = that signer's credential, and
   `userVerification: "required"` (§6.4).
5. Keep `authenticatorData` and `clientDataJSON` byte for byte (§6.3). Turn
   the DER signature into raw `r ‖ s` and replace a high `s` with `n − s`
   (§6.1).
6. Build the `Vec<Approval>`: `Role::Lead` for the lead, `Role::Recovery(i)`
   with the signer's index for everyone else. Order does not matter, but each
   role may appear only once.
7. Put it in the entry's `signature`, simulate again for the real footprint
   (§6.7), then submit through the fee payer (§6.9).

## 12. Threat table (#466)

Every row ends in a test that shows the defence, "accepted risk", or "open"
(a decision §8 leaves to the maintainers).
`threat_model.rs::every_threat_links_to_a_test_or_an_accepted_risk` fails if
a row names a test that does not exist. Test files are in
`contracts/coop-account/tests/`, except `household.rs`
(`contracts/household-account/tests/`).

<!-- threat-table:begin -->
| # | Threat | Defence | Verdict |
|---|---|---|---|
| T1 | A phishing site gets the lead to sign for its own relying party | `authenticatorData` must start with the account's RP ID hash | `threat_model.rs::an_assertion_for_another_relying_party_is_refused` |
| T2 | A valid assertion from one authorization is replayed in another | the challenge must be this entry's payload | `threat_model.rs::an_assertion_for_another_payload_is_refused` |
| T3 | The expected challenge text is smuggled inside another JSON field | the search needs the unescaped `"challenge":"` key | `threat_model.rs::a_challenge_smuggled_inside_another_field_is_refused` |
| T4 | The same signed entry is submitted twice | the host consumes the entry's nonce | `threat_model.rs::a_replayed_entry_is_refused` |
| T5 | A key that is not on the account signs | roles must exist; a stranger's key fails verification | `threat_model.rs::an_unknown_signer_index_is_refused` |
| T6 | One recovery signer counts twice toward the threshold | each role at most once | `threat_model.rs::one_role_cannot_approve_twice` |
| T7 | Someone with the unlocked phone signs without the lead's PIN or biometric | UP and UV flags required | `threat_model.rs::user_presence_and_verification_are_required` |
| T8 | A registration response is passed off as a signature | `type` must be `webauthn.get` | `threat_model.rs::a_registration_ceremony_is_not_an_assertion` |
| T9 | Truncated, oversized or forged assertions | length bounds, then the host's P-256 check | `threat_model.rs::malformed_assertions_are_refused` |
| T10 | An ed25519 proof offered for a passkey (or the reverse) | proof kind must match the stored key | `threat_model.rs::a_proof_of_the_wrong_kind_is_refused` |
| T11 | Padded approval lists or an empty context list | at most one approval per signer; contexts required | `threat_model.rs::too_many_approvals_or_no_context_are_refused` |
| T12 | A throwaway onboarding key keeps working after its last ledger | `expires_at_ledger` | `threat_model.rs::a_throwaway_lead_key_stops_counting_after_it_expires` |
| T13 | The recovery set acts as the cooperative | everyday contexts need the lead | `threat_model.rs::recovery_signers_alone_cannot_act_as_the_cooperative` |
| T14 | The lead alone calls something off `lead_functions`, deploys a contract or changes the policy | those need the co-signer | `threat_model.rs::calls_outside_lead_functions_need_the_co_signer` |
| T15 | A stolen lead key pays the thief | the lead alone pays only allow-listed destinations, within the daily limit | `threat_model.rs::the_lead_alone_cannot_pay_outside_the_allowance`, `recovery_drill.rs::drill_stolen_phone_during_recovery_delay` |
| T16 | A stolen lead key drains the allowance in many small payments | rolling window, at most 32 lead-alone spends in it | `threat_model.rs::the_window_is_rolling_and_capped` |
| T17 | `transfer` added to `lead_functions` makes transfers lead-only | the outflow rule is checked first | `threat_model.rs::naming_transfer_in_lead_functions_does_not_bypass_the_outflow_rule` |
| T18 | The lead key is lost | recovery set rotates it after the delay | `recovery_drill.rs::drill_lost_lead_key` |
| T19 | The recovery set (two or all three) colludes to take over | the lead vetoes within the delay | `recovery_drill.rs::drill_recovery_set_colludes_without_the_lead` |
| T20 | The set colludes while the lead is offline for the whole delay | `recovery_initiated` SMS to the lead first (§6.10) | accepted risk (D3) |
| T21 | A hostile lead, or a thief with the lead's phone, vetoes every recovery | none today; options in §8 | open (§8; behaviour pinned by D2 and D4 in §10) |
| T22 | A thief keeps the lead's everyday powers while vetoing | bounded by `lead_functions`, the allow-list and the daily limit | open (§8; D2) |
| T23 | Passkey checks make a cooperative call too expensive to land | every measured case stays under half the transaction limits | `passkey_costs.rs::passkey_auth_stays_within_half_the_transaction_limits` |
| T24 | A recovery signer leaves and cannot be replaced | the recovery set is fixed; a new account is the fix | accepted risk (§8) |
| T25 | The passkey provider or its cloud sync is compromised | outside the contract: the account trusts whoever holds the key | accepted risk (wallet layer) |
| T26 | A wallet cannot sign contract-account auth entries | the live run in §7 | accepted risk (until §7 is done) |
| T27 | A household member claims another member's share through the account | a member key signs `claim` only for its own `member_hash` | `household.rs::a_member_key_cannot_claim_another_members_share` |
| T28 | A member signs the escrow's `claim_share` (or `bind_member_wallet`) directly | a member key signs nothing outside the household account | `household.rs::a_member_key_cannot_sign_the_escrow_claim_directly` |
| T29 | A member moves tokens out of the household directly | token transfers are not on the list | `household.rs::a_member_key_cannot_move_tokens_out_directly` |
| T30 | A member withdraws another member's money, or more than their own | `withdraw` is per member and bounded by the balance | `household.rs::a_member_withdraws_up_to_their_own_balance_and_no_more` |
| T31 | A fake escrow passed to `claim` inflates a member's credit | credit is the measured balance change, which must equal what the escrow reports | `household.rs::an_escrow_that_misreports_its_payment_is_refused` |
| T32 | A household key is added or replaced without the cooperative, or without the household | both must sign | `household.rs::replacing_a_key_needs_the_cooperative_and_a_member` |
| T33 | The cooperative and one member re-key another member and claim their share | none: the cooperative already controls the allocation list | accepted risk (§13) |
| T34 | Every member key in a household is lost | none on chain: fall back to cooperative-mediated distribution (PRD §16.1) | accepted risk (§13) |
| T35 | Tokens sent to the household outside `claim` are credited to nobody | none: only claimed shares are credited | accepted risk (§13) |
<!-- threat-table:end -->

## 13. Shared handsets: the household account (#463)

PRD §16.1: one phone number cannot be one wallet identity for three farmers.
[`contracts/household-account`](../contracts/household-account/src/lib.rs)
gives a shared handset one `C...` address and each member their own ed25519
sub-key on the device, kept under that member's own PIN. A ledger inside the
account keeps each member's money apart. It is separate from the
cooperative's account above and does not depend on it.

How a member gets paid:

1. The cooperative commits the household address as the wallet in each of
   those members' allocation leaves (Rung 2).
2. A member calls `claim(member_hash, escrow, share_bps, proof)`. The account
   calls the escrow's `claim_share` itself, so the escrow's
   `wallet.require_auth()` is met by the account being the caller. It credits
   the member with what its token balance actually went up by, and fails the
   whole claim if that is not what the escrow says it paid.
3. The member calls `withdraw(member_hash, to, amount)` to move their money
   wherever they choose.

What a member key can sign, `MemberSignature { member_hash, signature }`
(ed25519 over the host payload):

| Invocation of the household account | Condition |
|---|---|
| `claim`, `withdraw` | first argument is the signer's own `member_hash` |
| `set_member_key`, `remove_member` | always; the function also needs the cooperative |
| anything else, any other contract | refused |

The account can never be bound as a Rung 3 push wallet: `bind_member_wallet`
needs the wallet's signature, and a member key cannot give it. So every share
reaching the account comes through `claim` and is credited.

Key management needs the cooperative **and** one current member: adding a
member (up to 8), replacing a lost key, removing a member. A member cannot be
removed while they hold a balance, and the last key cannot be removed.

Residual risks, also in §12:

- **T33.** The cooperative and one member together can re-key a third member.
  This is accepted because the cooperative already decides who is on the
  allocation list. The member's money is safe once withdrawn.
- **T34.** If every member key is lost, nobody can co-sign a re-key and the
  credited balances stay where they are. A household where that is likely
  should use cooperative-mediated distribution instead, which is PRD §16.1's
  own fallback.
- **T35.** Tokens sent to the account outside `claim` sit there uncredited.
