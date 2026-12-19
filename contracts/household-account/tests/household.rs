//! #463 — shared-handset support: per-member sub-keys with per-member limits.
//!
//! Three members share one phone, so the cooperative commits one household
//! account as the wallet in all three allocation leaves of a real Rung 2
//! commitment. Every authorization below is a real signed entry handed to
//! `env.set_auths`: nothing about the household's own `__check_auth` is
//! mocked. (The escrow's own setup — initialize through settle — runs under
//! `mock_all_auths` first, as every escrow suite does.)
//!
//! Covered:
//!
//! - each member claims their own share and only their own balance moves;
//! - cross-member claims are refused, through the account and directly at the
//!   escrow, and the victim's share stays claimable by its owner;
//! - a member key cannot move money out except through `withdraw`, and only
//!   up to its own balance;
//! - key add / replace / remove need the cooperative and a member, and a
//!   replaced or removed key stops working;
//! - replayed entries, unknown members, wrong keys and an escrow that
//!   misreports what it paid are refused.

use ed25519_dalek::{Signer, SigningKey};
use harvestlock_escrow::testutils::{
    allocation_tree, world_in_with_terms, MemberLeaf, Terms, World,
};
use harvestlock_escrow::{AllocationMember, PayoutRung};
use harvestlock_household_account::{
    Error, HouseholdAccount, HouseholdAccountClient, MemberKey, MemberSignature, MAX_MEMBERS,
};
use soroban_sdk::auth::{Context, ContractContext, CustomAccountInterface};
use soroban_sdk::crypto::Hash;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, MockAuthInvoke};
use soroban_sdk::xdr::{
    HashIdPreimage, HashIdPreimageSorobanAuthorization, Limits, ScVal, SorobanAddressCredentials,
    SorobanAuthorizationEntry, SorobanAuthorizedInvocation, SorobanCredentials, WriteXdr,
};
use soroban_sdk::{
    contract, contracterror, contractimpl, vec, Address, Bytes, BytesN, Env, IntoVal, Symbol,
    TryFromVal, Val, Vec,
};

/// Equal thirds of the allocation.
const SHARE: u32 = 3_333;

// ---------- the cooperative's own account (test-only) ----------

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum CoopError {
    NotInitialized = 1,
}

/// A one-key ed25519 account standing in for the cooperative's wallet, so its
/// co-signature is a real signature too.
#[contract]
pub struct CoopAccount;

#[contractimpl]
impl CoopAccount {
    pub fn __constructor(env: Env, public_key: BytesN<32>) {
        env.storage()
            .instance()
            .set(&Symbol::new(&env, "key"), &public_key);
    }
}

#[contractimpl]
impl CustomAccountInterface for CoopAccount {
    type Signature = BytesN<64>;
    type Error = CoopError;

    fn __check_auth(
        env: Env,
        signature_payload: Hash<32>,
        signature: BytesN<64>,
        _auth_contexts: Vec<Context>,
    ) -> Result<(), CoopError> {
        let key: BytesN<32> = env
            .storage()
            .instance()
            .get(&Symbol::new(&env, "key"))
            .ok_or(CoopError::NotInitialized)?;
        env.crypto().ed25519_verify(
            &key,
            &BytesN::<32>::from(signature_payload).into(),
            &signature,
        );
        Ok(())
    }
}

// ---------- an escrow that misreports what it paid (test-only) ----------

#[contract]
pub struct LyingEscrow;

#[contractimpl]
impl LyingEscrow {
    pub fn claim_share(
        _env: Env,
        _member_hash: BytesN<32>,
        _share_bps: u32,
        wallet: Address,
        _proof: Vec<BytesN<32>>,
    ) -> i128 {
        wallet.require_auth();
        // Claims to have paid, transfers nothing.
        100
    }
}

// ---------- wallet-side signing ----------

/// No `test_snapshots/*.json` on drop.
fn quiet_env() -> Env {
    Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    })
}

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn public(env: &Env, k: &SigningKey) -> BytesN<32> {
    BytesN::from_array(env, &k.verifying_key().to_bytes())
}

/// The payload the host hands `__check_auth`: SHA-256 of the XDR
/// `HashIdPreimage::SorobanAuthorization` (network id, nonce, expiration
/// ledger, the whole invocation tree) — exactly what a wallet signs.
fn entry(
    env: &Env,
    account: &Address,
    invoke: &MockAuthInvoke,
    nonce: i64,
    sign: impl FnOnce(&[u8; 32]) -> Val,
) -> SorobanAuthorizationEntry {
    let invocation = SorobanAuthorizedInvocation::from(invoke);
    let expiration = env.ledger().sequence() + 100;
    let preimage = HashIdPreimage::SorobanAuthorization(HashIdPreimageSorobanAuthorization {
        network_id: soroban_sdk::xdr::Hash(env.ledger().network_id().to_array()),
        nonce,
        signature_expiration_ledger: expiration,
        invocation: invocation.clone(),
    });
    let xdr = preimage.to_xdr(Limits::none()).expect("preimage encodes");
    let payload = env
        .crypto()
        .sha256(&Bytes::from_slice(env, &xdr))
        .to_array();
    let signature = ScVal::try_from_val(env, &sign(&payload)).expect("signature converts");
    SorobanAuthorizationEntry {
        credentials: SorobanCredentials::Address(SorobanAddressCredentials {
            address: account.into(),
            nonce,
            signature_expiration_ledger: expiration,
            signature,
        }),
        root_invocation: invocation,
    }
}

fn member_sig(env: &Env, member: &BytesN<32>, k: &SigningKey, payload: &[u8; 32]) -> Val {
    MemberSignature {
        member_hash: member.clone(),
        signature: BytesN::from_array(env, &k.sign(payload).to_bytes()),
    }
    .into_val(env)
}

// ---------- the scene ----------

struct Scene {
    w: World,
    household: HouseholdAccountClient<'static>,
    coop: Address,
    coop_key: SigningKey,
    /// `(member_hash, key)` for members 1, 2, 3.
    members: std::vec::Vec<(BytesN<32>, SigningKey)>,
    leaves: std::vec::Vec<MemberLeaf>,
    proofs: std::vec::Vec<Vec<BytesN<32>>>,
    nonce: std::cell::Cell<i64>,
}

impl Scene {
    /// A settled Rung 2 commitment whose three members all name the household
    /// as their wallet.
    fn settled() -> Self {
        let env = quiet_env();
        env.mock_all_auths();
        let w = world_in_with_terms(
            &env,
            Address::generate(&env),
            Address::generate(&env),
            Address::generate(&env),
            Terms::new().payout(PayoutRung::MemberClaims, 0, 0),
        );
        let env = &w.env;
        let coop_key = key(90);
        let coop = env.register(CoopAccount, (public(env, &coop_key),));
        let members: std::vec::Vec<(BytesN<32>, SigningKey)> =
            (1..=3).map(|n| (hash(env, n), key(n))).collect();
        let mut keys = Vec::new(env);
        for (h, k) in &members {
            keys.push_back(MemberKey {
                member_hash: h.clone(),
                public_key: public(env, k),
            });
        }
        let household_id = env.register(
            HouseholdAccount,
            (coop.clone(), w.token.address.clone(), keys),
        );
        let household = HouseholdAccountClient::new(env, &household_id);

        let leaves: std::vec::Vec<MemberLeaf> = members
            .iter()
            .map(|(h, _)| MemberLeaf {
                member_hash: h.clone(),
                share_bps: SHARE,
                wallet: household_id.clone(),
            })
            .collect();
        let mut allocation = Vec::new(env);
        for l in &leaves {
            allocation.push_back(AllocationMember {
                member_hash: l.member_hash.clone(),
                share_bps: l.share_bps,
            });
        }
        w.contract.set_allocation(&allocation);
        let (root, proofs) = allocation_tree(env, &leaves);
        w.contract.set_allocation_root(&root);
        w.drive_to_delivered();
        w.contract.settle();

        Self {
            w,
            household,
            coop,
            coop_key,
            members,
            leaves,
            proofs,
            nonce: std::cell::Cell::new(0),
        }
    }

    fn env(&self) -> &Env {
        &self.w.env
    }

    fn next_nonce(&self) -> i64 {
        let n = self.nonce.get() + 1;
        self.nonce.set(n);
        n
    }

    /// A household entry for `household.<fn_name>(args)` signed by member
    /// `signer` (1-based) with `signing_key`.
    fn household_entry(
        &self,
        fn_name: &str,
        args: Vec<Val>,
        signer: usize,
        signing_key: &SigningKey,
    ) -> SorobanAuthorizationEntry {
        let env = self.env();
        let member = self.members[signer - 1].0.clone();
        let invoke = MockAuthInvoke {
            contract: &self.household.address,
            fn_name,
            args,
            sub_invokes: &[],
        };
        entry(
            env,
            &self.household.address,
            &invoke,
            self.next_nonce(),
            |p| member_sig(env, &member, signing_key, p),
        )
    }

    fn coop_entry(&self, fn_name: &str, args: Vec<Val>) -> SorobanAuthorizationEntry {
        let env = self.env();
        let invoke = MockAuthInvoke {
            contract: &self.household.address,
            fn_name,
            args,
            sub_invokes: &[],
        };
        entry(env, &self.coop, &invoke, self.next_nonce(), |p| {
            BytesN::<64>::from_array(env, &self.coop_key.sign(p).to_bytes()).into_val(env)
        })
    }

    fn claim_args(&self, member: usize) -> Vec<Val> {
        let i = member - 1;
        (
            self.leaves[i].member_hash.clone(),
            self.w.contract.address.clone(),
            SHARE,
            self.proofs[i].clone(),
        )
            .into_val(self.env())
    }

    /// Member `signer` signs `claim` for member `member`, and it is sent.
    fn claim_as(
        &self,
        signer: usize,
        member: usize,
    ) -> Result<Result<i128, soroban_sdk::Error>, Result<Error, soroban_sdk::InvokeError>> {
        let i = member - 1;
        let e = self.household_entry(
            "claim",
            self.claim_args(member),
            signer,
            &self.members[signer - 1].1,
        );
        self.env().set_auths(&[e]);
        self.household.try_claim(
            &self.leaves[i].member_hash,
            &self.w.contract.address,
            &SHARE,
            &self.proofs[i],
        )
    }

    fn claim(&self, member: usize) -> i128 {
        self.claim_as(member, member)
            .expect("the member's own claim is accepted")
            .expect("and returns the amount")
    }

    fn withdraw_as(
        &self,
        signer: usize,
        member: usize,
        to: &Address,
        amount: i128,
    ) -> Result<Result<i128, soroban_sdk::Error>, Result<Error, soroban_sdk::InvokeError>> {
        let h = self.members[member - 1].0.clone();
        let args = (h.clone(), to.clone(), amount).into_val(self.env());
        let e = self.household_entry("withdraw", args, signer, &self.members[signer - 1].1);
        self.env().set_auths(&[e]);
        self.household.try_withdraw(&h, to, &amount)
    }

    /// Calls `__check_auth` directly with member `signer`'s valid signature
    /// over an arbitrary payload, to read the exact refusal reason.
    fn check_auth(&self, signer: usize, contexts: Vec<Context>) -> Result<(), Error> {
        let env = self.env();
        let payload = BytesN::from_array(env, &[7; 32]);
        let (h, k) = &self.members[signer - 1];
        let sig = member_sig(env, h, k, &payload.to_array());
        match env.try_invoke_contract_check_auth::<Error>(
            &self.household.address,
            &payload,
            sig,
            &contexts,
        ) {
            Ok(()) => Ok(()),
            Err(Ok(e)) => Err(e),
            Err(Err(e)) => panic!("expected a contract error, got {e:?}"),
        }
    }

    fn context(&self, contract: &Address, fn_name: &str, args: Vec<Val>) -> Context {
        Context::Contract(ContractContext {
            contract: contract.clone(),
            fn_name: Symbol::new(self.env(), fn_name),
            args,
        })
    }
}

// ===========================================================================
// Claims: each member gets their own share, and only their own
// ===========================================================================

#[test]
fn each_member_claims_their_own_share_into_their_own_balance() {
    let s = Scene::settled();
    let held_before = s.w.token.balance(&s.household.address);
    let mut total = 0;
    for m in 1..=3 {
        let paid = s.claim(m);
        assert!(paid > 0);
        assert_eq!(s.household.balance(&s.members[m - 1].0), paid);
        assert!(s.w.contract.has_claimed(&s.members[m - 1].0));
        total += paid;
    }
    // Every token that arrived is accounted to exactly one member.
    assert_eq!(s.w.token.balance(&s.household.address) - held_before, total);
    // Equal shares, equal balances.
    let b1 = s.household.balance(&s.members[0].0);
    assert_eq!(s.household.balance(&s.members[1].0), b1);
    assert_eq!(s.household.balance(&s.members[2].0), b1);
}

#[test]
fn a_member_key_cannot_claim_another_members_share() {
    let s = Scene::settled();
    // Member 1 signs a claim for member 2's leaf.
    assert!(s.claim_as(1, 2).is_err());
    assert!(!s.w.contract.has_claimed(&s.members[1].0));
    assert_eq!(s.household.balance(&s.members[0].0), 0);
    assert_eq!(s.household.balance(&s.members[1].0), 0);
    // The reason is the member check, not a bad signature.
    let ctx = s.context(&s.household.address, "claim", s.claim_args(2));
    assert_eq!(s.check_auth(1, vec![s.env(), ctx]), Err(Error::WrongMember));
    // Member 2's share is still theirs to claim.
    let paid = s.claim(2);
    assert_eq!(s.household.balance(&s.members[1].0), paid);
}

#[test]
fn a_member_key_cannot_sign_the_escrow_claim_directly() {
    let s = Scene::settled();
    let env = s.env();
    // Member 1 tries the escrow itself, naming the household as wallet for
    // member 2's leaf: the escrow asks the household, which refuses.
    let leaf = &s.leaves[1];
    let args: Vec<Val> = (
        leaf.member_hash.clone(),
        SHARE,
        s.household.address.clone(),
        s.proofs[1].clone(),
    )
        .into_val(env);
    let invoke = MockAuthInvoke {
        contract: &s.w.contract.address,
        fn_name: "claim_share",
        args: args.clone(),
        sub_invokes: &[],
    };
    let (h, k) = &s.members[0];
    let e = entry(env, &s.household.address, &invoke, s.next_nonce(), |p| {
        member_sig(env, h, k, p)
    });
    env.set_auths(&[e]);
    assert!(s
        .w
        .contract
        .try_claim_share(
            &leaf.member_hash,
            &SHARE,
            &s.household.address,
            &s.proofs[1]
        )
        .is_err());
    assert!(!s.w.contract.has_claimed(&leaf.member_hash));

    let ctx = s.context(&s.w.contract.address, "claim_share", args);
    assert_eq!(
        s.check_auth(1, vec![env, ctx]),
        Err(Error::UnsupportedContext)
    );
    // The same refusal covers `bind_member_wallet`, so the household can
    // never become a Rung 3 push wallet that bypasses the ledger.
    let bind = s.context(
        &s.w.contract.address,
        "bind_member_wallet",
        (h.clone(), s.household.address.clone()).into_val(env),
    );
    assert_eq!(
        s.check_auth(1, vec![env, bind]),
        Err(Error::UnsupportedContext)
    );
}

#[test]
fn an_escrow_that_misreports_its_payment_is_refused() {
    let s = Scene::settled();
    let env = s.env();
    let liar = env.register(LyingEscrow, ());
    let h = s.members[0].0.clone();
    let proof: Vec<BytesN<32>> = Vec::new(env);
    let args = (h.clone(), liar.clone(), SHARE, proof.clone()).into_val(env);
    let e = s.household_entry("claim", args, 1, &s.members[0].1);
    env.set_auths(&[e]);
    assert_eq!(
        s.household.try_claim(&h, &liar, &SHARE, &proof),
        Err(Ok(Error::ClaimAmountMismatch))
    );
    assert_eq!(s.household.balance(&h), 0);
}

// ===========================================================================
// Withdrawals: own balance only
// ===========================================================================

#[test]
fn a_member_withdraws_up_to_their_own_balance_and_no_more() {
    let s = Scene::settled();
    let env = s.env();
    let paid1 = s.claim(1);
    let paid2 = s.claim(2);
    let farmer = Address::generate(env);

    assert_eq!(
        s.withdraw_as(1, 1, &farmer, paid1 + 1),
        Err(Ok(Error::InsufficientBalance))
    );
    assert_eq!(
        s.withdraw_as(1, 1, &farmer, 0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(s.withdraw_as(1, 1, &farmer, 1_000), Ok(Ok(paid1 - 1_000)));
    assert_eq!(s.w.token.balance(&farmer), 1_000);
    assert_eq!(s.household.balance(&s.members[0].0), paid1 - 1_000);

    // Member 1 cannot spend member 2's balance.
    assert!(s.withdraw_as(1, 2, &farmer, 1).is_err());
    assert_eq!(s.household.balance(&s.members[1].0), paid2);
    let args = (s.members[1].0.clone(), farmer.clone(), 1_i128).into_val(env);
    let ctx = s.context(&s.household.address, "withdraw", args);
    assert_eq!(s.check_auth(1, vec![env, ctx]), Err(Error::WrongMember));
}

#[test]
fn a_member_key_cannot_move_tokens_out_directly() {
    let s = Scene::settled();
    let env = s.env();
    s.claim(1);
    s.claim(2);
    let thief = Address::generate(env);
    let held = s.w.token.balance(&s.household.address);
    let args: Vec<Val> = (s.household.address.clone(), thief.clone(), held).into_val(env);
    let invoke = MockAuthInvoke {
        contract: &s.w.token.address,
        fn_name: "transfer",
        args: args.clone(),
        sub_invokes: &[],
    };
    let (h, k) = &s.members[0];
    let e = entry(env, &s.household.address, &invoke, s.next_nonce(), |p| {
        member_sig(env, h, k, p)
    });
    env.set_auths(&[e]);
    assert!(s
        .w
        .token
        .try_transfer(&s.household.address, &thief, &held)
        .is_err());
    assert_eq!(s.w.token.balance(&s.household.address), held);
    let ctx = s.context(&s.w.token.address, "transfer", args);
    assert_eq!(
        s.check_auth(1, vec![env, ctx]),
        Err(Error::UnsupportedContext)
    );
}

// ===========================================================================
// Signatures: unknown members, wrong keys, replays, odd contexts
// ===========================================================================

#[test]
fn unknown_members_wrong_keys_and_replays_are_refused() {
    let s = Scene::settled();
    let env = s.env();

    // A stranger's key under member 1's hash.
    let e = s.household_entry("claim", s.claim_args(1), 1, &key(77));
    env.set_auths(&[e]);
    assert!(s
        .household
        .try_claim(
            &s.leaves[0].member_hash,
            &s.w.contract.address,
            &SHARE,
            &s.proofs[0]
        )
        .is_err());

    // A member hash the household does not know.
    let payload = BytesN::from_array(env, &[7; 32]);
    let ghost = member_sig(env, &hash(env, 9), &key(9), &payload.to_array());
    let ctx = s.context(&s.household.address, "claim", s.claim_args(1));
    assert_eq!(
        env.try_invoke_contract_check_auth::<Error>(
            &s.household.address,
            &payload,
            ghost,
            &vec![env, ctx],
        ),
        Err(Ok(Error::UnknownMember))
    );

    // A good entry works once; the same entry again is a replay. A repeat
    // `withdraw` would succeed on its merits (the balance covers it), so
    // only the spent nonce can be what refuses it.
    let paid = s.claim(1);
    let h1 = s.members[0].0.clone();
    let farmer = Address::generate(env);
    let args = (h1.clone(), farmer.clone(), 1_i128).into_val(env);
    let good = s.household_entry("withdraw", args, 1, &s.members[0].1);
    env.set_auths(std::slice::from_ref(&good));
    assert_eq!(s.household.try_withdraw(&h1, &farmer, &1), Ok(Ok(paid - 1)));
    env.set_auths(&[good]);
    assert!(s.household.try_withdraw(&h1, &farmer, &1).is_err());
    assert_eq!(s.household.balance(&h1), paid - 1);
    assert_eq!(s.w.token.balance(&farmer), 1);
}

#[test]
fn contexts_outside_the_household_list_are_refused() {
    let s = Scene::settled();
    let env = s.env();
    let me = s.household.address.clone();
    // Nothing to authorize.
    assert_eq!(
        s.check_auth(1, Vec::new(env)),
        Err(Error::UnsupportedContext)
    );
    // Another function on the household itself.
    let other = s.context(&me, "balance", (s.members[0].0.clone(),).into_val(env));
    assert_eq!(
        s.check_auth(1, vec![env, other]),
        Err(Error::UnsupportedContext)
    );
    // `claim` with no arguments, and with a first argument that is no hash.
    let empty = s.context(&me, "claim", Vec::new(env));
    assert_eq!(
        s.check_auth(1, vec![env, empty]),
        Err(Error::UnsupportedContext)
    );
    let not_hash = s.context(&me, "claim", (5_u32,).into_val(env));
    assert_eq!(
        s.check_auth(1, vec![env, not_hash]),
        Err(Error::UnsupportedContext)
    );
    // Deploying a contract.
    let deploy = Context::CreateContractHostFn(soroban_sdk::auth::CreateContractHostFnContext {
        executable: soroban_sdk::auth::ContractExecutable::Wasm(BytesN::from_array(env, &[0; 32])),
        salt: BytesN::from_array(env, &[0; 32]),
    });
    assert_eq!(
        s.check_auth(1, vec![env, deploy]),
        Err(Error::UnsupportedContext)
    );
    // Every context in the tree is checked, not only the first.
    let own = s.context(&me, "claim", s.claim_args(1));
    let theirs = s.context(&me, "claim", s.claim_args(3));
    assert_eq!(s.check_auth(1, vec![env, own.clone()]), Ok(()));
    assert_eq!(
        s.check_auth(1, vec![env, own, theirs]),
        Err(Error::WrongMember)
    );
}

// ===========================================================================
// Key management: cooperative co-sign
// ===========================================================================

#[test]
fn replacing_a_key_needs_the_cooperative_and_a_member() {
    let s = Scene::settled();
    let env = s.env();
    let h1 = s.members[0].0.clone();
    let new_key = key(41);
    let args: Vec<Val> = (h1.clone(), public(env, &new_key)).into_val(env);

    // A member alone: refused.
    let by_member = s.household_entry("set_member_key", args.clone(), 2, &s.members[1].1);
    env.set_auths(&[by_member]);
    assert!(s
        .household
        .try_set_member_key(&h1, &public(env, &new_key))
        .is_err());
    // The cooperative alone: refused.
    env.set_auths(&[s.coop_entry("set_member_key", args.clone())]);
    assert!(s
        .household
        .try_set_member_key(&h1, &public(env, &new_key))
        .is_err());
    assert_eq!(
        s.household.member_key(&h1),
        Some(public(env, &s.members[0].1))
    );

    // Both: accepted. Member 2 co-signs for member 1, who lost their PIN.
    env.set_auths(&[
        s.coop_entry("set_member_key", args.clone()),
        s.household_entry("set_member_key", args, 2, &s.members[1].1),
    ]);
    s.household.set_member_key(&h1, &public(env, &new_key));
    assert_eq!(s.household.member_key(&h1), Some(public(env, &new_key)));

    // The old key no longer claims; the new one does.
    assert!(s.claim_as(1, 1).is_err());
    let e = s.household_entry("claim", s.claim_args(1), 1, &new_key);
    env.set_auths(&[e]);
    let paid = s
        .household
        .claim(&h1, &s.w.contract.address, &SHARE, &s.proofs[0]);
    assert_eq!(s.household.balance(&h1), paid);
}

#[test]
fn adding_and_removing_members() {
    let s = Scene::settled();
    let env = s.env();
    assert_eq!(s.household.cooperative(), s.coop);
    assert_eq!(s.household.token(), s.w.token.address);
    assert_eq!(s.household.members().len(), 3);

    // Add members up to the cap; one more is refused.
    for n in 4..=(MAX_MEMBERS as u8) {
        let args: Vec<Val> = (hash(env, n), public(env, &key(n))).into_val(env);
        env.set_auths(&[
            s.coop_entry("set_member_key", args.clone()),
            s.household_entry("set_member_key", args, 1, &s.members[0].1),
        ]);
        s.household
            .set_member_key(&hash(env, n), &public(env, &key(n)));
    }
    assert_eq!(s.household.members().len(), MAX_MEMBERS);
    let extra = MAX_MEMBERS as u8 + 1;
    let args: Vec<Val> = (hash(env, extra), public(env, &key(extra))).into_val(env);
    env.set_auths(&[
        s.coop_entry("set_member_key", args.clone()),
        s.household_entry("set_member_key", args, 1, &s.members[0].1),
    ]);
    assert_eq!(
        s.household
            .try_set_member_key(&hash(env, extra), &public(env, &key(extra))),
        Err(Ok(Error::TooManyMembers))
    );

    // Removal: refused while the member holds a balance.
    s.claim(3);
    let h3 = s.members[2].0.clone();
    let remove = |h: &BytesN<32>| {
        let args: Vec<Val> = (h.clone(),).into_val(env);
        env.set_auths(&[
            s.coop_entry("remove_member", args.clone()),
            s.household_entry("remove_member", args, 1, &s.members[0].1),
        ]);
        s.household.try_remove_member(h)
    };
    assert_eq!(remove(&h3), Err(Ok(Error::MemberHasBalance)));
    assert_eq!(remove(&hash(env, 99)), Err(Ok(Error::UnknownMember)));

    // Once member 3 has withdrawn everything, they can be removed, and
    // their key stops working.
    let all = s.household.balance(&h3);
    let farmer = Address::generate(env);
    assert_eq!(s.withdraw_as(3, 3, &farmer, all), Ok(Ok(0)));
    assert_eq!(remove(&h3), Ok(Ok(())));
    assert_eq!(s.household.member_key(&h3), None);
    assert!(!s.household.members().contains(&h3));
    assert!(s.withdraw_as(3, 3, &farmer, 1).is_err());
}

#[test]
fn the_last_member_cannot_be_removed() {
    let env = quiet_env();
    env.mock_all_auths();
    let coop = Address::generate(&env);
    let token = Address::generate(&env);
    let only = hash(&env, 1);
    let id = env.register(
        HouseholdAccount,
        (
            coop,
            token,
            vec![
                &env,
                MemberKey {
                    member_hash: only.clone(),
                    public_key: public(&env, &key(1)),
                },
            ],
        ),
    );
    let household = HouseholdAccountClient::new(&env, &id);
    assert_eq!(
        household.try_remove_member(&only),
        Err(Ok(Error::LastMember))
    );
}

// ===========================================================================
// Constructor
// ===========================================================================

fn register_with(env: &Env, members: Vec<MemberKey>) {
    env.register(
        HouseholdAccount,
        (Address::generate(env), Address::generate(env), members),
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #6)")]
fn the_constructor_needs_a_member() {
    let env = quiet_env();
    register_with(&env, Vec::new(&env));
}

#[test]
#[should_panic(expected = "Error(Contract, #5)")]
fn the_constructor_caps_the_members() {
    let env = quiet_env();
    let mut members = Vec::new(&env);
    for n in 0..=(MAX_MEMBERS as u8) {
        members.push_back(MemberKey {
            member_hash: hash(&env, n),
            public_key: public(&env, &key(n + 1)),
        });
    }
    register_with(&env, members);
}

#[test]
#[should_panic(expected = "Error(Contract, #11)")]
fn the_constructor_refuses_a_repeated_member() {
    let env = quiet_env();
    let m = MemberKey {
        member_hash: hash(&env, 1),
        public_key: public(&env, &key(1)),
    };
    register_with(&env, vec![&env, m.clone(), m]);
}
