//! HarvestLock household account — several members on one shared handset (#463).
//!
//! PRD §16.1 ("Shared handsets"): one phone number cannot be one wallet
//! identity for three farmers. This contract is the on-chain half of the
//! per-member-PIN answer: one `C...` address for the household's phone, one
//! ed25519 sub-key per member (each kept on the device under that member's
//! own PIN), and a ledger inside the account that keeps each member's money
//! apart from everyone else's.
//!
//! ## How a member gets paid
//!
//! The cooperative commits the household address as the wallet in each of
//! those members' allocation leaves (Rung 2, `docs/transparency-ladder.md`).
//! A member then calls [`HouseholdAccount::claim`] with their own
//! `member_hash`. The account calls the escrow's `claim_share` itself — so the
//! escrow's `wallet.require_auth()` is met by the account being the direct
//! caller — and credits the member with exactly the amount its own token
//! balance went up by. [`HouseholdAccount::withdraw`] pays a member's balance
//! out to wherever that member chooses.
//!
//! ## What a member key can sign
//!
//! [`HouseholdAccount::__check_auth`] accepts one member signature and only
//! these invocations of **this** contract:
//!
//! | function | condition |
//! |---|---|
//! | `claim`, `withdraw` | the first argument is the signer's own `member_hash` |
//! | `set_member_key`, `remove_member` | always; the function itself also needs the cooperative |
//!
//! Everything else is refused, including any call on another contract. That
//! closes the two direct routes to another member's money: a member cannot
//! sign the escrow's `claim_share` for someone else's leaf (the context is not
//! this contract), and cannot sign a token `transfer` out of the account.
//! Because `bind_member_wallet` needs the wallet's signature too, the account
//! also can never be bound as a Rung 3 push wallet, so every share reaching it
//! comes through `claim` and is credited to the member it belongs to.
//!
//! ## Key management
//!
//! Adding, replacing or removing a member key needs two signatures: the
//! cooperative's (it vouches that `member_hash` is its member, as it does for
//! `bind_member_wallet`) and one current member's (the household agrees). A
//! member who lost their PIN is re-keyed the same way. The residual risks of
//! this choice are listed in `docs/coop-account.md` §13.

#![no_std]

use soroban_sdk::auth::{Context, CustomAccountInterface};
use soroban_sdk::crypto::Hash;
use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    symbol_short, token, Address, BytesN, Env, Symbol, TryFromVal, Vec,
};

/// Most members one household account holds. A shared handset is a
/// family's or a few neighbours' phone, not a cooperative; the cap keeps
/// `__check_auth`'s lookup and the member list small.
pub const MAX_MEMBERS: u32 = 8;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// The signature names a `member_hash` with no key in this account.
    UnknownMember = 1,
    /// A member key signed `claim` or `withdraw` for another member.
    WrongMember = 2,
    /// The signed invocation is not one a member key may authorize.
    UnsupportedContext = 3,
    /// `withdraw` asked for more than the member's balance.
    InsufficientBalance = 4,
    /// The constructor or `set_member_key` would exceed [`MAX_MEMBERS`].
    TooManyMembers = 5,
    /// The constructor got no members.
    NoMembers = 6,
    /// `remove_member` on the only remaining member key.
    LastMember = 7,
    /// `remove_member` on a member whose balance is not zero.
    MemberHasBalance = 8,
    /// The escrow reported a different amount than the account received.
    ClaimAmountMismatch = 9,
    /// A non-positive `withdraw` amount.
    InvalidAmount = 10,
    /// The constructor lists the same `member_hash` twice.
    DuplicateMember = 11,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Cooperative,
    Token,
    /// Every `member_hash` with a key, in the order added.
    Members,
    /// `member_hash` → the member's ed25519 public key.
    MemberKey(BytesN<32>),
    /// `member_hash` → that member's balance of [`DataKey::Token`].
    Balance(BytesN<32>),
}

/// One member's sub-key, as given to the constructor.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberKey {
    pub member_hash: BytesN<32>,
    pub public_key: BytesN<32>,
}

/// What a wallet attaches to an authorization entry for this account: which
/// member is signing, and their ed25519 signature over the host's
/// `signature_payload`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberSignature {
    pub member_hash: BytesN<32>,
    pub signature: BytesN<64>,
}

/// The escrow functions this account calls. Declared here rather than
/// importing the escrow crate, so the account's WASM does not carry it.
#[contractclient(name = "EscrowClient")]
pub trait EscrowInterface {
    fn claim_share(
        env: Env,
        member_hash: BytesN<32>,
        share_bps: u32,
        wallet: Address,
        proof: Vec<BytesN<32>>,
    ) -> i128;
}

/// A member's share arrived and was credited to them.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberCredited {
    pub member_hash: BytesN<32>,
    pub escrow: Address,
    pub amount: i128,
    pub balance: i128,
}

/// A member paid part of their balance out.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberWithdrew {
    pub member_hash: BytesN<32>,
    pub to: Address,
    pub amount: i128,
    pub balance: i128,
}

/// A member key was added or replaced.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberKeySet {
    pub member_hash: BytesN<32>,
    pub public_key: BytesN<32>,
}

/// A member key was removed.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberRemoved {
    pub member_hash: BytesN<32>,
}

#[contract]
pub struct HouseholdAccount;

#[contractimpl]
impl HouseholdAccount {
    /// Fixes the cooperative, the settlement token and the first member keys
    /// atomically, so nobody can initialise the account in between deploy and
    /// setup and install their own keys.
    pub fn __constructor(
        env: Env,
        cooperative: Address,
        token: Address,
        members: Vec<MemberKey>,
    ) -> Result<(), Error> {
        if members.is_empty() {
            return Err(Error::NoMembers);
        }
        if members.len() > MAX_MEMBERS {
            return Err(Error::TooManyMembers);
        }
        let mut hashes: Vec<BytesN<32>> = Vec::new(&env);
        for m in members.iter() {
            if hashes.contains(&m.member_hash) {
                return Err(Error::DuplicateMember);
            }
            hashes.push_back(m.member_hash.clone());
            Self::store_key(&env, &m.member_hash, &m.public_key);
        }
        let s = env.storage().instance();
        s.set(&DataKey::Cooperative, &cooperative);
        s.set(&DataKey::Token, &token);
        s.set(&DataKey::Members, &hashes);
        Self::bump_instance(&env);
        Ok(())
    }

    /// Claims `member_hash`'s share from `escrow` into this account and
    /// credits it to that member.
    ///
    /// Auth: this account, signed by `member_hash`'s own key — no other
    /// member's key is accepted (`__check_auth`).
    ///
    /// The credit is what this account's token balance actually went up by,
    /// and it must equal what the escrow says it paid. A share in another
    /// token, or an escrow that misreports, makes the whole claim fail, so a
    /// share can never land here without being credited.
    ///
    /// Returns the amount credited.
    pub fn claim(
        env: Env,
        member_hash: BytesN<32>,
        escrow: Address,
        share_bps: u32,
        proof: Vec<BytesN<32>>,
    ) -> Result<i128, Error> {
        env.current_contract_address().require_auth();

        let me = env.current_contract_address();
        let token = token::Client::new(&env, &Self::token(env.clone()));
        let before = token.balance(&me);
        let paid =
            EscrowClient::new(&env, &escrow).claim_share(&member_hash, &share_bps, &me, &proof);
        let received = token.balance(&me) - before;
        if received != paid {
            return Err(Error::ClaimAmountMismatch);
        }

        let balance = Self::balance(env.clone(), member_hash.clone()) + received;
        Self::set_balance(&env, &member_hash, balance);
        Self::bump_instance(&env);
        MemberCredited {
            member_hash,
            escrow,
            amount: received,
            balance,
        }
        .publish(&env);
        Ok(received)
    }

    /// Pays `amount` of `member_hash`'s balance to `to`.
    ///
    /// Auth: this account, signed by `member_hash`'s own key.
    pub fn withdraw(
        env: Env,
        member_hash: BytesN<32>,
        to: Address,
        amount: i128,
    ) -> Result<i128, Error> {
        env.current_contract_address().require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        let balance = Self::balance(env.clone(), member_hash.clone());
        if amount > balance {
            return Err(Error::InsufficientBalance);
        }
        let balance = balance - amount;
        // Effects before the transfer.
        Self::set_balance(&env, &member_hash, balance);
        Self::bump_instance(&env);
        token::Client::new(&env, &Self::token(env.clone())).transfer(
            &env.current_contract_address(),
            &to,
            &amount,
        );
        MemberWithdrew {
            member_hash,
            to,
            amount,
            balance,
        }
        .publish(&env);
        Ok(balance)
    }

    /// Adds a member key, or replaces the key of an existing member (a lost
    /// PIN, a new phone).
    ///
    /// Auth: the cooperative **and** this account signed by any current
    /// member.
    pub fn set_member_key(
        env: Env,
        member_hash: BytesN<32>,
        public_key: BytesN<32>,
    ) -> Result<(), Error> {
        Self::cooperative(env.clone()).require_auth();
        env.current_contract_address().require_auth();
        let mut members = Self::members(env.clone());
        if !members.contains(&member_hash) {
            if members.len() >= MAX_MEMBERS {
                return Err(Error::TooManyMembers);
            }
            members.push_back(member_hash.clone());
            env.storage().instance().set(&DataKey::Members, &members);
        }
        Self::store_key(&env, &member_hash, &public_key);
        Self::bump_instance(&env);
        MemberKeySet {
            member_hash,
            public_key,
        }
        .publish(&env);
        Ok(())
    }

    /// Removes a member key. Refused while the member still has a balance,
    /// so no money is left without a key that can move it, and for the last
    /// remaining key, so the account always has a member who can co-sign.
    ///
    /// Auth: the cooperative **and** this account signed by any current
    /// member.
    pub fn remove_member(env: Env, member_hash: BytesN<32>) -> Result<(), Error> {
        Self::cooperative(env.clone()).require_auth();
        env.current_contract_address().require_auth();
        let members = Self::members(env.clone());
        let Some(index) = members.first_index_of(&member_hash) else {
            return Err(Error::UnknownMember);
        };
        if members.len() == 1 {
            return Err(Error::LastMember);
        }
        if Self::balance(env.clone(), member_hash.clone()) != 0 {
            return Err(Error::MemberHasBalance);
        }
        let mut members = members;
        members.remove(index);
        env.storage().instance().set(&DataKey::Members, &members);
        env.storage()
            .persistent()
            .remove(&DataKey::MemberKey(member_hash.clone()));
        Self::bump_instance(&env);
        MemberRemoved { member_hash }.publish(&env);
        Ok(())
    }

    /// The member's balance in the settlement token. No auth.
    pub fn balance(env: Env, member_hash: BytesN<32>) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::Balance(member_hash))
            .unwrap_or(0)
    }

    /// Every `member_hash` with a key. No auth.
    pub fn members(env: Env) -> Vec<BytesN<32>> {
        env.storage()
            .instance()
            .get(&DataKey::Members)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// The member's public key, if they have one. No auth.
    pub fn member_key(env: Env, member_hash: BytesN<32>) -> Option<BytesN<32>> {
        env.storage()
            .persistent()
            .get(&DataKey::MemberKey(member_hash))
    }

    /// The cooperative that co-signs key changes. No auth.
    pub fn cooperative(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::Cooperative)
            .expect("set by the constructor")
    }

    /// The settlement token the member balances are kept in. No auth.
    pub fn token(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::Token)
            .expect("set by the constructor")
    }

    fn store_key(env: &Env, member_hash: &BytesN<32>, public_key: &BytesN<32>) {
        let key = DataKey::MemberKey(member_hash.clone());
        env.storage().persistent().set(&key, public_key);
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(&key, max_ttl / 2, max_ttl);
    }

    fn set_balance(env: &Env, member_hash: &BytesN<32>, balance: i128) {
        let key = DataKey::Balance(member_hash.clone());
        env.storage().persistent().set(&key, &balance);
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(&key, max_ttl / 2, max_ttl);
    }

    fn bump_instance(env: &Env) {
        let max_ttl = env.storage().max_ttl();
        env.storage().instance().extend_ttl(max_ttl / 2, max_ttl);
    }
}

/// The functions a member key may sign only for its own `member_hash`.
fn own_member_only(fn_name: &Symbol) -> bool {
    *fn_name == symbol_short!("claim") || *fn_name == symbol_short!("withdraw")
}

/// The functions a member key may co-sign for any member; each also requires
/// the cooperative inside the function itself.
fn cooperative_cosigned(env: &Env, fn_name: &Symbol) -> bool {
    *fn_name == Symbol::new(env, "set_member_key") || *fn_name == Symbol::new(env, "remove_member")
}

#[contractimpl]
impl CustomAccountInterface for HouseholdAccount {
    type Signature = MemberSignature;
    type Error = Error;

    /// Accepts one member's ed25519 signature over `signature_payload`, for
    /// the invocations listed in the module docs and nothing else.
    fn __check_auth(
        env: Env,
        signature_payload: Hash<32>,
        signature: MemberSignature,
        auth_contexts: Vec<Context>,
    ) -> Result<(), Error> {
        let public_key: BytesN<32> = env
            .storage()
            .persistent()
            .get(&DataKey::MemberKey(signature.member_hash.clone()))
            .ok_or(Error::UnknownMember)?;
        // Panics, and so fails the authorization, if the signature is not
        // this member's over this exact payload.
        env.crypto().ed25519_verify(
            &public_key,
            &BytesN::<32>::from(signature_payload).into(),
            &signature.signature,
        );

        let me = env.current_contract_address();
        if auth_contexts.is_empty() {
            return Err(Error::UnsupportedContext);
        }
        for context in auth_contexts.iter() {
            let Context::Contract(c) = context else {
                return Err(Error::UnsupportedContext);
            };
            if c.contract != me {
                return Err(Error::UnsupportedContext);
            }
            if own_member_only(&c.fn_name) {
                let first = c.args.get(0).ok_or(Error::UnsupportedContext)?;
                let for_member = BytesN::<32>::try_from_val(&env, &first)
                    .map_err(|_| Error::UnsupportedContext)?;
                if for_member != signature.member_hash {
                    return Err(Error::WrongMember);
                }
            } else if !cooperative_cosigned(&env, &c.fn_name) {
                return Err(Error::UnsupportedContext);
            }
        }
        Ok(())
    }
}
