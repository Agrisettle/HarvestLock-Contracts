//! HarvestLock cooperative smart account (#459–#461).
//!
//! PRD §4.6 says cooperative officers must never hold a seed phrase, and that
//! a lost or departed lead must not strand a commitment. The decision record
//! is `HarvestLock/docs/cooperative-wallet-recovery.md`. This contract is its
//! §4: a Soroban custom account whose `C...` address is the cooperative's
//! on-chain identity. The escrow stores that address as `cooperative` and
//! calls `require_auth()` on it. The host then calls this contract's
//! `__check_auth`. The escrow does not change at all, and `tests/escrow_lifecycle.rs`
//! (#462) proves that.
//!
//! ## Signers
//!
//! * **Lead.** A WebAuthn passkey on the lead's phone (P-256, see
//!   [`webauthn`]). It can sign on its own for everyday cooperative work.
//! * **Recovery set.** Up to [`MAX_RECOVERY_SIGNERS`] signers. The design
//!   names three: the co-signer, the warehouse operator and one more officer.
//!   Each one is a passkey or a plain ed25519 key. The ed25519 option is for
//!   an institution, like a warehouse operator, that holds an organisational
//!   key instead of a personal passkey (§4.2 "Institutional signer").
//! * **Co-signer.** One member of the recovery set, chosen by index. Their
//!   approval is needed, together with the lead's, for anything outside the
//!   lead's everyday allowance (#461).
//!
//! Every signer can carry an optional `expires_at_ledger`. After that ledger
//! the signer no longer counts. This is meant for a throwaway key, like the one
//! §4.4 uses for the onboarding rotation drill. Every signature also expires
//! on its own: the host puts `signature_expiration_ledger` into the payload
//! and refuses the entry after it. A replayed entry fails on the host's nonce
//! check.
//!
//! ## What each call needs (`__check_auth`)
//!
//! The host passes every context this account is being asked to authorise,
//! including nested ones. Each context is checked on its own, and the
//! signatures must satisfy all of them:
//!
//! | context | needs |
//! |---------|-------|
//! | this account's `initiate_recovery`, `cancel_recovery` | `recovery_threshold` recovery signers (the lead is not counted) |
//! | this account's `veto_recovery` | the lead |
//! | any other call on this account (`set_policy`) | lead + co-signer |
//! | `transfer(from = this account, to, amount)` on any contract | lead alone if `to` is allow-listed and the asset's rolling 24 h total stays within its limit; otherwise lead + co-signer |
//! | `approve` / `burn` with `from` = this account | lead + co-signer |
//! | a function named in `policy.lead_functions`, on any other contract | the lead |
//! | anything else, including contract creation | lead + co-signer |
//!
//! The outflow rows come before the `lead_functions` row, so adding
//! `transfer` to `lead_functions` does not make transfers lead-only.
//!
//! The `lead_functions` rule is by function name on any contract, and that
//! is on purpose. The factory deploys a new escrow for every commitment, so a
//! list of contract addresses would need lead + co-signer before each new
//! deal. A name match on a contract that is not one of our escrows cannot
//! move the cooperative's money on its own. Moving a token out of this
//! account needs this account's auth on the token's own `transfer`. That is a
//! separate context, and the outflow rows apply to it.
//!
//! ## Recovery (#460)
//!
//! Recovery is time-locked, not immediate. The decision record suggested an
//! atomic `rotate_lead`. #460 replaced that, because an atomic rotation lets
//! two colluding recovery signers take the account straight away.
//!
//! 1. `initiate_recovery(new_lead)` is approved by `recovery_threshold`
//!    recovery signers. It records the attempt and when it can execute.
//! 2. Until `executable_at`, the current lead can `veto_recovery`. The
//!    recovery set can also withdraw its own attempt with `cancel_recovery`.
//! 3. From `executable_at`, anyone can call `execute_recovery`. It swaps the
//!    lead key, and the old key can never sign again. No auth is needed,
//!    because the lead may have lost the only device that could sign.
//!
//! Only one attempt can be pending at a time. A second `initiate_recovery`
//! fails with [`AccountError::RecoveryPending`] until the first one is vetoed,
//! cancelled or executed. Each step emits an event the API can turn into an
//! SMS to every officer.
//!
//! ## What is deliberately not here
//!
//! * No upgrade function and no admin key. Changing the code means deploying
//!   a new account and moving to it, the same as the escrow.
//! * The recovery set cannot be changed after deploy. Replacing a departed
//!   officer means a new account. This is open question 1 in §7 of the
//!   decision record, and it is listed in `docs/coop-account.md`.
//! * A compromised lead can veto every recovery. The veto exists to protect an
//!   honest lead from a colluding recovery set, and a time lock cannot tell
//!   the two cases apart. `docs/coop-account.md` §8 has the options. #465's
//!   recovery drill is where this should be decided.

#![no_std]

pub mod webauthn;

use soroban_sdk::auth::{Context, ContractContext, CustomAccountInterface};
use soroban_sdk::crypto::Hash;
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, symbol_short, Address,
    Bytes, BytesN, Env, Map, MuxedAddress, Symbol, TryFromVal, Vec,
};

/// Most recovery signers an account can have. The design uses three. The cap
/// keeps the `Recovery(index)` bitmask and the approval list small.
pub const MAX_RECOVERY_SIGNERS: u32 = 5;
/// Most function names in `Policy::lead_functions`.
pub const MAX_LEAD_FUNCTIONS: u32 = 32;
/// Most allow-listed destinations in `Policy::destinations`.
pub const MAX_DESTINATIONS: u32 = 20;
/// Most assets with a daily limit in `Policy::daily_limits`.
pub const MAX_LIMITED_ASSETS: u32 = 8;
/// Length of the rolling window for the lead's own spending.
pub const SPEND_WINDOW_SECS: u64 = 24 * 60 * 60;
/// Most lead-alone spends of one asset kept in the window. When it is full,
/// the next transfer needs the co-signer even if it is within the limit. That
/// bounds what `__check_auth` reads, and a lead making 32 separate payments in
/// a day is unusual enough to ask a second person about.
pub const MAX_WINDOW_SPENDS: u32 = 32;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum AccountError {
    // --- configuration: constructor, set_policy, initiate_recovery ---
    /// The recovery set is empty or has more than [`MAX_RECOVERY_SIGNERS`].
    InvalidRecoverySet = 1,
    /// `recovery_threshold` is 0 or larger than the recovery set.
    InvalidThreshold = 2,
    /// `co_signer` is not an index into the recovery set.
    InvalidCoSigner = 3,
    /// The same key appears twice among the lead and the recovery set.
    DuplicateSigner = 4,
    /// A secp256r1 key is not an uncompressed SEC1 point (`0x04 || x || y`).
    InvalidSignerKey = 5,
    /// A signer's `expires_at_ledger` has passed.
    SignerExpired = 6,
    /// `recovery_delay_secs` is 0, or adding it to the ledger time overflows.
    InvalidRecoveryDelay = 7,
    /// The policy is over one of its size caps or has a negative limit.
    InvalidPolicy = 8,

    // --- __check_auth: who signed ---
    /// The host passed no contexts. Refused rather than approved.
    EmptyContext = 10,
    /// More approvals than there are signers.
    TooManyApprovals = 11,
    /// `Recovery(index)` names a signer that does not exist.
    UnknownSigner = 12,
    /// The same role signed twice in one auth entry.
    DuplicateApproval = 13,
    /// A WebAuthn proof for an ed25519 signer, or the reverse.
    ProofKeyMismatch = 14,

    // --- __check_auth: policy ---
    /// A context needs the lead's approval and it is missing.
    LeadRequired = 20,
    /// A context needs the co-signer as well as the lead.
    CoSignerRequired = 21,
    /// A recovery call has fewer than `recovery_threshold` recovery signers.
    RecoveryThresholdNotMet = 22,

    // --- WebAuthn assertion checks (see `webauthn`) ---
    /// `authenticatorData` is shorter than 37 bytes or longer than 1 KiB.
    MalformedAuthenticatorData = 30,
    /// `authenticatorData` was made for a different relying party.
    RpIdMismatch = 31,
    /// The User Present flag is not set.
    UserNotPresent = 32,
    /// The User Verified flag is not set: no biometric or PIN check happened.
    UserNotVerified = 33,
    /// `clientDataJSON` is longer than 1 KiB.
    ClientDataTooLong = 34,
    /// `clientDataJSON` is not a `webauthn.get` (sign-in) response.
    WrongClientDataType = 35,
    /// `clientDataJSON` does not carry this call's payload as its challenge.
    ChallengeMismatch = 36,

    // --- recovery ---
    /// A recovery attempt is already pending.
    RecoveryPending = 40,
    /// There is no pending recovery attempt.
    NoPendingRecovery = 41,
    /// The recovery delay has not passed yet.
    RecoveryNotReady = 42,
    /// The veto window closed when the recovery delay passed.
    VetoWindowClosed = 43,
}

/// A public key the account can check a signature against.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignerKey {
    /// A WebAuthn passkey: an uncompressed SEC1 P-256 public key
    /// (`0x04 || x || y`). Proved with [`Proof::WebAuthn`].
    Secp256r1(BytesN<65>),
    /// A plain ed25519 key for an institutional signer that holds an
    /// organisational secret. Proved with [`Proof::Ed25519`] over the raw
    /// Soroban payload.
    Ed25519(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Signer {
    pub key: SignerKey,
    /// The last ledger at which this signer still counts. `None` means it
    /// never expires.
    pub expires_at_ledger: Option<u32>,
}

/// What a browser returns from `navigator.credentials.get()`, with the
/// signature already turned into raw low-`s` form (see [`webauthn`]).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WebAuthnAssertion {
    pub authenticator_data: Bytes,
    pub client_data_json: Bytes,
    /// `r || s`, 32 bytes each, with `s` in the low half of the curve order.
    pub signature: BytesN<64>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Proof {
    WebAuthn(WebAuthnAssertion),
    Ed25519(BytesN<64>),
}

/// Which stored signer an approval claims to come from.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Lead,
    /// Index into the recovery set.
    Recovery(u32),
}

/// One signer's approval of the payload. An auth entry's signature is a
/// `Vec<Approval>`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Approval {
    pub role: Role,
    pub proof: Proof,
}

/// Who holds the account and how recovery works. Fixed at deploy, except
/// that `execute_recovery` replaces `lead`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    pub lead: Signer,
    pub recovery: Vec<Signer>,
    /// How many recovery signers must approve `initiate_recovery` and
    /// `cancel_recovery`.
    pub recovery_threshold: u32,
    /// Index of the co-signer in `recovery`.
    pub co_signer: u32,
    /// How long the lead has to veto a recovery attempt.
    pub recovery_delay_secs: u64,
    /// SHA-256 of the WebAuthn RP ID (the coop app's domain). Every passkey
    /// assertion must be made for it.
    pub rp_id_hash: BytesN<32>,
}

/// What the lead may do alone (#461). Changed with `set_policy`, which needs
/// the lead and the co-signer.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Policy {
    /// Function names the lead may call alone on any contract other than this
    /// account, such as the escrow's cooperative entry points.
    /// `docs/coop-account.md` §4 has the recommended list.
    pub lead_functions: Vec<Symbol>,
    /// Asset contract → most the lead may transfer alone in any rolling
    /// [`SPEND_WINDOW_SECS`]. An asset that is not listed has a limit of 0.
    pub daily_limits: Map<Address, i128>,
    /// Recipients the lead may pay alone, within the limit.
    pub destinations: Vec<Address>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingRecovery {
    /// Counts up from 1 over the account's life, so events from different
    /// attempts can be told apart.
    pub id: u32,
    pub new_lead: Signer,
    pub initiated_at: u64,
    /// From this ledger time `execute_recovery` succeeds and
    /// `veto_recovery` no longer does.
    pub executable_at: u64,
}

/// One transfer the lead signed alone, kept while it is inside the window.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Spend {
    pub at: u64,
    pub amount: i128,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Config,
    Policy,
    Pending,
    NextRecoveryId,
    Spends(Address),
}

/// Recovery started. The API should SMS every officer, the lead first.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryInitiated {
    #[topic]
    pub id: u32,
    pub new_lead: SignerKey,
    pub initiated_at: u64,
    pub executable_at: u64,
}

/// The current lead vetoed a pending recovery.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryVetoed {
    #[topic]
    pub id: u32,
}

/// The recovery set withdrew its own pending attempt.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryCancelled {
    #[topic]
    pub id: u32,
}

/// The lead key was replaced. `old_lead` can no longer sign anything.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryExecuted {
    #[topic]
    pub id: u32,
    pub old_lead: SignerKey,
    pub new_lead: SignerKey,
}

/// The lead and co-signer replaced the spending policy.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyUpdated {
    pub lead_functions: u32,
    pub limited_assets: u32,
    pub destinations: u32,
}

#[contract]
pub struct CoopAccount;

#[contractimpl]
impl CoopAccount {
    /// Sets the lead, recovery set and policy in one step. A constructor runs
    /// inside the deploy transaction, so nobody can initialise the account
    /// with their own keys first (§4.1).
    ///
    /// No auth required — the deployer chooses the keys. Panics with an
    /// [`AccountError`] if the config or policy is invalid.
    pub fn __constructor(env: Env, config: Config, policy: Policy) {
        if let Err(e) = Self::validate_config(&env, &config) {
            env.panic_with_error(e);
        }
        if let Err(e) = Self::validate_policy(&policy) {
            env.panic_with_error(e);
        }
        let storage = env.storage().instance();
        storage.set(&DataKey::Config, &config);
        storage.set(&DataKey::Policy, &policy);
        storage.set(&DataKey::NextRecoveryId, &1u32);
        Self::bump(&env);
    }

    /// Starts recovery to `new_lead`. It can execute after
    /// `recovery_delay_secs`, and the current lead can veto it until then.
    /// Returns the attempt's id.
    ///
    /// Requires this account's own auth, which `__check_auth` grants only with
    /// `recovery_threshold` recovery signers. The lead's signature does not
    /// count here.
    pub fn initiate_recovery(env: Env, new_lead: Signer) -> Result<u32, AccountError> {
        env.current_contract_address().require_auth();
        let config = Self::config(env.clone());
        if env.storage().instance().has(&DataKey::Pending) {
            return Err(AccountError::RecoveryPending);
        }
        Self::validate_signer(&env, &new_lead)?;
        if new_lead.key == config.lead.key || config.recovery.iter().any(|s| s.key == new_lead.key)
        {
            return Err(AccountError::DuplicateSigner);
        }
        let now = env.ledger().timestamp();
        let executable_at = now
            .checked_add(config.recovery_delay_secs)
            .ok_or(AccountError::InvalidRecoveryDelay)?;
        let id: u32 = env
            .storage()
            .instance()
            .get(&DataKey::NextRecoveryId)
            .unwrap_or(1);
        let pending = PendingRecovery {
            id,
            new_lead: new_lead.clone(),
            initiated_at: now,
            executable_at,
        };
        let storage = env.storage().instance();
        storage.set(&DataKey::Pending, &pending);
        storage.set(&DataKey::NextRecoveryId, &(id + 1));
        Self::bump(&env);
        RecoveryInitiated {
            id,
            new_lead: new_lead.key,
            initiated_at: now,
            executable_at,
        }
        .publish(&env);
        Ok(id)
    }

    /// Stops a pending recovery. Only works before `executable_at`.
    ///
    /// Requires this account's own auth, which `__check_auth` grants to the
    /// current lead alone.
    pub fn veto_recovery(env: Env) -> Result<(), AccountError> {
        env.current_contract_address().require_auth();
        let pending = Self::pending(&env)?;
        if env.ledger().timestamp() >= pending.executable_at {
            return Err(AccountError::VetoWindowClosed);
        }
        env.storage().instance().remove(&DataKey::Pending);
        RecoveryVetoed { id: pending.id }.publish(&env);
        Ok(())
    }

    /// Withdraws a pending recovery, for example one started with the wrong
    /// key. Works at any time before it executes.
    ///
    /// Requires this account's own auth, which `__check_auth` grants only with
    /// `recovery_threshold` recovery signers.
    pub fn cancel_recovery(env: Env) -> Result<(), AccountError> {
        env.current_contract_address().require_auth();
        let pending = Self::pending(&env)?;
        env.storage().instance().remove(&DataKey::Pending);
        RecoveryCancelled { id: pending.id }.publish(&env);
        Ok(())
    }

    /// Replaces the lead with the pending recovery's `new_lead`, once
    /// `executable_at` has passed. The old lead key can never sign again.
    ///
    /// Permissionless — no auth required. The delay and the veto window are
    /// the protection. The lead this replaces may have lost the only device
    /// that could sign.
    pub fn execute_recovery(env: Env) -> Result<(), AccountError> {
        let pending = Self::pending(&env)?;
        if env.ledger().timestamp() < pending.executable_at {
            return Err(AccountError::RecoveryNotReady);
        }
        if Self::expired(&env, &pending.new_lead) {
            return Err(AccountError::SignerExpired);
        }
        let mut config = Self::config(env.clone());
        let old_lead = config.lead.key.clone();
        config.lead = pending.new_lead.clone();
        let storage = env.storage().instance();
        storage.set(&DataKey::Config, &config);
        storage.remove(&DataKey::Pending);
        Self::bump(&env);
        RecoveryExecuted {
            id: pending.id,
            old_lead,
            new_lead: pending.new_lead.key,
        }
        .publish(&env);
        Ok(())
    }

    /// Replaces the spending policy (#461).
    ///
    /// Requires this account's own auth, which `__check_auth` grants only to
    /// the lead and the co-signer together.
    pub fn set_policy(env: Env, policy: Policy) -> Result<(), AccountError> {
        env.current_contract_address().require_auth();
        Self::validate_policy(&policy)?;
        env.storage().instance().set(&DataKey::Policy, &policy);
        Self::bump(&env);
        PolicyUpdated {
            lead_functions: policy.lead_functions.len(),
            limited_assets: policy.daily_limits.len(),
            destinations: policy.destinations.len(),
        }
        .publish(&env);
        Ok(())
    }

    /// The signers and recovery settings. No auth required — read-only view.
    pub fn config(env: Env) -> Config {
        env.storage()
            .instance()
            .get(&DataKey::Config)
            .expect("set by the constructor")
    }

    /// The spending policy. No auth required — read-only view.
    pub fn policy(env: Env) -> Policy {
        env.storage()
            .instance()
            .get(&DataKey::Policy)
            .expect("set by the constructor")
    }

    /// The pending recovery attempt, if any. No auth required — read-only
    /// view.
    pub fn pending_recovery(env: Env) -> Option<PendingRecovery> {
        env.storage().instance().get(&DataKey::Pending)
    }

    /// How much of `asset` the lead has sent alone in the current rolling
    /// window. No auth required — read-only view.
    pub fn spent_in_window(env: Env, asset: Address) -> i128 {
        let now = env.ledger().timestamp();
        Self::window_total(&Self::live_spends(&env, &asset, now))
    }
}

#[contractimpl]
impl CustomAccountInterface for CoopAccount {
    type Signature = Vec<Approval>;
    type Error = AccountError;

    /// Called by the host whenever something requires this account's auth.
    /// The signatures must cover every context; see the table in the crate
    /// docs. Order of work: cheap structural checks, then the policy, then the
    /// signatures, then the lead's spending is recorded. Any error rolls the
    /// whole invocation back, including that record.
    fn __check_auth(
        env: Env,
        signature_payload: Hash<32>,
        signatures: Vec<Approval>,
        auth_contexts: Vec<Context>,
    ) -> Result<(), AccountError> {
        if auth_contexts.is_empty() {
            return Err(AccountError::EmptyContext);
        }
        let config = Self::config(env.clone());
        let signed = Self::who_signed(&env, &config, &signatures)?;

        let policy = Self::policy(env.clone());
        let me = env.current_contract_address();
        let now = env.ledger().timestamp();
        let mut spends: Map<Address, i128> = Map::new(&env);
        for context in auth_contexts.iter() {
            match Self::classify(&env, &me, &policy, &context) {
                Rule::Need(need) => Self::require(need, &signed, &config)?,
                Rule::Transfer { asset, to, amount } => {
                    if !signed.lead {
                        return Err(AccountError::LeadRequired);
                    }
                    if signed.has(config.co_signer) {
                        continue;
                    }
                    Self::check_allowance(&env, &policy, now, &mut spends, asset, to, amount)?;
                }
            }
        }

        let payload: BytesN<32> = signature_payload.into();
        for approval in signatures.iter() {
            let signer = Self::signer_for(&config, approval.role);
            match (signer.key, approval.proof) {
                (SignerKey::Secp256r1(key), Proof::WebAuthn(assertion)) => {
                    webauthn::verify(&env, &key, &config.rp_id_hash, &payload, &assertion)?
                }
                (SignerKey::Ed25519(key), Proof::Ed25519(signature)) => env
                    .crypto()
                    .ed25519_verify(&key, &payload.clone().into(), &signature),
                // `who_signed` already refused every mismatched pair.
                _ => return Err(AccountError::ProofKeyMismatch),
            }
        }

        for (asset, amount) in spends.iter() {
            let mut live = Self::live_spends(&env, &asset, now);
            live.push_back(Spend { at: now, amount });
            env.storage().instance().set(&DataKey::Spends(asset), &live);
        }
        Self::bump(&env);
        Ok(())
    }
}

/// What one context needs.
enum Rule {
    Need(Need),
    /// `transfer` out of this account: the lead alone is enough if it fits the
    /// allowance, otherwise the co-signer is needed as well.
    Transfer {
        asset: Address,
        to: Address,
        amount: i128,
    },
}

#[derive(Clone, Copy)]
enum Need {
    Lead,
    LeadAndCoSigner,
    Recovery,
}

/// Which roles approved, after the structural checks.
struct Signed {
    lead: bool,
    /// Bit `i` set: recovery signer `i` approved.
    recovery: u32,
    recovery_count: u32,
}

impl Signed {
    fn has(&self, index: u32) -> bool {
        self.recovery & (1 << index) != 0
    }
}

impl CoopAccount {
    fn classify(env: &Env, me: &Address, policy: &Policy, context: &Context) -> Rule {
        let call = match context {
            Context::Contract(call) => call,
            Context::CreateContractHostFn(_) | Context::CreateContractWithCtorHostFn(_) => {
                return Rule::Need(Need::LeadAndCoSigner)
            }
        };
        if call.contract == *me {
            let name = &call.fn_name;
            return if *name == Symbol::new(env, "initiate_recovery")
                || *name == Symbol::new(env, "cancel_recovery")
            {
                Rule::Need(Need::Recovery)
            } else if *name == Symbol::new(env, "veto_recovery") {
                Rule::Need(Need::Lead)
            } else {
                Rule::Need(Need::LeadAndCoSigner)
            };
        }
        if let Some(rule) = Self::outflow(env, me, call) {
            return rule;
        }
        if policy.lead_functions.contains(&call.fn_name) {
            Rule::Need(Need::Lead)
        } else {
            Rule::Need(Need::LeadAndCoSigner)
        }
    }

    /// `transfer`, `approve` or `burn` whose first argument (`from`) is this
    /// account: the SEP-41 calls that move this account's own balance. Any
    /// argument that does not decode as expected falls back to needing the
    /// co-signer.
    fn outflow(env: &Env, me: &Address, call: &ContractContext) -> Option<Rule> {
        let is_transfer = call.fn_name == symbol_short!("transfer");
        if !is_transfer
            && call.fn_name != symbol_short!("approve")
            && call.fn_name != symbol_short!("burn")
        {
            return None;
        }
        let from = Address::try_from_val(env, &call.args.get(0)?).ok()?;
        if from != *me {
            return None;
        }
        let co_signed = Some(Rule::Need(Need::LeadAndCoSigner));
        if !is_transfer || call.args.len() != 3 {
            return co_signed;
        }
        // Since protocol 23 a SEP-41 `to` may be a muxed address. The
        // allow-list holds plain addresses, so compare the underlying one.
        let to = MuxedAddress::try_from_val(env, &call.args.get_unchecked(1)).map(|m| m.address());
        let amount = i128::try_from_val(env, &call.args.get_unchecked(2));
        match (to, amount) {
            (Ok(to), Ok(amount)) => Some(Rule::Transfer {
                asset: call.contract.clone(),
                to,
                amount,
            }),
            _ => co_signed,
        }
    }

    fn require(need: Need, signed: &Signed, config: &Config) -> Result<(), AccountError> {
        match need {
            Need::Lead if !signed.lead => Err(AccountError::LeadRequired),
            Need::LeadAndCoSigner if !signed.lead => Err(AccountError::LeadRequired),
            Need::LeadAndCoSigner if !signed.has(config.co_signer) => {
                Err(AccountError::CoSignerRequired)
            }
            Need::Recovery if signed.recovery_count < config.recovery_threshold => {
                Err(AccountError::RecoveryThresholdNotMet)
            }
            _ => Ok(()),
        }
    }

    /// A transfer the lead signed without the co-signer: the destination must
    /// be allow-listed and the asset's rolling total must stay within its
    /// limit, counting earlier transfers in this same auth (`spends`).
    fn check_allowance(
        env: &Env,
        policy: &Policy,
        now: u64,
        spends: &mut Map<Address, i128>,
        asset: Address,
        to: Address,
        amount: i128,
    ) -> Result<(), AccountError> {
        if amount < 0 || !policy.destinations.contains(&to) {
            return Err(AccountError::CoSignerRequired);
        }
        let limit = policy.daily_limits.get(asset.clone()).unwrap_or(0);
        let live = Self::live_spends(env, &asset, now);
        if live.len() >= MAX_WINDOW_SPENDS {
            return Err(AccountError::CoSignerRequired);
        }
        let earlier = spends.get(asset.clone()).unwrap_or(0);
        let total = Self::window_total(&live)
            .checked_add(earlier)
            .and_then(|t| t.checked_add(amount))
            .ok_or(AccountError::CoSignerRequired)?;
        if total > limit {
            return Err(AccountError::CoSignerRequired);
        }
        spends.set(asset, earlier + amount);
        Ok(())
    }

    /// Structural checks on the approvals, before any signature is verified:
    /// each role at most once, each role exists, no expired signer, and each
    /// proof is the right kind for its signer's key.
    fn who_signed(
        env: &Env,
        config: &Config,
        approvals: &Vec<Approval>,
    ) -> Result<Signed, AccountError> {
        if approvals.len() > 1 + config.recovery.len() {
            return Err(AccountError::TooManyApprovals);
        }
        let mut signed = Signed {
            lead: false,
            recovery: 0,
            recovery_count: 0,
        };
        for approval in approvals.iter() {
            let signer = match approval.role {
                Role::Lead => {
                    if signed.lead {
                        return Err(AccountError::DuplicateApproval);
                    }
                    signed.lead = true;
                    config.lead.clone()
                }
                Role::Recovery(index) => {
                    let signer = config
                        .recovery
                        .get(index)
                        .ok_or(AccountError::UnknownSigner)?;
                    if signed.has(index) {
                        return Err(AccountError::DuplicateApproval);
                    }
                    signed.recovery |= 1 << index;
                    signed.recovery_count += 1;
                    signer
                }
            };
            if Self::expired(env, &signer) {
                return Err(AccountError::SignerExpired);
            }
            match (&signer.key, &approval.proof) {
                (SignerKey::Secp256r1(_), Proof::WebAuthn(_))
                | (SignerKey::Ed25519(_), Proof::Ed25519(_)) => {}
                _ => return Err(AccountError::ProofKeyMismatch),
            }
        }
        Ok(signed)
    }

    /// Only called after `who_signed` accepted the role.
    fn signer_for(config: &Config, role: Role) -> Signer {
        match role {
            Role::Lead => config.lead.clone(),
            Role::Recovery(index) => config.recovery.get_unchecked(index),
        }
    }

    fn expired(env: &Env, signer: &Signer) -> bool {
        signer
            .expires_at_ledger
            .is_some_and(|last| env.ledger().sequence() > last)
    }

    fn validate_signer(env: &Env, signer: &Signer) -> Result<(), AccountError> {
        if let SignerKey::Secp256r1(key) = &signer.key {
            if key.get(0) != Some(0x04) {
                return Err(AccountError::InvalidSignerKey);
            }
        }
        if Self::expired(env, signer) {
            return Err(AccountError::SignerExpired);
        }
        Ok(())
    }

    fn validate_config(env: &Env, config: &Config) -> Result<(), AccountError> {
        let count = config.recovery.len();
        if count == 0 || count > MAX_RECOVERY_SIGNERS {
            return Err(AccountError::InvalidRecoverySet);
        }
        if config.recovery_threshold == 0 || config.recovery_threshold > count {
            return Err(AccountError::InvalidThreshold);
        }
        if config.co_signer >= count {
            return Err(AccountError::InvalidCoSigner);
        }
        if config.recovery_delay_secs == 0 {
            return Err(AccountError::InvalidRecoveryDelay);
        }
        Self::validate_signer(env, &config.lead)?;
        let mut keys: Vec<SignerKey> = Vec::new(env);
        keys.push_back(config.lead.key.clone());
        for signer in config.recovery.iter() {
            Self::validate_signer(env, &signer)?;
            if keys.contains(&signer.key) {
                return Err(AccountError::DuplicateSigner);
            }
            keys.push_back(signer.key);
        }
        Ok(())
    }

    fn validate_policy(policy: &Policy) -> Result<(), AccountError> {
        if policy.lead_functions.len() > MAX_LEAD_FUNCTIONS
            || policy.destinations.len() > MAX_DESTINATIONS
            || policy.daily_limits.len() > MAX_LIMITED_ASSETS
            || policy.daily_limits.values().iter().any(|limit| limit < 0)
        {
            return Err(AccountError::InvalidPolicy);
        }
        Ok(())
    }

    fn pending(env: &Env) -> Result<PendingRecovery, AccountError> {
        env.storage()
            .instance()
            .get(&DataKey::Pending)
            .ok_or(AccountError::NoPendingRecovery)
    }

    /// The lead's spends of `asset` that are still inside the window. A spend
    /// at time `t` counts while `now < t + SPEND_WINDOW_SECS`.
    fn live_spends(env: &Env, asset: &Address, now: u64) -> Vec<Spend> {
        let all: Vec<Spend> = env
            .storage()
            .instance()
            .get(&DataKey::Spends(asset.clone()))
            .unwrap_or_else(|| Vec::new(env));
        let mut live = Vec::new(env);
        for spend in all.iter() {
            if now < spend.at.saturating_add(SPEND_WINDOW_SECS) {
                live.push_back(spend);
            }
        }
        live
    }

    fn window_total(spends: &Vec<Spend>) -> i128 {
        spends.iter().map(|s| s.amount).sum()
    }

    /// Keep the instance (config, policy, pending recovery, spends) alive,
    /// the same half-then-max policy the escrow and registry use.
    fn bump(env: &Env) {
        let max_ttl = env.storage().max_ttl();
        env.storage().instance().extend_ttl(max_ttl / 2, max_ttl);
    }
}
