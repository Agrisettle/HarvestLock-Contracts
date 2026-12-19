//! Wallet-side harness shared by the #464–#466 suites: a software passkey
//! that builds WebAuthn assertions the way a phone does, an ed25519
//! institutional signer, signed authorization entries, and one deployed
//! cooperative account with the cast from the decision record (lead,
//! co-signer, warehouse operator, officer).
//!
//! Kept apart from any other helpers in this crate's `tests/` so the suites
//! that use it can be read on their own.

#![allow(dead_code)]

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ed25519_dalek::{Signer as _, SigningKey as Ed25519SigningKey};
use harvestlock_coop_account::{
    AccountError, Approval, Config, CoopAccount, CoopAccountClient, Policy, Proof, Role, Signer,
    SignerKey, WebAuthnAssertion,
};
use p256::ecdsa::signature::hazmat::PrehashSigner;
use p256::ecdsa::{Signature as P256Signature, SigningKey as P256SigningKey};
use sha2::{Digest, Sha256};
use soroban_sdk::auth::Context;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, MockAuthInvoke};
use soroban_sdk::xdr::{
    HashIdPreimage, HashIdPreimageSorobanAuthorization, Limits, ScVal, SorobanAddressCredentials,
    SorobanAuthorizationEntry, SorobanAuthorizedInvocation, SorobanCredentials, WriteXdr,
};
use soroban_sdk::{
    contract, contractimpl, vec, Address, Bytes, BytesN, Env, IntoVal, Map, Symbol, TryFromVal,
    Val, Vec,
};

/// The relying party every test account is registered for.
pub const RP_ID: &str = "coop.harvestlock.example";
/// Three days: well inside the escrow's seven-day claim windows.
pub const RECOVERY_DELAY: u64 = 3 * 24 * 60 * 60;
pub const DAY: u64 = 24 * 60 * 60;
/// What the lead may send alone per rolling 24 h, in the test token.
pub const LEAD_LIMIT: i128 = 50_000;
/// User Present, User Verified.
pub const FLAG_UP: u8 = 0x01;
pub const FLAG_UV: u8 = 0x04;

/// A test env that does not write `test_snapshots/*.json` on drop.
pub fn quiet_env() -> Env {
    Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    })
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data)[..].try_into().expect("32-byte digest")
}

pub fn rp_id_hash(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &sha256(RP_ID.as_bytes()))
}

// ---------------------------------------------------------------------------
// Signers
// ---------------------------------------------------------------------------

/// What to put in an assertion, so the threat tests can get each part wrong.
#[derive(Clone)]
pub struct Assertion {
    pub rp_id: &'static str,
    pub flags: u8,
    pub kind: &'static str,
    /// `Some` puts a different challenge in `clientDataJSON`.
    pub challenge_override: Option<[u8; 32]>,
    /// Hides the real challenge, JSON-escaped, inside another field's value.
    pub smuggle_real_challenge: bool,
}

impl Default for Assertion {
    fn default() -> Self {
        Self {
            rp_id: RP_ID,
            flags: FLAG_UP | FLAG_UV,
            kind: "webauthn.get",
            challenge_override: None,
            smuggle_real_challenge: false,
        }
    }
}

/// Anything that can prove one approval over a payload.
pub trait Signs {
    fn key(&self, env: &Env) -> SignerKey;
    fn proof(&self, env: &Env, payload: &[u8; 32], a: &Assertion) -> Proof;

    fn signer(&self, env: &Env) -> Signer {
        Signer {
            key: self.key(env),
            expires_at_ledger: None,
        }
    }
}

/// A P-256 passkey as an authenticator holds it.
pub struct Passkey {
    key: P256SigningKey,
}

impl Passkey {
    pub fn new(seed: u8) -> Self {
        let mut bytes = [0u8; 32];
        bytes[0] = 0x11;
        bytes[31] = seed;
        Self {
            key: P256SigningKey::from_slice(&bytes).expect("a valid P-256 scalar"),
        }
    }

    pub fn public_key(&self, env: &Env) -> BytesN<65> {
        let point = self.key.verifying_key().to_encoded_point(false);
        BytesN::from_array(env, point.as_bytes().try_into().expect("65-byte SEC1 key"))
    }

    /// A browser assertion over `payload`, as `navigator.credentials.get`
    /// returns it, with the signature already in raw low-`s` form.
    pub fn assert(&self, env: &Env, payload: &[u8; 32], a: &Assertion) -> WebAuthnAssertion {
        let mut auth_data = sha256(a.rp_id.as_bytes()).to_vec();
        auth_data.push(a.flags);
        auth_data.extend_from_slice(&[0, 0, 0, 1]);
        let challenge = URL_SAFE_NO_PAD.encode(a.challenge_override.unwrap_or(*payload));
        let mut client_data = std::format!(
            r#"{{"type":"{}","challenge":"{}","origin":"https://{}","crossOrigin":false"#,
            a.kind,
            challenge,
            RP_ID
        );
        if a.smuggle_real_challenge {
            let real = URL_SAFE_NO_PAD.encode(payload);
            client_data.push_str(&std::format!(r#","note":"\"challenge\":\"{real}\"""#));
        }
        client_data.push('}');
        let mut signed = auth_data.clone();
        signed.extend_from_slice(&sha256(client_data.as_bytes()));
        let sig: P256Signature = self.key.sign_prehash(&sha256(&signed)).expect("signs");
        let sig = sig.normalize_s().unwrap_or(sig);
        WebAuthnAssertion {
            authenticator_data: Bytes::from_slice(env, &auth_data),
            client_data_json: Bytes::from_slice(env, client_data.as_bytes()),
            signature: BytesN::from_array(env, &sig.to_bytes()[..].try_into().expect("r||s")),
        }
    }
}

impl Signs for Passkey {
    fn key(&self, env: &Env) -> SignerKey {
        SignerKey::Secp256r1(self.public_key(env))
    }

    fn proof(&self, env: &Env, payload: &[u8; 32], a: &Assertion) -> Proof {
        Proof::WebAuthn(self.assert(env, payload, a))
    }
}

/// An institutional signer holding an organisational ed25519 key.
pub struct InstitutionKey(pub Ed25519SigningKey);

impl InstitutionKey {
    pub fn new(seed: u8) -> Self {
        Self(Ed25519SigningKey::from_bytes(&[seed; 32]))
    }
}

impl Signs for InstitutionKey {
    fn key(&self, env: &Env) -> SignerKey {
        SignerKey::Ed25519(BytesN::from_array(env, &self.0.verifying_key().to_bytes()))
    }

    fn proof(&self, env: &Env, payload: &[u8; 32], _a: &Assertion) -> Proof {
        Proof::Ed25519(BytesN::from_array(env, &self.0.sign(payload).to_bytes()))
    }
}

// ---------------------------------------------------------------------------
// Authorization entries
// ---------------------------------------------------------------------------

/// The host payload: SHA-256 of the XDR `HashIdPreimage::SorobanAuthorization`.
pub fn payload_for(
    env: &Env,
    invocation: &SorobanAuthorizedInvocation,
    nonce: i64,
    expiration: u32,
) -> [u8; 32] {
    let preimage = HashIdPreimage::SorobanAuthorization(HashIdPreimageSorobanAuthorization {
        network_id: soroban_sdk::xdr::Hash(env.ledger().network_id().to_array()),
        nonce,
        signature_expiration_ledger: expiration,
        invocation: invocation.clone(),
    });
    sha256(&preimage.to_xdr(Limits::none()).expect("preimage encodes"))
}

/// One approval: a role, who proves it, and how.
pub struct By<'a> {
    pub role: Role,
    pub key: &'a dyn Signs,
    pub assertion: Assertion,
}

pub fn approvals(env: &Env, payload: &[u8; 32], by: &[By]) -> Vec<Approval> {
    let mut out = Vec::new(env);
    for b in by {
        out.push_back(Approval {
            role: b.role,
            proof: b.key.proof(env, payload, &b.assertion),
        });
    }
    out
}

pub fn entry(
    env: &Env,
    account: &Address,
    invoke: &MockAuthInvoke,
    nonce: i64,
    by: &[By],
) -> SorobanAuthorizationEntry {
    let invocation = SorobanAuthorizedInvocation::from(invoke);
    let expiration = env.ledger().sequence() + 100;
    let payload = payload_for(env, &invocation, nonce, expiration);
    let val: Val = approvals(env, &payload, by).into_val(env);
    SorobanAuthorizationEntry {
        credentials: SorobanCredentials::Address(SorobanAddressCredentials {
            address: account.into(),
            nonce,
            signature_expiration_ledger: expiration,
            signature: ScVal::try_from_val(env, &val).expect("signature converts"),
        }),
        root_invocation: invocation,
    }
}

// ---------------------------------------------------------------------------
// A contract that asks the cooperative for its auth
// ---------------------------------------------------------------------------

/// Stands in for the escrow's cooperative entry points. `claim_advance_1` is
/// on the recommended `lead_functions` list; `bind_member_wallet` is left off
/// it on purpose (`docs/coop-account.md` §4).
#[contract]
pub struct Target;

#[contractimpl]
impl Target {
    pub fn claim_advance_1(_env: Env, cooperative: Address) -> u32 {
        cooperative.require_auth();
        1
    }

    pub fn bind_member_wallet(_env: Env, cooperative: Address) -> u32 {
        cooperative.require_auth();
        2
    }
}

// ---------------------------------------------------------------------------
// The cooperative
// ---------------------------------------------------------------------------

/// Who signs, by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Lead,
    CoSigner,
    Warehouse,
    Officer,
}

/// The cast: lead passkey; recovery set of the co-signer (passkey, index 0,
/// also the co-signer), the warehouse operator and the officer. The warehouse
/// operator holds an organisational ed25519 key unless `all_passkeys`.
pub struct Coop {
    pub env: Env,
    pub account: Address,
    pub client: CoopAccountClient<'static>,
    pub lead: Passkey,
    pub cosigner: Passkey,
    pub warehouse_passkey: Passkey,
    pub warehouse_institution: InstitutionKey,
    pub officer: Passkey,
    pub all_passkeys: bool,
    /// The token the lead's daily limit is in, already minted to the account.
    pub token: soroban_sdk::token::Client<'static>,
    /// An allow-listed payee (for example the cooperative's off-ramp).
    pub payee: Address,
    pub target: Address,
    nonce: std::cell::Cell<i64>,
}

impl Coop {
    pub fn deploy(all_passkeys: bool) -> Self {
        let env = quiet_env();
        env.mock_all_auths();
        let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
        let token = soroban_sdk::token::Client::new(&env, &sac.address());
        let payee = Address::generate(&env);
        let target = env.register(Target, ());

        let lead = Passkey::new(1);
        let cosigner = Passkey::new(2);
        let warehouse_passkey = Passkey::new(3);
        let warehouse_institution = InstitutionKey::new(3);
        let officer = Passkey::new(4);
        let warehouse_signer = if all_passkeys {
            warehouse_passkey.signer(&env)
        } else {
            warehouse_institution.signer(&env)
        };
        let config = Config {
            lead: lead.signer(&env),
            recovery: vec![
                &env,
                cosigner.signer(&env),
                warehouse_signer,
                officer.signer(&env),
            ],
            recovery_threshold: 2,
            co_signer: 0,
            recovery_delay_secs: RECOVERY_DELAY,
            rp_id_hash: rp_id_hash(&env),
        };
        let mut limits = Map::new(&env);
        limits.set(sac.address(), LEAD_LIMIT);
        let policy = Policy {
            lead_functions: vec![&env, Symbol::new(&env, "claim_advance_1")],
            daily_limits: limits,
            destinations: vec![&env, payee.clone()],
        };
        let account = env.register(CoopAccount, (config, policy));
        soroban_sdk::token::StellarAssetClient::new(&env, &sac.address())
            .mint(&account, &10_000_000);
        // A balance entry for the payee up front, so no measured transfer
        // pays for creating one.
        soroban_sdk::token::StellarAssetClient::new(&env, &sac.address()).mint(&payee, &1);
        let client = CoopAccountClient::new(&env, &account);
        Self {
            env,
            account,
            client,
            lead,
            cosigner,
            warehouse_passkey,
            warehouse_institution,
            officer,
            all_passkeys,
            token,
            payee,
            target,
            nonce: std::cell::Cell::new(0),
        }
    }

    pub fn next_nonce(&self) -> i64 {
        let n = self.nonce.get() + 1;
        self.nonce.set(n);
        n
    }

    pub fn role(&self, who: Who) -> Role {
        match who {
            Who::Lead => Role::Lead,
            Who::CoSigner => Role::Recovery(0),
            Who::Warehouse => Role::Recovery(1),
            Who::Officer => Role::Recovery(2),
        }
    }

    pub fn key(&self, who: Who) -> &dyn Signs {
        match who {
            Who::Lead => &self.lead,
            Who::CoSigner => &self.cosigner,
            Who::Warehouse if self.all_passkeys => &self.warehouse_passkey,
            Who::Warehouse => &self.warehouse_institution,
            Who::Officer => &self.officer,
        }
    }

    /// Well-formed approvals from `who`.
    pub fn by(&self, who: &[Who]) -> std::vec::Vec<By<'_>> {
        who.iter()
            .map(|w| By {
                role: self.role(*w),
                key: self.key(*w),
                assertion: Assertion::default(),
            })
            .collect()
    }

    pub fn entry(&self, invoke: &MockAuthInvoke, by: &[By]) -> SorobanAuthorizationEntry {
        entry(&self.env, &self.account, invoke, self.next_nonce(), by)
    }

    pub fn days(&self, n: u64) {
        use soroban_sdk::testutils::Ledger as _;
        self.env.ledger().with_mut(|l| l.timestamp += n * DAY);
    }

    // ----- the account's own functions, signed and sent -----

    pub fn initiate(
        &self,
        new_lead: &dyn Signs,
        who: &[Who],
    ) -> Result<
        Result<u32, soroban_sdk::ConversionError>,
        Result<AccountError, soroban_sdk::InvokeError>,
    > {
        let signer = new_lead.signer(&self.env);
        let invoke = MockAuthInvoke {
            contract: &self.account,
            fn_name: "initiate_recovery",
            args: (signer.clone(),).into_val(&self.env),
            sub_invokes: &[],
        };
        self.env.set_auths(&[self.entry(&invoke, &self.by(who))]);
        self.client.try_initiate_recovery(&signer)
    }

    pub fn veto(
        &self,
        who: &[Who],
    ) -> Result<
        Result<(), soroban_sdk::ConversionError>,
        Result<AccountError, soroban_sdk::InvokeError>,
    > {
        self.own(who, "veto_recovery");
        self.client.try_veto_recovery()
    }

    pub fn cancel(
        &self,
        who: &[Who],
    ) -> Result<
        Result<(), soroban_sdk::ConversionError>,
        Result<AccountError, soroban_sdk::InvokeError>,
    > {
        self.own(who, "cancel_recovery");
        self.client.try_cancel_recovery()
    }

    fn own(&self, who: &[Who], fn_name: &str) {
        let invoke = MockAuthInvoke {
            contract: &self.account,
            fn_name,
            args: Vec::new(&self.env),
            sub_invokes: &[],
        };
        self.env.set_auths(&[self.entry(&invoke, &self.by(who))]);
    }

    /// `execute_recovery` needs no auth.
    pub fn execute(&self) -> Result<(), AccountError> {
        match self.client.try_execute_recovery() {
            Ok(_) => Ok(()),
            Err(Ok(e)) => Err(e),
            Err(Err(e)) => panic!("unexpected abort {e:?}"),
        }
    }

    pub fn lead_is(&self, key: &dyn Signs) -> bool {
        self.client.config().lead.key == key.key(&self.env)
    }

    // ----- ordinary use of the account -----

    /// `target.<fn_name>(account)`, authorized by `by`. True if it went through.
    pub fn call_as(&self, fn_name: &str, by: &[By]) -> bool {
        let invoke = MockAuthInvoke {
            contract: &self.target,
            fn_name,
            args: (self.account.clone(),).into_val(&self.env),
            sub_invokes: &[],
        };
        self.env.set_auths(&[self.entry(&invoke, by)]);
        let args: Vec<Val> = (self.account.clone(),).into_val(&self.env);
        self.env
            .try_invoke_contract::<u32, soroban_sdk::Error>(
                &self.target,
                &Symbol::new(&self.env, fn_name),
                args,
            )
            .is_ok()
    }

    /// A token transfer out of the account to `to`, authorized by `by`.
    pub fn send_as(&self, to: &Address, amount: i128, by: &[By]) -> bool {
        let invoke = MockAuthInvoke {
            contract: &self.token.address,
            fn_name: "transfer",
            args: (self.account.clone(), to.clone(), amount).into_val(&self.env),
            sub_invokes: &[],
        };
        self.env.set_auths(&[self.entry(&invoke, by)]);
        self.token.try_transfer(&self.account, to, &amount).is_ok()
    }

    /// `__check_auth` called directly over an arbitrary payload, to read the
    /// exact refusal. `Err(Err(_))` is a host abort (a P-256 or ed25519
    /// signature that does not verify has no contract error code).
    pub fn check(
        &self,
        payload: &[u8; 32],
        approvals: Vec<Approval>,
        contexts: Vec<Context>,
    ) -> Result<(), Result<AccountError, soroban_sdk::InvokeError>> {
        self.env.try_invoke_contract_check_auth::<AccountError>(
            &self.account,
            &BytesN::from_array(&self.env, payload),
            approvals.into_val(&self.env),
            &contexts,
        )
    }
}
