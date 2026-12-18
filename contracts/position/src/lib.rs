//! HarvestLock position token — the buyer's side of one escrow as a
//! transferable, non-fungible token (#434).
//!
//! One contract instance per escrow, holding one token, [`TOKEN_ID`]. The
//! token is a *view* of the escrow's `buyer`, not a second record of it:
//! [`PositionContract::owner_of`] reads the escrow, and
//! [`PositionContract::transfer`] moves the position by calling the escrow's
//! `transfer_buyer`. Nothing about ownership is stored here, so the token
//! owner and the buyer of record cannot differ, including after a
//! `reassign_buyer` or `transfer_buyer` made directly on the escrow.
//!
//! ## What the token does not trust or grant
//!
//! - The escrow decides every transfer. It checks the cooperative's
//!   allow-list (`set_buyer_approval`), the status, and both signatures
//!   itself, so this contract has no privileged role and the escrow does not
//!   know it exists. Anyone can deploy one; a malicious copy can lie to its
//!   own readers but cannot move a position.
//! - The *incoming* owner signs too, which standard token transfers do not
//!   ask for. A position carries the obligation to fund the remainder, and
//!   the escrow never assigns that without the recipient's agreement.
//! - There is no `approve` / `transfer_from`. Those let a third party move
//!   the token on the owner's behalf, while the escrow needs the buyer's own
//!   signature. A sale is one transaction both sides sign.
//!
//! ## Indexing
//!
//! The escrow's `buyer_reassigned` event fires for every change of owner.
//! The [`Transfer`] event here fires only for transfers made through this
//! contract, so an indexer that must not miss one follows the escrow.

#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype, Address,
    Env, Error as HostError, Map, String, Symbol, TryFromVal, Val,
};

/// The only token this contract has.
pub const TOKEN_ID: u32 = 0;

/// `harvestlock_escrow::Error::BuyerNotApproved`. Escrow discriminants are
/// pinned by `contracts/escrow/error_discriminants.snapshot`, and this
/// crate's tests fail if the value stops matching.
const ESCROW_BUYER_NOT_APPROVED: u32 = 86;

/// The two escrow entry points the token uses. The escrow crate is not
/// linked, because that would export every escrow function from this WASM
/// too — see the same note in `contracts/factory`.
///
/// `get_commitment` is decoded as a plain map so this contract depends on
/// the `buyer` field alone, not on the whole `Commitment` layout.
#[allow(dead_code)]
#[contractclient(name = "EscrowClient")]
trait Escrow {
    fn get_commitment(env: Env) -> Map<Symbol, Val>;
    fn transfer_buyer(env: Env, new_buyer: Address);
}

#[contracttype]
enum DataKey {
    Escrow,
}

/// Why a call was refused.
#[contracterror]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Error {
    /// The contract has one token, [`TOKEN_ID`].
    TokenNotFound = 1,
    /// `from` is not the current owner.
    NotOwner = 2,
    /// The cooperative has not approved `to` on the escrow.
    NotApproved = 3,
    /// The escrow refused for another reason, in practice because its status
    /// no longer lets the buyer change: disputed, delivered or closed.
    NotTransferable = 4,
}

/// The token changed owner through this contract.
#[contractevent]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// The outgoing owner.
    #[topic]
    pub from: Address,
    /// The incoming owner, now the escrow's buyer.
    #[topic]
    pub to: Address,
    /// Always [`TOKEN_ID`].
    pub token_id: u32,
}

/// The position token contract.
#[contract]
pub struct PositionContract;

#[contractimpl]
impl PositionContract {
    /// Binds this token to `escrow` for good.
    ///
    /// No auth required — the binding gives the token no rights over the
    /// escrow, so there is nothing to protect.
    pub fn __constructor(env: Env, escrow: Address) {
        env.storage().instance().set(&DataKey::Escrow, &escrow);
    }

    /// No auth required — the escrow whose buyer position this token is.
    pub fn escrow(env: Env) -> Address {
        let max_ttl = env.storage().max_ttl();
        env.storage().instance().extend_ttl(max_ttl / 2, max_ttl);
        env.storage().instance().get(&DataKey::Escrow).unwrap()
    }

    /// No auth required — the token's display name.
    pub fn name(env: Env) -> String {
        String::from_str(&env, "HarvestLock buyer position")
    }

    /// No auth required — the token's symbol.
    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "HLPOS")
    }

    /// No auth required — the owner of `token_id`: the escrow's current buyer.
    pub fn owner_of(env: Env, token_id: u32) -> Result<Address, Error> {
        if token_id != TOKEN_ID {
            return Err(Error::TokenNotFound);
        }
        Ok(Self::buyer_of_record(&env))
    }

    /// No auth required — 1 for the owner, 0 for everyone else.
    pub fn balance(env: Env, owner: Address) -> u32 {
        u32::from(Self::buyer_of_record(&env) == owner)
    }

    /// Moves the token, and with it the buyer position, from `from` to `to`.
    ///
    /// **Auth**: `from` and `to`, each for this call with the escrow's
    /// `transfer_buyer` nested under it.
    ///
    /// # Errors
    ///
    /// - [`Error::TokenNotFound`] — `token_id` is not [`TOKEN_ID`].
    /// - [`Error::NotOwner`] — `from` is not the current owner.
    /// - [`Error::NotApproved`] — the cooperative has not approved `to`.
    /// - [`Error::NotTransferable`] — the escrow's status forbids it.
    pub fn transfer(env: Env, from: Address, to: Address, token_id: u32) -> Result<(), Error> {
        if Self::owner_of(env.clone(), token_id)? != from {
            return Err(Error::NotOwner);
        }
        from.require_auth();
        if to != from {
            to.require_auth();
        }

        let escrow = EscrowClient::new(&env, &Self::escrow(env.clone()));
        match escrow.try_transfer_buyer(&to) {
            Ok(_) => {}
            Err(Ok(e)) if e == HostError::from_contract_error(ESCROW_BUYER_NOT_APPROVED) => {
                return Err(Error::NotApproved);
            }
            Err(_) => return Err(Error::NotTransferable),
        }
        Transfer { from, to, token_id }.publish(&env);
        Ok(())
    }

    fn buyer_of_record(env: &Env) -> Address {
        let commitment = EscrowClient::new(env, &Self::escrow(env.clone())).get_commitment();
        let buyer = commitment.get(Symbol::new(env, "buyer")).unwrap();
        Address::try_from_val(env, &buyer).unwrap()
    }
}
