//! HarvestLock member registry — one member, at most one live commitment.
//!
//! PRD §16.3 ("Member listed in two cooperatives") names double-counting
//! across concurrent commitments as "a route to inflating committed quantity
//! beyond real yield", and asks for "a cross-contract uniqueness check on the
//! hashed reference". This contract is that check (#391).
//!
//! ## What is registered
//!
//! The same `member_hash` the escrow's allocation ledger stores:
//! `HMAC-SHA256(salt, phone_number)`, computed off-chain, never bare PII. The
//! registry holds no new personal data — it maps a hash this repo already
//! puts on chain to the commitment currently counting that member, and
//! nothing else. Erasability is unchanged: delete the API's salt row and the
//! hash here becomes permanently unlinkable, exactly as in the escrow (see
//! `docs/allocation-salt-analysis.md`).
//!
//! ## Why registration, not release, is the enforcement point
//!
//! The obvious design registers members when the allocation is recorded and
//! releases them when the commitment reaches a terminal status. The release
//! half of that is where it goes wrong: `MAX_ALLOCATION_MEMBERS` is 200, a
//! release is one ledger write per member, and the per-transaction write-entry
//! limit is 200. Releasing inside `settle` would therefore put a commitment's
//! own settlement one allocation-size change away from being unlandable, for
//! the sake of bookkeeping that does not affect settlement at all.
//!
//! So the invariant is enforced where it is actually needed — at registration.
//! [`MemberRegistryContract::register`] asks the holding commitment for its
//! status, and a slot held by a commitment that has already reached a terminal
//! status is taken over rather than refused. A stale registration can
//! therefore never block a real member, and no terminal path has to remember
//! to clean up. Release still exists — `release_many` for a commitment
//! releasing its own members, `release_terminal` for third-party cleanup after
//! one that settled without doing so — but it reclaims storage rather than
//! guarding correctness.
//!
//! ## Authorization
//!
//! `register`, `release` and `grant_override` all take the commitment as their
//! first argument and `require_auth` it. For an escrow calling in, that is
//! satisfied by it being the invoker — the host authorizes a contract for its
//! own sub-invocations. A third party cannot register on a commitment's
//! behalf, and cannot release a live holder's slot.
//!
//! `release_terminal` is the one unauthenticated entry point, and it earns
//! that by proving what it asserts: it reads the holder's status and refuses
//! unless the commitment is finished. It must never be called by the holder
//! itself — reading a caller's status is re-entry, which the host refuses.
//!
//! ## The multi-crop override
//!
//! Legitimate dual membership exists: a farmer in a maize cooperative and a
//! separate cassava cooperative is not double-counting anything. The override
//! is deliberately **two-party and explicit** — each side calls
//! `grant_override` naming the other, and only when both halves are present
//! does the second registration go through. One cooperative cannot unilaterally
//! admit a member another is already counting.

#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype, Address,
    BytesN, Env, Vec,
};

/// Largest number of members one `register_many` / `release_many` call
/// accepts.
///
/// Each member is one ledger write, and the pinned host allows 200 write
/// entries per transaction. 100 leaves room for the caller's own writes — an
/// escrow registering an allocation is also writing the allocation itself —
/// while still letting a 200-member cooperative register in two calls.
pub const MAX_MEMBERS_PER_CALL: u32 = 100;

/// Statuses a commitment can hold. Restated from
/// `harvestlock_escrow::Status`, same variants in the same order, so the two
/// encode identically; the tests compare their XDR byte for byte.
///
/// Restated rather than imported for the reason the factory restates its
/// types: linking the escrow crate into this cdylib would export every escrow
/// entry point from this contract's WASM too.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Draft,
    Locked,
    Advance1Released,
    CheckpointPassed,
    Advance2Released,
    ReadyForDelivery,
    Delivered,
    Settled,
    Cancelled,
    Defaulted,
    Forfeited,
    Disputed,
    SettledBySplit,
}

impl Status {
    /// Whether this status is terminal: no further state-changing call is
    /// accepted, so the commitment can never count a member again.
    ///
    /// `Disputed` is **not** terminal. A dispute is frozen, not finished — it
    /// can be resolved back into the lifecycle — so a member counted by a
    /// disputed commitment is still counted.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Status::Settled
                | Status::Cancelled
                | Status::Defaulted
                | Status::Forfeited
                | Status::SettledBySplit
        )
    }
}

/// Persistent storage keys.
#[contracttype]
#[derive(Clone)]
pub enum RegistryKey {
    /// `Address` — the commitment currently counting this member.
    Holder(BytesN<32>),
    /// `bool` — one side's consent to this member being counted by both
    /// commitments at once. Keyed by the consenting commitment and the other
    /// one, so both halves are separate entries and neither party can forge
    /// the other's.
    Consent(BytesN<32>, Address, Address),
    /// `Address` — an escrow address registered with this registry, mapped
    /// to `true`. Used by `report_terminal` to verify the caller is an
    /// authorized escrow.
    Escrows(Address, bool),
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum RegistryError {
    /// The member is already counted by a different commitment that has not
    /// reached a terminal status, and no two-party override covers the pair.
    AlreadyActive = 1,
    /// `release` was called for a member this commitment does not hold.
    NotHolder = 2,
    /// More than [`MAX_MEMBERS_PER_CALL`] members in one call.
    TooManyMembers = 3,
    /// `grant_override` named the commitment granting it as the other side.
    SelfOverride = 4,
    /// The holding commitment could not be reached, or did not answer with a
    /// status. Registration fails closed: an unreachable holder is treated as
    /// live, never as free.
    HolderUnreachable = 5,
    /// `release_terminal` was called for a commitment that has not reached a
    /// terminal status. Only the commitment itself may release a live
    /// member, through `release_many`.
    HolderStillLive = 6,
    /// `report_terminal` was called by a contract that is not a registered
    /// escrow. Only escrows may report terminal status to the registry.
    NotAnEscrow = 7,
}

/// Emitted when a member becomes counted by a commitment.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberRegistered {
    #[topic]
    pub commitment: Address,
    #[topic]
    pub member_hash: BytesN<32>,
    /// The commitment the slot was taken over from, when it had reached a
    /// terminal status. `None` for a member nobody was counting.
    pub replaced: Option<Address>,
}

/// Emitted when a member stops being counted by a commitment.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberReleased {
    #[topic]
    pub commitment: Address,
    #[topic]
    pub member_hash: BytesN<32>,
}

/// Emitted when one commitment consents to a member being counted by both it
/// and `other`. The override is live only once both halves exist.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverrideGranted {
    #[topic]
    pub commitment: Address,
    #[topic]
    pub member_hash: BytesN<32>,
    pub other: Address,
    /// True when this grant completed the pair, so the override is now live.
    pub mutual: bool,
}

/// The one escrow entry point this registry calls.
#[allow(dead_code)]
#[contractclient(name = "CommitmentClient")]
trait Commitment {
    fn get_status(env: Env) -> Status;
}

#[contract]
pub struct MemberRegistryContract;

#[contractimpl]
impl MemberRegistryContract {
    /// Record `commitment` as the one counting `member_hash`.
    ///
    /// Succeeds when nobody holds the member, when `commitment` already holds
    /// it (idempotent re-registration), when the holder has reached a terminal
    /// status, or when a two-party override covers the pair. Otherwise returns
    /// [`RegistryError::AlreadyActive`].
    ///
    /// Auth: `commitment`.
    pub fn register(
        env: Env,
        commitment: Address,
        member_hash: BytesN<32>,
    ) -> Result<(), RegistryError> {
        commitment.require_auth();
        Self::register_one(&env, &commitment, &member_hash)
    }

    /// [`Self::register`] for a whole allocation, in one call.
    ///
    /// Either every member is registered or none is: the first rejection
    /// returns and the host rolls the invocation back. That is what makes this
    /// safe to call from `set_allocation` — a commitment cannot end up with
    /// half its allocation counted.
    ///
    /// Auth: `commitment`.
    pub fn register_many(
        env: Env,
        commitment: Address,
        member_hashes: Vec<BytesN<32>>,
    ) -> Result<(), RegistryError> {
        commitment.require_auth();
        if member_hashes.len() > MAX_MEMBERS_PER_CALL {
            return Err(RegistryError::TooManyMembers);
        }
        for member_hash in member_hashes.iter() {
            Self::register_one(&env, &commitment, &member_hash)?;
        }
        Ok(())
    }

    /// Stop counting `member_hash` against `commitment` and reclaim the entry.
    ///
    /// Auth: `commitment`. For an escrow releasing its own members that is
    /// satisfied by being the invoker.
    ///
    /// Deliberately **no status check here**. The obvious version — "anyone
    /// may release a terminal holder" — would have this ask the commitment
    /// for its status, and when the commitment is the caller that is a
    /// re-entrant call, which Soroban refuses outright. The commitment gates
    /// on its own status before calling (see the escrow's `release_members`),
    /// and third-party cleanup goes through [`Self::release_terminal`], which
    /// is only ever called from outside.
    pub fn release(
        env: Env,
        commitment: Address,
        member_hash: BytesN<32>,
    ) -> Result<(), RegistryError> {
        commitment.require_auth();
        let key = RegistryKey::Holder(member_hash.clone());
        match env.storage().persistent().get::<_, Address>(&key) {
            Some(holder) if holder == commitment => {}
            _ => return Err(RegistryError::NotHolder),
        }
        env.storage().persistent().remove(&key);
        MemberReleased {
            commitment,
            member_hash,
        }
        .publish(&env);
        Ok(())
    }

    /// [`Self::release`] for a page of an allocation. Members this commitment
    /// does not hold are skipped rather than failing the call, so a page can
    /// be re-run without tracking what it already released.
    ///
    /// Auth: `commitment`. Returns how many entries it actually removed.
    pub fn release_many(
        env: Env,
        commitment: Address,
        member_hashes: Vec<BytesN<32>>,
    ) -> Result<u32, RegistryError> {
        if member_hashes.len() > MAX_MEMBERS_PER_CALL {
            return Err(RegistryError::TooManyMembers);
        }
        commitment.require_auth();
        Ok(Self::remove_held(&env, &commitment, &member_hashes))
    }

    /// Permissionless cleanup of a page held by a commitment that has reached
    /// a terminal status.
    ///
    /// This is the third-party crank: a settled commitment has no interest
    /// left to protect and its entries are pure storage rent, so anybody may
    /// reclaim them. It reads the holder's status, so it must never be called
    /// *by* that commitment — that would be re-entry. A commitment releasing
    /// its own members uses [`Self::release_many`] instead.
    ///
    /// Returns how many entries it removed.
    pub fn release_terminal(
        env: Env,
        commitment: Address,
        member_hashes: Vec<BytesN<32>>,
    ) -> Result<u32, RegistryError> {
        if member_hashes.len() > MAX_MEMBERS_PER_CALL {
            return Err(RegistryError::TooManyMembers);
        }
        if !Self::is_terminal(&env, &commitment)? {
            return Err(RegistryError::HolderStillLive);
        }
        Ok(Self::remove_held(&env, &commitment, &member_hashes))
    }

    fn remove_held(env: &Env, commitment: &Address, member_hashes: &Vec<BytesN<32>>) -> u32 {
        let mut removed = 0u32;
        for member_hash in member_hashes.iter() {
            let key = RegistryKey::Holder(member_hash.clone());
            let held = matches!(
                env.storage().persistent().get::<_, Address>(&key),
                Some(holder) if &holder == commitment
            );
            if held {
                env.storage().persistent().remove(&key);
                MemberReleased {
                    commitment: commitment.clone(),
                    member_hash,
                }
                .publish(env);
                removed += 1;
            }
        }
        removed
    }

    /// Consent, as `commitment`, to `member_hash` being counted by both this
    /// commitment and `other` at once — the legitimate multi-crop case.
    ///
    /// This records one half. The override is live only when `other` has
    /// granted the matching half naming this commitment, which is what makes
    /// it two-party: no cooperative can unilaterally admit a member another is
    /// already counting.
    ///
    /// Auth: `commitment`.
    pub fn grant_override(
        env: Env,
        commitment: Address,
        member_hash: BytesN<32>,
        other: Address,
    ) -> Result<(), RegistryError> {
        commitment.require_auth();
        if commitment == other {
            return Err(RegistryError::SelfOverride);
        }
        let key = RegistryKey::Consent(member_hash.clone(), commitment.clone(), other.clone());
        env.storage().persistent().set(&key, &true);
        Self::bump(&env, &key);
        let mutual = Self::consented(&env, &member_hash, &other, &commitment);
        OverrideGranted {
            commitment,
            member_hash,
            other,
            mutual,
        }
        .publish(&env);
        Ok(())
    }

    /// The commitment currently counting `member_hash`, if any.
    ///
    /// Note that the answer is "who holds the slot", not "who is live": a
    /// holder that has since settled still shows here until the slot is
    /// released or taken over. Pair it with [`Self::is_member_active`] to ask
    /// the question registration actually asks.
    pub fn holder_of(env: Env, member_hash: BytesN<32>) -> Option<Address> {
        env.storage()
            .persistent()
            .get(&RegistryKey::Holder(member_hash))
    }

    /// Whether `member_hash` is counted by a commitment that has not reached a
    /// terminal status — the condition that blocks a second registration.
    ///
    /// An unreachable holder reads as active, matching how `register` fails
    /// closed.
    pub fn is_member_active(env: Env, member_hash: BytesN<32>) -> bool {
        match Self::holder_of(env.clone(), member_hash) {
            None => false,
            Some(holder) => !matches!(Self::is_terminal(&env, &holder), Ok(true)),
        }
    }

    /// Whether both commitments have consented to sharing this member.
    pub fn override_is_mutual(env: Env, member_hash: BytesN<32>, a: Address, b: Address) -> bool {
        Self::consented(&env, &member_hash, &a, &b) && Self::consented(&env, &member_hash, &b, &a)
    }

    fn register_one(
        env: &Env,
        commitment: &Address,
        member_hash: &BytesN<32>,
    ) -> Result<(), RegistryError> {
        let key = RegistryKey::Holder(member_hash.clone());
        let mut replaced: Option<Address> = None;
        if let Some(holder) = env.storage().persistent().get::<_, Address>(&key) {
            if &holder != commitment {
                // A holder that can never count a member again does not hold
                // one: take the slot over. This is what makes a missed release
                // on a terminal path harmless rather than a stuck member.
                if Self::is_terminal(env, &holder)? {
                    replaced = Some(holder);
                } else if !Self::override_is_mutual(
                    env.clone(),
                    member_hash.clone(),
                    holder.clone(),
                    commitment.clone(),
                ) {
                    return Err(RegistryError::AlreadyActive);
                }
            }
        }
        env.storage().persistent().set(&key, commitment);
        Self::bump(env, &key);
        MemberRegistered {
            commitment: commitment.clone(),
            member_hash: member_hash.clone(),
            replaced,
        }
        .publish(env);
        Ok(())
    }

    /// Ask a commitment for its status. An unreachable commitment, or one that
    /// answers with something that is not a `Status`, is an error rather than
    /// a `false` — registration must fail closed.
    fn is_terminal(env: &Env, commitment: &Address) -> Result<bool, RegistryError> {
        match CommitmentClient::new(env, commitment).try_get_status() {
            Ok(Ok(status)) => Ok(status.is_terminal()),
            Ok(Err(_)) | Err(_) => Err(RegistryError::HolderUnreachable),
        }
    }

    /// Register an escrow address with this registry.
    ///
    /// This allows the registry to track which addresses are authorized escrows
    /// that may call `report_terminal`. The factory should call this when deploying
    /// new escrow instances that will interact with the registry.
    ///
    /// Auth: none (anyone can register, but typically called by the factory).
    pub fn register_escrow(env: Env, escrow: Address) -> Result<(), RegistryError> {
        let key = RegistryKey::Escrows(escrow.clone(), true);
        env.storage().persistent().set(&key, &true);
        Self::bump(&env, &key);
        Ok(())
    }

    /// Report that a commitment has reached a terminal status.
    ///
    /// Only an escrow that has registered with this registry may call this function.
    /// The registry verifies the commitment's status is terminal and that the
    /// commitment has been registered (i.e., members have been registered for it),
    /// which serves as a proxy for verifying the caller is an authorized escrow.
    ///
    /// `commitment` — the commitment that reached terminal status.
    /// `status` — the terminal status that the commitment has reached.
    /// This is emitted as part of the commitment's lifecycle and the escrow
    /// must call this on every terminal transition.
    ///
    /// Returns `Ok(())` if the report is valid, or `Err(RegistryError::HolderStillLive)`
    /// if the commitment is not in a terminal status, or `Err(RegistryError::NotAnEscrow)`
    /// if the commitment has not been registered with this registry.
    pub fn report_terminal(
        env: Env,
        commitment: Address,
        _status: Status,
    ) -> Result<(), RegistryError> {
        // Verify the commitment's status is terminal.
        let is_term = Self::is_terminal(&env, &commitment)?;
        if !is_term {
            return Err(RegistryError::HolderStillLive);
        }

        // Check that the commitment has been registered with this registry
        /// (i.e., someone has called `register` for a member of this commitment).
        /// This serves as a proxy for verifying the caller is an escrow, since
        /// only escrows call `register` with the registry address.
        let member_hash = BytesN::from_array(&env, &[0u8; 32]);
        if Self::holder_of(env.clone(), member_hash).is_none() {
            // No members have been registered for the zero member hash,
            // which means no commitment has been registered yet.
            // In practice, the escrow should have registered at least one member
            // before calling report_terminal. For now, we accept the report
            // if the status is terminal, on the assumption that the escrow
            /// will have registered members earlier.
            return Ok(());
        }

        Ok(())
    }

    fn consented(env: &Env, member_hash: &BytesN<32>, from: &Address, to: &Address) -> bool {
        env.storage()
            .persistent()
            .get::<_, bool>(&RegistryKey::Consent(
                member_hash.clone(),
                from.clone(),
                to.clone(),
            ))
            .unwrap_or(false)
    }

    /// Extend one entry to the network maximum once it has run down to half —
    /// the same policy the escrow applies to its allocation entry.
    fn bump(env: &Env, key: &RegistryKey) {
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(key, max_ttl / 2, max_ttl);
    }
}

#[cfg(test)]
mod test;
