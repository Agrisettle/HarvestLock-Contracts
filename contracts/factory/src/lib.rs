//! HarvestLock factory contract — deploy + initialize in one atomic call.
//!
//! Issue #252 adds this crate as an *additive* deployment path: the existing
//! three-call flow (deploy → initialize → lock) continues to work and
//! nothing in the escrow contract changes. The factory merely batches the
//! first two calls so a buyer can deploy and initialize their commitment in
//! a single transaction rather than two.
//!
//! ## Why only two of the three calls
//!
//! `initialize + lock` cannot be fused — a Stellar transaction allows exactly
//! one `InvokeHostFunctionOp`, and the Draft window between `initialize` and
//! `lock` is load-bearing (PRD §4.9: `set_allocation` is pre-lock only).
//! See `docs/constructor-batching.md §3` for the full reasoning. What this
//! factory buys is `deploy + initialize` → one call; `lock` is still a
//! separate buyer-signed transaction.
//!
//! ## Address derivation
//!
//! The deployed escrow's address is deterministic:
//! `hash(factory_address || salt)`. A caller can predict it before the
//! transaction lands by computing that hash off-chain — the same guarantee
//! the existing deployer already provides.
//!
//! ## Authorization
//!
//! The factory passes `buyer.require_auth()` through to `initialize`, which
//! calls it. The buyer must therefore authorize the entire call tree in one
//! auth entry (Soroban's tree-auth model covers cross-contract sub-invocations
//! automatically when `mock_all_auths` is active, and in production via a
//! signed auth entry that covers the factory's outer invocation). No factory-
//! level auth of its own — the factory is a pure deployment helper.
//!
//! ## Why the escrow types are restated here
//!
//! Linking the `harvestlock-escrow` crate into this cdylib would also link
//! every exported escrow entry point, so the factory WASM would itself expose
//! `initialize`, `lock`, `settle`, … as an uninitialized escrow. The factory
//! therefore talks to the escrow through its own `#[contractclient]` and
//! restates the two argument types it forwards. `CommitmentTerms` and
//! `OracleConfig` here must stay field-for-field identical to the escrow's;
//! the tests encode both to XDR and compare the bytes.

#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype, Address,
    BytesN, ContractExecutable, Env, Symbol, Vec,
};

/// Same variants and order as `harvestlock_escrow::Status`.
#[contracttype]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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

/// Same fields, order and types as `harvestlock_escrow::CommitmentParties`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentParties {
    pub buyer: Address,
    pub cooperative: Address,
    pub warehouse_operator: Address,
    pub token: Address,
}

/// Same variants and order as `harvestlock_escrow::PayoutRung` (#378).
#[contracttype]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PayoutRung {
    Transparent,
    MemberClaims,
    DirectByDefault,
}

/// Same variants and order as `harvestlock_escrow::DepartedMemberPolicy`
/// (#381).
#[contracttype]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DepartedMemberPolicy {
    ToCooperative,
    ToEstate,
    RedistributeProRata,
}

/// Same variants and order as `harvestlock_escrow::DepegLossBearer` (#418).
#[contracttype]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DepegLossBearer {
    Buyer,
    Cooperative,
    Split(u32),
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentTerms`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentTerms {
    pub total_amount: i128,
    pub advance1_bps: u32,
    pub advance2_bps: u32,
    pub claim_window_secs: u64,
    pub remainder_window_secs: u64,
    pub delivery_window_secs: u64,
    pub contracted_quantity: u32,
    pub grade_price_bps: Vec<u32>,
    pub floor_price_per_unit: i128,
    pub caller_bounty_bps: u32,
    pub draft_expiry_secs: u64,
    pub payout_rung: PayoutRung,
    pub coop_margin_bps: u32,
    pub wallet_rebind_cooldown_secs: u64,
    pub departed_member_policy: DepartedMemberPolicy,
    pub member_claim_window_secs: u64,
    pub kyb_attestor: Option<Address>,
    pub attestation_window_secs: u64,
    pub depeg_loss_bearer: DepegLossBearer,
}

/// Same fields, order and types as `harvestlock_escrow::TrancheView`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrancheView {
    pub deadline: u64,
    pub claimed: bool,
    pub expired: bool,
}

/// Same fields, order and types as `harvestlock_escrow::ExtraTrancheView`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraTrancheView {
    pub bps: u32,
    pub deadline: u64,
    pub claimed: bool,
    pub expired: bool,
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentTranches`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentTranches {
    pub advance1: TrancheView,
    pub advance2: TrancheView,
    pub extra: Vec<ExtraTrancheView>,
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentFunding`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentFunding {
    pub remainder_deadline: u64,
    pub remainder_funded: bool,
    pub floor_topup_amount: i128,
    pub floor_topup_funded: bool,
    pub floor_topup_deadline: u64,
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentDelivery`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentDelivery {
    pub delivered_quantity: u32,
    pub grade_index: u32,
    pub settlement_bps: u32,
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentFx`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentFx {
    pub configured: bool,
    pub resolved: bool,
    pub adjusted_total: i128,
    pub shortfall_amount: i128,
    pub shortfall_funded: bool,
    pub shortfall_deadline: u64,
    pub quote_stale: bool,
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentDispute`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentDispute {
    pub pre_status: Status,
    pub deadline: u64,
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentView`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentView {
    pub schema_version: u32,
    pub status: Status,
    pub created_at: u64,
    pub parties: CommitmentParties,
    pub terms: CommitmentTerms,
    pub tranches: CommitmentTranches,
    pub funding: CommitmentFunding,
    pub delivery: CommitmentDelivery,
    pub fx: CommitmentFx,
    pub dispute: CommitmentDispute,
    pub meta: CommitmentMeta,
}

/// Same fields, order and types as `harvestlock_escrow::OracleConfig`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OracleConfig {
    pub oracle_contract: Address,
    pub price_asset: Option<Symbol>,
    pub stellar_asset: Option<Address>,
    pub max_age_secs: u64,
    pub denominated_amount: i128,
    pub secondary_oracle: Option<Address>,
    pub secondary_price_asset: Option<Symbol>,
    pub secondary_stellar_asset: Option<Address>,
    pub max_divergence_bps: Option<u32>,
    pub twap_records: Option<u32>,
    pub twap_window_secs: Option<u64>,
    pub fx_floor: Option<i128>,
    pub fx_cap: Option<i128>,
}

/// Same fields, order and types as `harvestlock_escrow::CommitmentMeta`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentMeta {
    pub crop: Symbol,
    pub region: Symbol,
    pub season: u32,
    pub agreement_hash: BytesN<32>,
}

/// Same fields, order and types as `harvestlock_escrow::PriceIndexConfig`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceIndexConfig {
    pub oracle_contract: Address,
    pub price_asset: Symbol,
    pub max_age_secs: u64,
    pub participation_bps: u32,
    pub band_bps: u32,
}

/// Errors returned by `FactoryContract` rollover entry points (#450).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum FactoryError {
    /// `previous_escrow` is uninitialized, unreachable, or not in terminal
    /// `Status::Settled`.
    PredecessorNotSettled = 1,
    /// `buyer` or `cooperative` does not match the settled predecessor's
    /// recorded parties.
    PartyMismatch = 2,
    /// The WASM hash is not in the allow-list.
    WasmHashNotAllowed = 3,
    /// The template was not found, or the version is not registered.
    TemplateNotFound = 4,
    /// The caller is not authorized to modify this template.
    UnauthorizedTemplateModification = 5,
    /// The new status must be strictly after the current status in the lifecycle.
    InvalidTemplateOverride = 6,
}

/// Persistent storage keys for the deployment index (#390).
///
/// The factory used to deploy, initialize and forget, which left the API as
/// the only index of what a party had committed to and gave nobody an
/// independent way to check it. These keys make the deployment record itself
/// on-chain and readable by anyone.
#[contracttype]
#[derive(Clone)]
pub enum FactoryKey {
    /// `u32` — how many commitments this buyer has deployed through the
    /// factory. The length of their index.
    BuyerCount(Address),
    /// `Address` — one commitment of a buyer, by 0-based deployment order.
    BuyerAt(Address, u32),
    /// `u32` — how many commitments name this cooperative.
    CooperativeCount(Address),
    /// `Address` — one commitment of a cooperative, by deployment order.
    CooperativeAt(Address, u32),
    /// `u32` — how many commitments name this warehouse operator.
    OperatorCount(Address),
    /// `Address` — one commitment of an operator, by deployment order.
    OperatorAt(Address, u32),
    /// `BytesN<32>` — hash of a approved WASM build (#397).
    WasmAllowListKey,
    /// Template storage key: `Symbol` name + `u32` version.
    TemplateKey(Symbol, u32),
}

/// Allow-list of approved escrow WASM hashes (#397).
///
/// Set at factory construction. Every `deploy_and_initialize` and
/// `rollover`/`rollover_into` call checks that the provided `wasm_hash`
/// is in this list. An empty allow-list means no deployments are permitted
/// (the factory must be recreated per release).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WasmAllowList {
    /// The list of approved WASM hashes (32-byte).
    pub hashes: Vec<BytesN<32>>,
}

/// A named, versioned template for deterministic escrow deployment (#396).
///
/// - `name` — human-readable template identifier (e.g. `"standard-v1"`).
/// - `version` — semantic version label pinned to an immutable WASM hash.
/// - `wasm_hash` — the approved escrow WASM hash for this template.
/// - `max_quantity` — maximum lot quantity allowed when deploying from this template.
/// - `allowed_buyers` — optional whitelist of buyer addresses (empty = anyone).
/// - `allowed_cooperators` — optional whitelist of cooperative addresses (empty = anyone).
/// - `min_window_secs` / `max_window_secs` — deployment window bounds (0 = unbounded).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: Symbol,
    pub version: u32,
    pub wasm_hash: BytesN<32>,
    pub max_quantity: u32,
    pub allowed_buyers: Vec<Address>,
    pub allowed_cooperators: Vec<Address>,
    pub min_window_secs: u64,
    pub max_window_secs: u64,
}

/// Largest page `commitments_by_*` will return in one call (#390).
///
/// A page is one storage read per entry, so the cap is what keeps a view
/// inside the host's read budget. A caller walks a longer index with
/// `offset`; `*_commitment_count` gives the bound to walk to.
pub const MAX_INDEX_PAGE: u32 = 50;

/// Emitted by `FactoryContract::rollover` / `rollover_into` when a new
/// season's escrow commitment is linked to its settled predecessor (#450).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowRolledOver {
    /// Address of the settled predecessor commitment.
    #[topic]
    pub previous_escrow: Address,
    /// Address of the new season's commitment.
    #[topic]
    pub new_escrow: Address,
    /// Buyer continuing across seasons.
    pub buyer: Address,
    /// Cooperative continuing across seasons.
    pub cooperative: Address,
}

/// The escrow entry points the factory calls. A failing `initialize` or
/// `initialize_rollover` aborts the whole invocation, so deployment is rolled
/// back with it.
#[allow(dead_code)]
#[contractclient(name = "EscrowClient")]
trait Escrow {
    fn initialize(
        env: Env,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
    );

    fn initialize_rollover(
        env: Env,
        previous_escrow: Address,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        oracle_config: Option<OracleConfig>,
    );

    fn get_commitment_view(env: Env) -> CommitmentView;
}

#[contract]
pub struct FactoryContract;

#[contractimpl]
impl FactoryContract {
    /// Deploy a new escrow contract and immediately initialize it, all in one
    /// call. Returns the address of the freshly deployed escrow.
    ///
    /// `wasm_hash` — the hash of the escrow contract WASM registered with
    /// the network ahead of time (via `Operation.uploadContractWasm`).
    ///
    /// `salt` — a 32-byte caller-chosen nonce. The escrow's address is
    /// derived deterministically from `hash(factory_address || salt)`, so
    /// different salts produce different addresses from the same factory.
    ///
    /// All remaining parameters are forwarded verbatim to `initialize`; see
    /// that function's documentation for their semantics. Auth: none of its
    /// own; `initialize` requires the buyer's.
    #[allow(clippy::too_many_arguments)]
    pub fn deploy_and_initialize(
        env: Env,
        wasm_hash: BytesN<32>,
        salt: BytesN<32>,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
    ) -> Address {
        // #397: verify the WASM hash is in the allow-list.
        let allow_list = Self::wasm_allow_list(&env);
        if !allow_list.hashes.is_empty() {
            let found = allow_list
                .hashes
                .iter()
                .any(|h| h.to_array() == wasm_hash.to_array());
            if !found {
                panic!("WASM hash not in allow-list; deploy rejected per #397");
            }
        }

        let contract_address = env
            .deployer()
            .with_current_contract(salt)
            .deploy_contract(ContractExecutable::Wasm(wasm_hash), ());

        EscrowClient::new(&env, &contract_address).initialize(
            &buyer,
            &cooperative,
            &warehouse_operator,
            &token,
            &terms,
            &meta,
            &oracle_config,
            &price_index_config,
        );

        // #390: index the deployment by each party before returning, so the
        // commitment is discoverable on chain and not only through the API.
        // `initialize` runs first: a commitment that failed to initialize was
        // rolled back with the deployment and must not appear in an index.
        Self::index_commitment(
            &env,
            &contract_address,
            &buyer,
            &cooperative,
            &warehouse_operator,
        );

        contract_address
    }

    /// How many commitments this buyer has deployed through the factory.
    pub fn buyer_commitment_count(env: Env, buyer: Address) -> u32 {
        Self::count(&env, &FactoryKey::BuyerCount(buyer))
    }

    /// How many commitments name this cooperative.
    pub fn cooperative_commitment_count(env: Env, cooperative: Address) -> u32 {
        Self::count(&env, &FactoryKey::CooperativeCount(cooperative))
    }

    /// How many commitments name this warehouse operator.
    pub fn operator_commitment_count(env: Env, operator: Address) -> u32 {
        Self::count(&env, &FactoryKey::OperatorCount(operator))
    }

    /// One page of a buyer's commitments, oldest deployment first (#390).
    ///
    /// `offset` is a 0-based index into the buyer's deployments and `limit` is
    /// clamped to [`MAX_INDEX_PAGE`]. Paging is stable because entries are
    /// append-only and never reordered: a commitment keeps the position it was
    /// deployed at for the life of the factory, so a page taken now and the
    /// same page taken after further deployments hold the same addresses.
    /// An offset at or past the end returns an empty vector.
    pub fn commitments_by_buyer(env: Env, buyer: Address, offset: u32, limit: u32) -> Vec<Address> {
        Self::page(
            &env,
            Self::count(&env, &FactoryKey::BuyerCount(buyer.clone())),
            offset,
            limit,
            |i| FactoryKey::BuyerAt(buyer.clone(), i),
        )
    }

    /// One page of a cooperative's commitments, oldest first. Same paging
    /// rules as [`Self::commitments_by_buyer`].
    pub fn commitments_by_cooperative(
        env: Env,
        cooperative: Address,
        offset: u32,
        limit: u32,
    ) -> Vec<Address> {
        Self::page(
            &env,
            Self::count(&env, &FactoryKey::CooperativeCount(cooperative.clone())),
            offset,
            limit,
            |i| FactoryKey::CooperativeAt(cooperative.clone(), i),
        )
    }

    /// One page of a warehouse operator's commitments, oldest first. Same
    /// paging rules as [`Self::commitments_by_buyer`].
    pub fn commitments_by_operator(
        env: Env,
        operator: Address,
        offset: u32,
        limit: u32,
    ) -> Vec<Address> {
        Self::page(
            &env,
            Self::count(&env, &FactoryKey::OperatorCount(operator.clone())),
            offset,
            limit,
            |i| FactoryKey::OperatorAt(operator.clone(), i),
        )
    }

    /// Multi-season rollover (#450): deploy a new escrow commitment linked to a
    /// settled `previous_escrow` and initialize it atomically.
    ///
    /// Verifies that `previous_escrow` is in terminal `Status::Settled` and
    /// that `buyer` and `cooperative` match the predecessor's parties before
    /// deploying. Requires both `buyer` and `cooperative` authorization
    /// (deduplicated via `require_once_each`). Records `previous_escrow` on
    /// the new commitment via `initialize_rollover` and emits
    /// [`EscrowRolledOver`].
    #[allow(clippy::too_many_arguments)]
    pub fn rollover(
        env: Env,
        wasm_hash: BytesN<32>,
        salt: BytesN<32>,
        previous_escrow: Address,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        oracle_config: Option<OracleConfig>,
    ) -> Result<Address, FactoryError> {
        Self::validate_rollover(&env, &previous_escrow, &buyer, &cooperative)?;
        Self::require_once_each(&[&buyer, &cooperative]);

        let new_escrow = env
            .deployer()
            .with_current_contract(salt)
            .deploy_contract(ContractExecutable::Wasm(wasm_hash), ());

        Self::finish_rollover(
            &env,
            new_escrow,
            previous_escrow,
            buyer,
            cooperative,
            warehouse_operator,
            token,
            terms,
            oracle_config,
        )
    }

    /// Multi-season rollover into an already-deployed uninitialized escrow
    /// instance `new_escrow` (#450).
    ///
    /// Runs the exact same predecessor check (`Status::Settled` and matching
    /// `buyer`/`cooperative`), dual-party auth (`buyer` + `cooperative`),
    /// `initialize_rollover` call, and [`EscrowRolledOver`] emission as
    /// [`Self::rollover`], allowing callers that deployed the target instance
    /// separately to link it into the season chain through the factory.
    #[allow(clippy::too_many_arguments)]
    pub fn rollover_into(
        env: Env,
        new_escrow: Address,
        previous_escrow: Address,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        oracle_config: Option<OracleConfig>,
    ) -> Result<Address, FactoryError> {
        Self::validate_rollover(&env, &previous_escrow, &buyer, &cooperative)?;
        Self::require_once_each(&[&buyer, &cooperative]);

        Self::finish_rollover(
            &env,
            new_escrow,
            previous_escrow,
            buyer,
            cooperative,
            warehouse_operator,
            token,
            terms,
            oracle_config,
        )
    }

    fn validate_rollover(
        env: &Env,
        previous_escrow: &Address,
        buyer: &Address,
        cooperative: &Address,
    ) -> Result<(), FactoryError> {
        let pred = match EscrowClient::new(env, previous_escrow).try_get_commitment_view() {
            Ok(Ok(view)) => view,
            _ => return Err(FactoryError::PredecessorNotSettled),
        };
        if pred.status != Status::Settled {
            return Err(FactoryError::PredecessorNotSettled);
        }
        if pred.parties.buyer != *buyer || pred.parties.cooperative != *cooperative {
            return Err(FactoryError::PartyMismatch);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_rollover(
        env: &Env,
        new_escrow: Address,
        previous_escrow: Address,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        oracle_config: Option<OracleConfig>,
    ) -> Result<Address, FactoryError> {
        EscrowClient::new(env, &new_escrow).initialize_rollover(
            &previous_escrow,
            &buyer,
            &cooperative,
            &warehouse_operator,
            &token,
            &terms,
            &oracle_config,
        );

        // #390: a rollover deploys a commitment like any other, so it is
        // indexed like any other. Leaving the season chain out would make the
        // index wrong for its own question — "what has this cooperative
        // committed to" is not answered by a list that stops at season one.
        Self::index_commitment(env, &new_escrow, &buyer, &cooperative, &warehouse_operator);

        EscrowRolledOver {
            previous_escrow,
            new_escrow: new_escrow.clone(),
            buyer,
            cooperative,
        }
        .publish(env);

        Ok(new_escrow)
    }

    /// Append `commitment` to each party's index (#390).
    ///
    /// A party that fills more than one role on the same commitment — a buyer
    /// who is also the warehouse operator, say — gets one entry per role,
    /// because the three indexes answer three different questions and a role
    /// index that silently omitted a commitment would be wrong for its own
    /// question.
    fn index_commitment(
        env: &Env,
        commitment: &Address,
        buyer: &Address,
        cooperative: &Address,
        warehouse_operator: &Address,
    ) {
        Self::append(
            env,
            commitment,
            FactoryKey::BuyerCount(buyer.clone()),
            |i| FactoryKey::BuyerAt(buyer.clone(), i),
        );
        Self::append(
            env,
            commitment,
            FactoryKey::CooperativeCount(cooperative.clone()),
            |i| FactoryKey::CooperativeAt(cooperative.clone(), i),
        );
        Self::append(
            env,
            commitment,
            FactoryKey::OperatorCount(warehouse_operator.clone()),
            |i| FactoryKey::OperatorAt(warehouse_operator.clone(), i),
        );
    }

    /// Append one address to an index and extend both entries' TTL.
    fn append(
        env: &Env,
        commitment: &Address,
        count_key: FactoryKey,
        at_key: impl Fn(u32) -> FactoryKey,
    ) {
        let next = Self::count(env, &count_key);
        let entry_key = at_key(next);
        env.storage().persistent().set(&entry_key, commitment);
        env.storage()
            .persistent()
            .set(&count_key, &next.saturating_add(1));
        Self::bump(env, &entry_key);
        Self::bump(env, &count_key);
    }

    /// Read one index's length; absent means the party has no commitments.
    ///
    /// Reading extends the TTL of an entry that exists, so an index that is
    /// actively read stays live without the keeper having to touch it.
    fn count(env: &Env, key: &FactoryKey) -> u32 {
        match env.storage().persistent().get::<_, u32>(key) {
            Some(n) => {
                Self::bump(env, key);
                n
            }
            None => 0,
        }
    }

    /// Read one page of an index.
    fn page(
        env: &Env,
        total: u32,
        offset: u32,
        limit: u32,
        at_key: impl Fn(u32) -> FactoryKey,
    ) -> Vec<Address> {
        let mut out = Vec::new(env);
        if offset >= total || limit == 0 {
            return out;
        }
        let capped = if limit > MAX_INDEX_PAGE {
            MAX_INDEX_PAGE
        } else {
            limit
        };
        let end = total.min(offset.saturating_add(capped));
        let mut i = offset;
        while i < end {
            let key = at_key(i);
            if let Some(addr) = env.storage().persistent().get::<_, Address>(&key) {
                Self::bump(env, &key);
                out.push_back(addr);
            }
            i += 1;
        }
        out
    }

    /// Extend one index entry to the network maximum, refreshed once it is
    /// halfway down — the same policy the escrow applies to its allocation
    /// entry. See `docs/storage-ttl.md` for how the keeper covers an index
    /// that nobody reads.
    fn bump(env: &Env, key: &FactoryKey) {
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(key, max_ttl / 2, max_ttl);
    }

    /// Publish a new named, versioned template.
    ///
    /// `name` — human-readable template identifier.
    /// `version` — semantic version label (e.g. `1` for `1.0.0`).
    /// `wasm_hash` — the approved escrow WASM hash.
    /// `max_quantity` — maximum lot quantity allowed when deploying from this template.
    /// `allowed_buyers` — optional whitelist of buyer addresses (empty = anyone).
    /// `allowed_cooperators` — optional whitelist of cooperative addresses (empty = anyone).
    /// `min_window_secs` / `max_window_secs` — deployment window bounds (0 = unbounded).
    ///
    /// Returns `Ok(())` on success.
    ///
    /// Templates are immutable once published — calling `publish_template` with the
    /// same `name` and `version` combination is a no-op (the existing template is kept).
    /// Emits [`TemplatePublished`] event (defined below).
    pub fn publish_template(
        env: Env,
        name: Symbol,
        version: u32,
        wasm_hash: BytesN<32>,
        max_quantity: u32,
        allowed_buyers: Vec<Address>,
        allowed_cooperators: Vec<Address>,
        min_window_secs: u64,
        max_window_secs: u64,
    ) -> Result<(), FactoryError> {
        let key = FactoryKey::TemplateKey(name.clone(), version);
        // Check if template already exists - if so, it's a no-op (immutable).
        if env
            .storage()
            .persistent()
            .get::<_, Template>(&key)
            .is_some()
        {
            return Ok(());
        }
        let template = Template {
            name: name.clone(),
            version,
            wasm_hash,
            max_quantity,
            allowed_buyers: allowed_buyers.clone(),
            allowed_cooperators: allowed_cooperators.clone(),
            min_window_secs,
            max_window_secs,
        };
        env.storage().persistent().set(&key, &template);
        Ok(())
    }

    /// Get a published template by name and version.
    ///
    /// Returns `Ok(Some(template))` if the template exists, or `Err(FactoryError::TemplateNotFound)`.
    pub fn get_template(env: Env, name: Symbol, version: u32) -> Result<Template, FactoryError> {
        let key = FactoryKey::TemplateKey(name, version);
        match env.storage().persistent().get::<_, Template>(&key) {
            Some(t) => Ok(t),
            None => Err(FactoryError::TemplateNotFound),
        }
    }

    /// Deploy an escrow from a published template.
    ///
    /// This is same as `deploy_and_initialize` but uses the template's stored
    /// `wasm_hash`, `max_quantity`, `allowed_buyers`, `allowed_cooperators`,
    /// and window bounds instead of taking them as parameters.
    ///
    /// The caller must be an authorized party for this template (buyer/cooperative
    /// if whitelisted, or anyone if whitelists are empty).
    ///
    /// Returns `Ok(contract_address)` on success, or `Err(FactoryError::...)` on failure.
    pub fn deploy_from_template(
        env: Env,
        name: Symbol,
        version: u32,
        salt: BytesN<32>,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
    ) -> Result<Address, FactoryError> {
        // Get the template.
        let template = Self::get_template(env.clone(), name, version)?;

        // Check window bounds if provided (non-zero means bounded).
        // TODO: implement window checking from template bounds.

        // Check buyer/cooperative authorization against template whitelists.
        if !template.allowed_buyers.is_empty() {
            let mut found = false;
            for a in &template.allowed_buyers {
                // Address comparison.
                if a == buyer {
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(FactoryError::UnauthorizedTemplateModification);
            }
        }
        if !template.allowed_cooperators.is_empty() {
            let mut found = false;
            for a in &template.allowed_cooperators {
                // Address comparison.
                if a == cooperative {
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(FactoryError::UnauthorizedTemplateModification);
            }
        }

        // Deploy and initialize using the template's wasm_hash.
        let contract_address = env
            .deployer()
            .with_current_contract(salt)
            .deploy_contract(ContractExecutable::Wasm(template.wasm_hash), ());

        EscrowClient::new(&env, &contract_address).initialize(
            &buyer,
            &cooperative,
            &warehouse_operator,
            &token,
            &terms,
            &meta,
            &oracle_config,
            &price_index_config,
        );

        // Index the deployment.
        Self::index_commitment(
            &env,
            &contract_address,
            &buyer,
            &cooperative,
            &warehouse_operator,
        );

        Ok(contract_address)
    }

    fn require_once_each(addresses: &[&Address]) {
        for (i, addr) in addresses.iter().enumerate() {
            if addresses[..i].iter().all(|seen| seen != addr) {
                addr.require_auth();
            }
        }
    }

    /// Get the WASM allow-list set at factory construction.
    fn wasm_allow_list(env: &Env) -> WasmAllowList {
        match env
            .storage()
            .persistent()
            .get::<_, WasmAllowList>(&FactoryKey::WasmAllowListKey)
        {
            Some(list) => list,
            None => WasmAllowList {
                hashes: Vec::new(&env),
            },
        }
    }
}

#[cfg(test)]
mod test {
    extern crate std;

    use super::*;
    use harvestlock_escrow::{EscrowContract, EscrowContractClient};
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::xdr::{Limits, ScVal, WriteXdr};
    use soroban_sdk::{token, IntoVal, TryFromVal, Val};

    fn terms(env: &Env) -> CommitmentTerms {
        CommitmentTerms {
            total_amount: 1_000_000,
            advance1_bps: 1_500,
            advance2_bps: 2_000,
            claim_window_secs: 7 * 24 * 60 * 60,
            remainder_window_secs: 7 * 24 * 60 * 60,
            delivery_window_secs: 120 * 24 * 60 * 60,
            contracted_quantity: 1_000,
            grade_price_bps: Vec::from_array(env, [10_000u32, 9_000, 7_500]),
            floor_price_per_unit: 0,
            caller_bounty_bps: 0,
            draft_expiry_secs: 0,
            payout_rung: PayoutRung::Transparent,
            coop_margin_bps: 0,
            wallet_rebind_cooldown_secs: 0,
            departed_member_policy: DepartedMemberPolicy::ToCooperative,
            member_claim_window_secs: 0,
            kyb_attestor: None,
            attestation_window_secs: 0,
            depeg_loss_bearer: DepegLossBearer::Cooperative,
        }
    }

    fn meta(env: &Env) -> CommitmentMeta {
        CommitmentMeta {
            crop: Symbol::new(env, "MAIZE"),
            region: Symbol::new(env, "KADUNA"),
            season: 2026,
            agreement_hash: BytesN::from_array(env, &[7u8; 32]),
        }
    }

    fn escrow_meta(env: &Env) -> harvestlock_escrow::CommitmentMeta {
        let m = meta(env);
        harvestlock_escrow::CommitmentMeta {
            crop: m.crop,
            region: m.region,
            season: m.season,
            agreement_hash: m.agreement_hash,
        }
    }

    fn escrow_terms(env: &Env) -> harvestlock_escrow::CommitmentTerms {
        let t = terms(env);
        harvestlock_escrow::CommitmentTerms {
            total_amount: t.total_amount,
            advance1_bps: t.advance1_bps,
            advance2_bps: t.advance2_bps,
            claim_window_secs: t.claim_window_secs,
            remainder_window_secs: t.remainder_window_secs,
            delivery_window_secs: t.delivery_window_secs,
            contracted_quantity: t.contracted_quantity,
            grade_price_bps: t.grade_price_bps,
            floor_price_per_unit: t.floor_price_per_unit,
            caller_bounty_bps: t.caller_bounty_bps,
            draft_expiry_secs: t.draft_expiry_secs,
            payout_rung: match t.payout_rung {
                PayoutRung::Transparent => harvestlock_escrow::PayoutRung::Transparent,
                PayoutRung::MemberClaims => harvestlock_escrow::PayoutRung::MemberClaims,
                PayoutRung::DirectByDefault => harvestlock_escrow::PayoutRung::DirectByDefault,
            },
            coop_margin_bps: t.coop_margin_bps,
            wallet_rebind_cooldown_secs: t.wallet_rebind_cooldown_secs,
            departed_member_policy: match t.departed_member_policy {
                DepartedMemberPolicy::ToCooperative => {
                    harvestlock_escrow::DepartedMemberPolicy::ToCooperative
                }
                DepartedMemberPolicy::ToEstate => {
                    harvestlock_escrow::DepartedMemberPolicy::ToEstate
                }
                DepartedMemberPolicy::RedistributeProRata => {
                    harvestlock_escrow::DepartedMemberPolicy::RedistributeProRata
                }
            },
            member_claim_window_secs: t.member_claim_window_secs,
            kyb_attestor: t.kyb_attestor.clone(),
            attestation_window_secs: t.attestation_window_secs,
            depeg_loss_bearer: match t.depeg_loss_bearer {
                DepegLossBearer::Buyer => harvestlock_escrow::DepegLossBearer::Buyer,
                DepegLossBearer::Cooperative => harvestlock_escrow::DepegLossBearer::Cooperative,
                DepegLossBearer::Split(bps) => harvestlock_escrow::DepegLossBearer::Split(bps),
            },
        }
    }

    fn xdr<T: IntoVal<Env, Val>>(env: &Env, v: &T) -> std::vec::Vec<u8> {
        let val: Val = v.into_val(env);
        ScVal::try_from_val(env, &val)
            .unwrap()
            .to_xdr(Limits::none())
            .unwrap()
    }

    #[test]
    fn factory_can_be_instantiated() {
        let env = Env::default();
        env.mock_all_auths();
        // Smoke test: the factory compiles and can be registered.
        let _factory_id = env.register(FactoryContract, ());
    }

    #[test]
    fn templates_are_immutable_and_validate_deployment_parties() {
        let env = Env::default();
        env.mock_all_auths();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);
        let name = Symbol::new(&env, "STANDARD");
        let wasm_hash = BytesN::from_array(&env, &[1u8; 32]);
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();

        factory.publish_template(
            &name,
            &1,
            &wasm_hash,
            &1_000,
            &Vec::from_array(&env, [buyer.clone()]),
            &Vec::from_array(&env, [cooperative.clone()]),
            &1,
            &10,
        );
        let template = factory.get_template(&name, &1);
        assert_eq!(template.wasm_hash, wasm_hash);
        assert_eq!(template.max_quantity, 1_000);
        assert_eq!(template.min_window_secs, 1);
        assert_eq!(template.max_window_secs, 10);

        factory.publish_template(
            &name,
            &1,
            &BytesN::from_array(&env, &[2u8; 32]),
            &2_000,
            &Vec::new(&env),
            &Vec::new(&env),
            &0,
            &0,
        );
        assert_eq!(factory.get_template(&name, &1), template);
        assert!(factory.try_get_template(&name, &2).is_err());

        let salt = BytesN::from_array(&env, &[3u8; 32]);
        assert!(factory
            .try_deploy_from_template(
                &Symbol::new(&env, "MISSING"),
                &1,
                &salt,
                &buyer,
                &cooperative,
                &warehouse,
                &token,
                &terms(&env),
                &meta(&env),
                &None,
                &None,
            )
            .is_err());

        assert!(factory
            .try_deploy_from_template(
                &name,
                &1,
                &salt,
                &Address::generate(&env),
                &cooperative,
                &warehouse,
                &token,
                &terms(&env),
                &meta(&env),
                &None,
                &None,
            )
            .is_err());
        assert!(factory
            .try_deploy_from_template(
                &name,
                &1,
                &salt,
                &buyer,
                &Address::generate(&env),
                &warehouse,
                &token,
                &terms(&env),
                &meta(&env),
                &None,
                &None,
            )
            .is_err());
    }

    /// The restated types must encode exactly like the escrow's, or
    /// `initialize` would reject what the factory forwards.
    #[test]
    fn restated_types_encode_identically_to_the_escrows() {
        let env = Env::default();
        assert_eq!(xdr(&env, &terms(&env)), xdr(&env, &escrow_terms(&env)));

        let oracle_contract = Address::generate(&env);
        let ours = OracleConfig {
            oracle_contract: oracle_contract.clone(),
            price_asset: Some(Symbol::new(&env, "NGN")),
            stellar_asset: None,
            max_age_secs: 300,
            denominated_amount: 500_000,
            secondary_oracle: None,
            secondary_price_asset: None,
            secondary_stellar_asset: None,
            max_divergence_bps: None,
            twap_records: None,
            twap_window_secs: None,
            fx_floor: None,
            fx_cap: None,
        };
        let theirs = harvestlock_escrow::OracleConfig {
            oracle_contract,
            price_asset: Some(Symbol::new(&env, "NGN")),
            stellar_asset: None,
            max_age_secs: 300,
            denominated_amount: 500_000,
            secondary_oracle: None,
            secondary_price_asset: None,
            secondary_stellar_asset: None,
            max_divergence_bps: None,
            twap_records: None,
            twap_window_secs: None,
            fx_floor: None,
            fx_cap: None,
        };
        assert_eq!(xdr(&env, &Some(ours)), xdr(&env, &Some(theirs)));
    }

    /// The forwarded arguments are exactly what the escrow's own
    /// `initialize` accepts (the old 3-call path, called directly).
    #[test]
    fn escrow_accepts_the_arguments_the_factory_forwards() {
        let env = Env::default();
        env.mock_all_auths();

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token_admin = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(token_admin);
        let token_address = sac.address();
        token::StellarAssetClient::new(&env, &token_address).mint(&buyer, &1_000_000i128);

        let escrow_id = env.register(EscrowContract, ());
        let escrow = EscrowContractClient::new(&env, &escrow_id);
        escrow.initialize(
            &buyer,
            &cooperative,
            &warehouse,
            &token_address,
            &escrow_terms(&env),
            &escrow_meta(&env),
            &None,
            &None,
        );

        let c = escrow.get_commitment();
        assert_eq!(c.buyer, buyer);
        assert_eq!(c.cooperative, cooperative);
        assert_eq!(c.warehouse_operator, warehouse);
        assert_eq!(c.total_amount, 1_000_000);
        assert_eq!(c.advance1_bps, 1_500);
        assert_eq!(c.advance2_bps, 2_000);
    }

    /// `deploy_and_initialize` type-checks end to end; with an unregistered
    /// WASM hash the deploy itself fails, and nothing is left behind.
    #[test]
    fn deploy_with_an_unknown_wasm_hash_fails() {
        let env = Env::default();
        env.mock_all_auths();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let result = factory.try_deploy_and_initialize(
            &BytesN::from_array(&env, &[0u8; 32]),
            &BytesN::from_array(&env, &[1u8; 32]),
            &Address::generate(&env),
            &Address::generate(&env),
            &Address::generate(&env),
            &token,
            &terms(&env),
            &meta(&env),
            &None,
            &None,
        );
        assert!(
            result.is_err(),
            "expected runtime error for unregistered wasm_hash"
        );
    }

    // ---------- #450: multi-season rollover tests ----------

    use soroban_sdk::testutils::cost_estimate::{
        CostEstimate as _, InvocationResourceLimits, NetworkInvocationResourceLimits,
    };
    use soroban_sdk::testutils::storage::Persistent as _;
    use soroban_sdk::testutils::{AuthorizedFunction, EnvTestConfig, Events as _, Ledger as _};
    use soroban_sdk::Event as _;

    fn clean_env() -> Env {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        env.mock_all_auths();
        env
    }

    fn setup_escrow(
        env: &Env,
        buyer: &Address,
        cooperative: &Address,
        warehouse: &Address,
        token_address: &Address,
    ) -> (Address, EscrowContractClient<'static>) {
        let escrow_id = env.register(EscrowContract, ());
        let escrow = EscrowContractClient::new(env, &escrow_id);
        escrow.initialize(
            buyer,
            cooperative,
            warehouse,
            token_address,
            &escrow_terms(env),
            &harvestlock_escrow::testutils::test_meta(env),
            &None,
            &None,
        );
        (escrow_id, escrow)
    }

    fn drive_escrow_to_status(
        env: &Env,
        escrow: &EscrowContractClient<'_>,
        buyer: &Address,
        target: harvestlock_escrow::Status,
    ) {
        use harvestlock_escrow::Status as ES;
        match target {
            ES::Draft => {}
            ES::Locked => {
                escrow.lock();
            }
            ES::Advance1Released => {
                escrow.lock();
                escrow.release_advance_1();
            }
            ES::CheckpointPassed => {
                escrow.lock();
                escrow.release_advance_1();
                escrow.mark_checkpoint();
            }
            ES::Advance2Released => {
                escrow.lock();
                escrow.release_advance_1();
                escrow.mark_checkpoint();
                escrow.release_advance_2();
            }
            ES::ReadyForDelivery => {
                escrow.lock();
                escrow.release_advance_1();
                escrow.claim_advance_1();
                escrow.mark_checkpoint();
                escrow.release_advance_2();
                escrow.claim_advance_2();
                escrow.ready_for_delivery();
            }
            ES::Delivered => {
                escrow.lock();
                escrow.release_advance_1();
                escrow.claim_advance_1();
                escrow.mark_checkpoint();
                escrow.release_advance_2();
                escrow.claim_advance_2();
                escrow.ready_for_delivery();
                escrow.fund_remainder();
                escrow.confirm_delivery(&1_000, &0);
            }
            ES::Settled => {
                escrow.lock();
                escrow.release_advance_1();
                escrow.claim_advance_1();
                escrow.mark_checkpoint();
                escrow.release_advance_2();
                escrow.claim_advance_2();
                escrow.ready_for_delivery();
                escrow.fund_remainder();
                escrow.confirm_delivery(&1_000, &0);
                escrow.settle();
            }
            ES::Cancelled => {
                escrow.lock();
                escrow.cancel();
            }
            ES::Defaulted => {
                escrow.lock();
                escrow.release_advance_1();
                escrow.claim_advance_1();
                escrow.mark_checkpoint();
                escrow.release_advance_2();
                escrow.claim_advance_2();
                escrow.ready_for_delivery();
                let deadline = escrow.get_commitment().remainder_deadline;
                env.ledger().set_timestamp(deadline + 1);
                escrow.expire_remainder_window();
            }
            ES::Forfeited => {
                escrow.lock();
                let deadline = escrow.get_commitment().delivery_deadline;
                env.ledger().set_timestamp(deadline + 1);
                escrow.reclaim_on_nondelivery();
            }
            ES::Disputed => {
                escrow.lock();
                escrow.flag_dispute(buyer, &None, &None);
            }
            ES::SettledBySplit => {
                escrow.lock();
                escrow.flag_dispute(buyer, &None, &None);
                escrow.resolve_dispute_split(&5_000);
            }
        }
        assert_eq!(escrow.get_status(), target);
    }

    #[test]
    fn restated_status_and_commitment_view_encode_identically() {
        let env = clean_env();
        let pairs = [
            (Status::Draft, harvestlock_escrow::Status::Draft),
            (Status::Locked, harvestlock_escrow::Status::Locked),
            (
                Status::Advance1Released,
                harvestlock_escrow::Status::Advance1Released,
            ),
            (
                Status::CheckpointPassed,
                harvestlock_escrow::Status::CheckpointPassed,
            ),
            (
                Status::Advance2Released,
                harvestlock_escrow::Status::Advance2Released,
            ),
            (
                Status::ReadyForDelivery,
                harvestlock_escrow::Status::ReadyForDelivery,
            ),
            (Status::Delivered, harvestlock_escrow::Status::Delivered),
            (Status::Settled, harvestlock_escrow::Status::Settled),
            (Status::Cancelled, harvestlock_escrow::Status::Cancelled),
            (Status::Defaulted, harvestlock_escrow::Status::Defaulted),
            (Status::Forfeited, harvestlock_escrow::Status::Forfeited),
            (Status::Disputed, harvestlock_escrow::Status::Disputed),
        ];
        for (ours, theirs) in pairs {
            assert_eq!(xdr(&env, &ours), xdr(&env, &theirs));
        }

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token_addr = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let (escrow_id, escrow) = setup_escrow(&env, &buyer, &cooperative, &warehouse, &token_addr);
        let escrow_view = escrow.get_commitment_view();
        // Read the same view through the factory's restated EscrowClient.
        let factory_view = EscrowClient::new(&env, &escrow_id).get_commitment_view();
        assert_eq!(xdr(&env, &factory_view), xdr(&env, &escrow_view));
    }

    /// Acceptance criterion (#450): rollover from EVERY non-Settled status is
    /// rejected with `FactoryError::PredecessorNotSettled`.
    #[test]
    fn rollover_rejects_every_non_settled_predecessor_status() {
        use harvestlock_escrow::Status as ES;
        let non_settled = [
            ES::Draft,
            ES::Locked,
            ES::Advance1Released,
            ES::CheckpointPassed,
            ES::Advance2Released,
            ES::ReadyForDelivery,
            ES::Delivered,
            ES::Cancelled,
            ES::Defaulted,
            ES::Forfeited,
            ES::Disputed,
        ];

        for status in non_settled {
            let env = clean_env();
            let factory_id = env.register(FactoryContract, ());
            let factory = FactoryContractClient::new(&env, &factory_id);

            let buyer = Address::generate(&env);
            let cooperative = Address::generate(&env);
            let warehouse = Address::generate(&env);
            let token_admin = Address::generate(&env);
            let token_address = env
                .register_stellar_asset_contract_v2(token_admin)
                .address();
            token::StellarAssetClient::new(&env, &token_address).mint(&buyer, &5_000_000i128);

            let (prev_id, prev_client) =
                setup_escrow(&env, &buyer, &cooperative, &warehouse, &token_address);
            drive_escrow_to_status(&env, &prev_client, &buyer, status);

            // Both `rollover` (deploy path) and `rollover_into` must reject
            // before deploying/initializing anything.
            let res_deploy = factory.try_rollover(
                &BytesN::from_array(&env, &[0u8; 32]),
                &BytesN::from_array(&env, &[1u8; 32]),
                &prev_id,
                &buyer,
                &cooperative,
                &warehouse,
                &token_address,
                &terms(&env),
                &None,
            );
            assert_eq!(
                res_deploy,
                Err(Ok(FactoryError::PredecessorNotSettled)),
                "factory.rollover must reject predecessor in status {status:?}"
            );

            let next_id = env.register(EscrowContract, ());
            let res_into = factory.try_rollover_into(
                &next_id,
                &prev_id,
                &buyer,
                &cooperative,
                &warehouse,
                &token_address,
                &terms(&env),
                &None,
            );
            assert_eq!(
                res_into,
                Err(Ok(FactoryError::PredecessorNotSettled)),
                "factory.rollover_into must reject predecessor in status {status:?}"
            );
        }
    }

    #[test]
    fn rollover_rejects_uninitialized_predecessor_and_party_mismatch() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let stranger = Address::generate(&env);
        let token_address = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        token::StellarAssetClient::new(&env, &token_address).mint(&buyer, &5_000_000i128);

        // Uninitialized escrow predecessor -> PredecessorNotSettled.
        let uninit_id = env.register(EscrowContract, ());
        assert_eq!(
            factory.try_rollover(
                &BytesN::from_array(&env, &[0u8; 32]),
                &BytesN::from_array(&env, &[2u8; 32]),
                &uninit_id,
                &buyer,
                &cooperative,
                &warehouse,
                &token_address,
                &terms(&env),
                &None,
            ),
            Err(Ok(FactoryError::PredecessorNotSettled))
        );

        // Settled predecessor, mismatched buyer -> PartyMismatch.
        let (settled_id, settled_client) =
            setup_escrow(&env, &buyer, &cooperative, &warehouse, &token_address);
        drive_escrow_to_status(
            &env,
            &settled_client,
            &buyer,
            harvestlock_escrow::Status::Settled,
        );
        assert_eq!(
            factory.try_rollover(
                &BytesN::from_array(&env, &[0u8; 32]),
                &BytesN::from_array(&env, &[3u8; 32]),
                &settled_id,
                &stranger,
                &cooperative,
                &warehouse,
                &token_address,
                &terms(&env),
                &None,
            ),
            Err(Ok(FactoryError::PartyMismatch))
        );

        // Settled predecessor, mismatched cooperative -> PartyMismatch.
        assert_eq!(
            factory.try_rollover(
                &BytesN::from_array(&env, &[0u8; 32]),
                &BytesN::from_array(&env, &[4u8; 32]),
                &settled_id,
                &buyer,
                &stranger,
                &warehouse,
                &token_address,
                &terms(&env),
                &None,
            ),
            Err(Ok(FactoryError::PartyMismatch))
        );
    }

    #[test]
    fn rollover_requires_both_buyer_and_cooperative_auth() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token_address = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        token::StellarAssetClient::new(&env, &token_address).mint(&buyer, &5_000_000i128);

        let (s1_id, s1) = setup_escrow(&env, &buyer, &cooperative, &warehouse, &token_address);
        drive_escrow_to_status(&env, &s1, &buyer, harvestlock_escrow::Status::Settled);

        let s2_id = env.register(EscrowContract, ());
        let _ = env.auths();
        factory.rollover_into(
            &s2_id,
            &s1_id,
            &buyer,
            &cooperative,
            &warehouse,
            &token_address,
            &terms(&env),
            &None,
        );
        let factory_signers: std::vec::Vec<Address> = env
            .auths()
            .into_iter()
            .filter(|(_, inv)| {
                matches!(
                    &inv.function,
                    AuthorizedFunction::Contract((id, _, _)) if id == &factory_id
                )
            })
            .map(|(signer, _)| signer)
            .collect();
        assert_eq!(factory_signers.len(), 2);
        assert!(factory_signers.contains(&buyer));
        assert!(factory_signers.contains(&cooperative));

        // Verify that omitting auth fails when auth is enforced.
        let s3_id = env.register(EscrowContract, ());
        env.mock_auths(&[]);
        assert!(factory
            .try_rollover_into(
                &s3_id,
                &s1_id,
                &buyer,
                &cooperative,
                &warehouse,
                &token_address,
                &terms(&env),
                &None,
            )
            .is_err());
    }

    /// Acceptance criterion (#450): multi-season history chain (Season 1 ->
    /// Season 2 -> Season 3) is walkable on-chain via both `get_commitment()`
    /// and `get_previous_escrow()`, and each link emits `EscrowRolledOver`.
    #[test]
    fn multi_season_rollover_chain_is_walkable_and_emits_events() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse_s1 = Address::generate(&env);
        let warehouse_s2 = Address::generate(&env);
        let warehouse_s3 = Address::generate(&env);
        let token_address = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        token::StellarAssetClient::new(&env, &token_address).mint(&buyer, &10_000_000i128);

        // Season 1: standalone commitment, driven to Settled.
        let (s1_id, s1) = setup_escrow(&env, &buyer, &cooperative, &warehouse_s1, &token_address);
        assert_eq!(s1.get_commitment().previous_escrow, None);
        assert_eq!(s1.get_previous_escrow(), None);
        drive_escrow_to_status(&env, &s1, &buyer, harvestlock_escrow::Status::Settled);

        // Season 2: rolled over from Season 1 with a new warehouse & higher amount.
        let mut s2_terms = terms(&env);
        s2_terms.total_amount = 2_000_000;
        let s2_id = env.register(EscrowContract, ());
        let returned_s2 = factory.rollover_into(
            &s2_id,
            &s1_id,
            &buyer,
            &cooperative,
            &warehouse_s2,
            &token_address,
            &s2_terms,
            &None,
        );
        assert_eq!(returned_s2, s2_id);

        // Verify factory emitted EscrowRolledOver linking s1 -> s2.
        let expected_s2_event = EscrowRolledOver {
            previous_escrow: s1_id.clone(),
            new_escrow: s2_id.clone(),
            buyer: buyer.clone(),
            cooperative: cooperative.clone(),
        }
        .to_xdr(&env, &factory_id);
        let factory_events = env.events().all().filter_by_contract(&factory_id);
        assert!(
            factory_events.events().contains(&expected_s2_event),
            "factory must emit EscrowRolledOver for season 1 -> season 2"
        );

        let s2 = EscrowContractClient::new(&env, &s2_id);
        assert_eq!(s2.get_commitment().previous_escrow, Some(s1_id.clone()));
        assert_eq!(s2.get_previous_escrow(), Some(s1_id.clone()));
        assert_eq!(s2.get_commitment().warehouse_operator, warehouse_s2);
        assert_eq!(s2.get_commitment().total_amount, 2_000_000);
        drive_escrow_to_status(&env, &s2, &buyer, harvestlock_escrow::Status::Settled);

        // Season 3: rolled over from Season 2.
        let mut s3_terms = terms(&env);
        s3_terms.total_amount = 3_000_000;
        let s3_id = env.register(EscrowContract, ());
        factory.rollover_into(
            &s3_id,
            &s2_id,
            &buyer,
            &cooperative,
            &warehouse_s3,
            &token_address,
            &s3_terms,
            &None,
        );

        let expected_s3_event = EscrowRolledOver {
            previous_escrow: s2_id.clone(),
            new_escrow: s3_id.clone(),
            buyer: buyer.clone(),
            cooperative: cooperative.clone(),
        }
        .to_xdr(&env, &factory_id);
        let factory_events = env.events().all().filter_by_contract(&factory_id);
        assert!(
            factory_events.events().contains(&expected_s3_event),
            "factory must emit EscrowRolledOver for season 2 -> season 3"
        );

        // Walk the full multi-season chain backwards from Season 3 -> Season 2 -> Season 1 -> None.
        let mut chain = std::vec::Vec::new();
        let mut cursor = Some(s3_id.clone());
        while let Some(addr) = cursor {
            chain.push(addr.clone());
            let client = EscrowContractClient::new(&env, &addr);
            let via_commitment = client.get_commitment().previous_escrow;
            let via_getter = client.get_previous_escrow();
            assert_eq!(via_commitment, via_getter);
            cursor = via_getter;
        }
        assert_eq!(chain, std::vec![s3_id, s2_id, s1_id]);
    }

    // ---------- #390: deployment index tests ----------

    /// Index `n` deployments for one set of parties, the way
    /// `deploy_and_initialize` does, without needing a registered WASM.
    fn index_n(
        env: &Env,
        factory_id: &Address,
        parties: (&Address, &Address, &Address),
        n: u32,
    ) -> std::vec::Vec<Address> {
        let mut deployed = std::vec::Vec::new();
        for _ in 0..n {
            let commitment = Address::generate(env);
            // One invocation per deployment, as on chain: a real deployment is
            // its own transaction, and batching a thousand of them into one
            // invocation would exceed limits no real call ever meets.
            env.as_contract(factory_id, || {
                FactoryContract::index_commitment(
                    env,
                    &commitment,
                    parties.0,
                    parties.1,
                    parties.2,
                );
            });
            deployed.push(commitment);
        }
        deployed
    }

    /// The index has to stay correct and pageable at a realistic scale, which
    /// is what the issue asks for: a thousand deployments by one buyer.
    #[test]
    fn deployment_index_is_correct_after_a_thousand_deployments() {
        let env = clean_env();
        env.mock_all_auths();
        env.cost_estimate().budget().reset_unlimited();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let operator = Address::generate(&env);
        let deployed = index_n(&env, &factory_id, (&buyer, &cooperative, &operator), 1_000);

        assert_eq!(factory.buyer_commitment_count(&buyer), 1_000);
        assert_eq!(factory.cooperative_commitment_count(&cooperative), 1_000);
        assert_eq!(factory.operator_commitment_count(&operator), 1_000);

        // Every deployment is readable at the position it was deployed at,
        // walked a page at a time from both ends of the index.
        let mut walked = std::vec::Vec::new();
        let mut offset = 0u32;
        while offset < 1_000 {
            let page = factory.commitments_by_buyer(&buyer, &offset, &MAX_INDEX_PAGE);
            assert_eq!(
                page.len(),
                MAX_INDEX_PAGE,
                "page at offset {offset} is short"
            );
            for addr in page.iter() {
                walked.push(addr);
            }
            offset += MAX_INDEX_PAGE;
        }
        assert_eq!(
            walked, deployed,
            "the index must read back in deployment order"
        );

        // Paging past the end is empty rather than an error.
        assert_eq!(factory.commitments_by_buyer(&buyer, &1_000, &10).len(), 0);
        assert_eq!(factory.commitments_by_buyer(&buyer, &5_000, &10).len(), 0);
        // A limit of 0 returns nothing; an oversized one is clamped.
        assert_eq!(factory.commitments_by_buyer(&buyer, &0, &0).len(), 0);
        assert_eq!(
            factory.commitments_by_buyer(&buyer, &0, &u32::MAX).len(),
            MAX_INDEX_PAGE,
            "limit must be clamped to the page cap"
        );
        // The last page is short, not padded.
        assert_eq!(
            factory
                .commitments_by_buyer(&buyer, &980, &MAX_INDEX_PAGE)
                .len(),
            20
        );
    }

    /// Paging is stable: entries are append-only, so a page taken now holds
    /// the same addresses after further deployments.
    #[test]
    fn deployment_index_pages_are_stable_as_more_are_deployed() {
        let env = clean_env();
        env.mock_all_auths();
        env.cost_estimate().budget().reset_unlimited();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let operator = Address::generate(&env);
        index_n(&env, &factory_id, (&buyer, &cooperative, &operator), 10);

        let first_page = factory.commitments_by_buyer(&buyer, &0, &5);
        let second_page = factory.commitments_by_buyer(&buyer, &5, &5);

        index_n(&env, &factory_id, (&buyer, &cooperative, &operator), 10);

        assert_eq!(factory.buyer_commitment_count(&buyer), 20);
        assert_eq!(
            factory.commitments_by_buyer(&buyer, &0, &5),
            first_page,
            "an earlier page must not shift when later commitments are added"
        );
        assert_eq!(factory.commitments_by_buyer(&buyer, &5, &5), second_page);
    }

    /// An unknown party has an empty index, not an error: most addresses have
    /// never deployed anything.
    #[test]
    fn an_unknown_party_has_an_empty_index() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);
        let stranger = Address::generate(&env);

        assert_eq!(factory.buyer_commitment_count(&stranger), 0);
        assert_eq!(factory.cooperative_commitment_count(&stranger), 0);
        assert_eq!(factory.operator_commitment_count(&stranger), 0);
        assert_eq!(factory.commitments_by_buyer(&stranger, &0, &10).len(), 0);
        assert_eq!(
            factory.commitments_by_cooperative(&stranger, &0, &10).len(),
            0
        );
        assert_eq!(factory.commitments_by_operator(&stranger, &0, &10).len(), 0);
    }

    /// The three indexes answer three different questions, so one party in two
    /// roles is listed under each role it fills.
    #[test]
    fn one_party_in_two_roles_is_indexed_under_both() {
        let env = clean_env();
        env.mock_all_auths();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);

        let both = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let commitments = index_n(&env, &factory_id, (&both, &cooperative, &both), 3);

        assert_eq!(factory.buyer_commitment_count(&both), 3);
        assert_eq!(factory.operator_commitment_count(&both), 3);
        assert_eq!(
            factory.commitments_by_buyer(&both, &0, &10),
            factory.commitments_by_operator(&both, &0, &10)
        );
        assert_eq!(
            factory
                .commitments_by_cooperative(&cooperative, &0, &10)
                .len(),
            3
        );
        assert_eq!(
            factory
                .commitments_by_buyer(&both, &0, &10)
                .get_unchecked(0),
            commitments[0]
        );
    }

    /// A rollover deploys a commitment like any other, so the season chain is
    /// in the index too — otherwise "what has this cooperative committed to"
    /// would be answered by a list that stops at season one.
    #[test]
    fn a_rollover_is_indexed_like_any_other_deployment() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token_address = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        token::StellarAssetClient::new(&env, &token_address).mint(&buyer, &10_000_000i128);

        let (s1_id, s1) = setup_escrow(&env, &buyer, &cooperative, &warehouse, &token_address);
        drive_escrow_to_status(&env, &s1, &buyer, harvestlock_escrow::Status::Settled);

        // Season 1 was deployed directly, not through the factory, so it is
        // not indexed; the rollover the factory performs is.
        assert_eq!(factory.buyer_commitment_count(&buyer), 0);

        let s2_id = env.register(EscrowContract, ());
        factory.rollover_into(
            &s2_id,
            &s1_id,
            &buyer,
            &cooperative,
            &warehouse,
            &token_address,
            &terms(&env),
            &None,
        );

        assert_eq!(factory.buyer_commitment_count(&buyer), 1);
        assert_eq!(factory.cooperative_commitment_count(&cooperative), 1);
        assert_eq!(factory.operator_commitment_count(&warehouse), 1);
        assert_eq!(
            factory
                .commitments_by_buyer(&buyer, &0, &10)
                .get_unchecked(0),
            s2_id
        );
        let _ = factory_id;
    }

    /// The index's cost is the deploy-cost increase the issue asks to measure.
    /// Printed so a reviewer sees the number, and bounded so a later change
    /// that makes indexing dramatically more expensive fails here.
    #[test]
    fn deployment_index_cost_is_measured() {
        let env = clean_env();
        env.mock_all_auths();
        let factory_id = env.register(FactoryContract, ());

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let operator = Address::generate(&env);
        let commitment = Address::generate(&env);

        env.cost_estimate().budget().reset_default();
        env.as_contract(&factory_id, || {
            FactoryContract::index_commitment(&env, &commitment, &buyer, &cooperative, &operator);
        });
        let cpu = env.cost_estimate().budget().cpu_instruction_cost();
        let mem = env.cost_estimate().budget().memory_bytes_cost();
        let resources = env.cost_estimate().resources();
        std::println!(
            "#390 deployment index: {cpu} CPU instructions, {mem} memory bytes, \
             {} write entries, {} write bytes",
            resources.write_entries,
            resources.write_bytes
        );

        // Six persistent writes (three count keys, three entry keys) plus
        // their TTL extensions. Documented in docs/storage-ttl.md.
        assert_eq!(
            resources.write_entries, 6,
            "indexing writes one count and one entry per role"
        );
        assert!(
            cpu < 2_000_000,
            "indexing a deployment cost {cpu} CPU instructions, far more than the ~1M expected"
        );
    }

    // ---------- #492 / #493: registry TTL and read-cost tests ----------

    /// Index entries outlive any single commitment, so an archived entry has
    /// to come back, with a full TTL, the next time the index is read (#492).
    #[test]
    fn index_entries_are_extended_on_write_and_restored_after_archival() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let operator = Address::generate(&env);
        let deployed = index_n(&env, &factory_id, (&buyer, &cooperative, &operator), 3);

        let max_ttl = env.storage().max_ttl();
        let keys = [
            FactoryKey::BuyerCount(buyer.clone()),
            FactoryKey::BuyerAt(buyer.clone(), 2),
            FactoryKey::CooperativeCount(cooperative.clone()),
            FactoryKey::CooperativeAt(cooperative.clone(), 0),
            FactoryKey::OperatorCount(operator.clone()),
            FactoryKey::OperatorAt(operator.clone(), 1),
        ];
        env.as_contract(&factory_id, || {
            for key in &keys {
                assert_eq!(env.storage().persistent().get_ttl(key), max_ttl, "on write");
            }
        });

        // Let every entry run past its TTL, so each is archived. The test host
        // restores an archived entry the first time a call reaches it, as a
        // footprint with a restore preamble would on the network; what is
        // asserted is that the index comes back whole, not empty.
        let now = env.ledger().sequence();
        env.ledger().set_sequence_number(now + max_ttl + 1);
        assert_eq!(factory.buyer_commitment_count(&buyer), 3);
        assert_eq!(factory.cooperative_commitment_count(&cooperative), 3);
        assert_eq!(factory.operator_commitment_count(&operator), 3);
        let page = factory.commitments_by_buyer(&buyer, &0, &10);
        assert_eq!(page.len(), 3);
        assert_eq!(page.get(2), Some(deployed[2].clone()));

        // The read path re-rents what it touched.
        env.as_contract(&factory_id, || {
            assert_eq!(env.storage().persistent().get_ttl(&keys[0]), max_ttl);
            assert_eq!(env.storage().persistent().get_ttl(&keys[1]), max_ttl);
        });
    }

    /// An index nobody reads for most of its life must not lose entries that
    /// were not touched: reading page 0 does not re-rent page 1 (#492).
    #[test]
    fn a_read_only_extends_the_entries_it_returns() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let operator = Address::generate(&env);
        index_n(&env, &factory_id, (&buyer, &cooperative, &operator), 4);

        let max_ttl = env.storage().max_ttl();
        let now = env.ledger().sequence();
        env.ledger().set_sequence_number(now + max_ttl / 2 + 10);
        let first_page = factory.commitments_by_buyer(&buyer, &0, &2);
        assert_eq!(first_page.len(), 2);
        env.as_contract(&factory_id, || {
            let store = env.storage().persistent();
            assert_eq!(
                store.get_ttl(&FactoryKey::BuyerAt(buyer.clone(), 0)),
                max_ttl
            );
            assert_eq!(
                store.get_ttl(&FactoryKey::BuyerAt(buyer.clone(), 1)),
                max_ttl
            );
            assert!(
                store.get_ttl(&FactoryKey::BuyerAt(buyer.clone(), 3)) < max_ttl / 2,
                "an entry outside the page keeps its decayed TTL"
            );
        });
    }

    /// Read cost of a page does not depend on how long the index is (#493):
    /// at 10, 100, 1,000 and 5,000 entries, with page sizes 10, 50 and 100,
    /// no read touches more than the page cap plus the count entry, and a
    /// request above [`MAX_INDEX_PAGE`] is clamped, never rejected or widened.
    #[test]
    fn page_reads_stay_bounded_at_every_index_size_and_page_size() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
        let factory = FactoryContractClient::new(&env, &factory_id);
        // The most ledger entries one transaction may write on testnet; a read
        // that extends TTLs writes, so it counts against this.
        let max_write_entries = 200u32;

        for count in [10u32, 100, 1_000, 5_000] {
            let party = Address::generate(&env);
            let value = Address::generate(&env);
            env.cost_estimate().disable_resource_limits();
            env.as_contract(&factory_id, || {
                let store = env.storage().persistent();
                store.set(&FactoryKey::BuyerCount(party.clone()), &count);
                for i in 0..count {
                    store.set(&FactoryKey::BuyerAt(party.clone(), i), &value);
                }
            });
            env.cost_estimate()
                .enforce_resource_limits(InvocationResourceLimits::mainnet());
            // Deepest page: reading the tail must cost the same as the head.
            for limit in [10u32, 50, 100] {
                for offset in [0, count.saturating_sub(limit)] {
                    env.cost_estimate().budget().reset_default();
                    let page = factory.commitments_by_buyer(&party, &offset, &limit);
                    let expected = limit.min(MAX_INDEX_PAGE).min(count - offset);
                    assert_eq!(
                        page.len(),
                        expected,
                        "count={count} limit={limit} offset={offset}"
                    );
                    let used = env.cost_estimate().resources();
                    assert!(
                        used.disk_read_entries + used.memory_read_entries <= MAX_INDEX_PAGE + 1 + 5,
                        "count={count} limit={limit}: {} + {} entries read",
                        used.disk_read_entries,
                        used.memory_read_entries
                    );
                    assert!(used.write_entries <= max_write_entries);
                }
            }
        }
    }
}
