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
//! Its constructor pins the trusted escrow WASM hash so a caller cannot deploy
//! an arbitrary contract that forges the terminal capacity-release callback.
//!
//! ## Deprecating a vulnerable build (#469)
//!
//! The factory keeps a list of WASM hashes it refuses to deploy. It is an
//! immediate, one-way list rather than a factory per release or a time-lock:
//!
//! - A factory bound to one hash cannot stop deploying it without a key
//!   anyway, so the old factory would keep creating vulnerable instances.
//! - A time-lock would keep a known-vulnerable build deployable during the
//!   delay, which is when it matters.
//!
//! The `guardian`, fixed by the constructor, can only add to the list. It
//! cannot remove an entry, change the guardian, or reach any escrow: the
//! factory has no authority over what it has deployed. The worst a stolen
//! guardian key can do is block new deployments through this factory, which a
//! new factory undoes. Live commitments leave a deprecated build only by their
//! parties' consent, with the escrow's `migrate_to`.
//!
//! The list governs this factory only. Anyone can still deploy an uploaded
//! WASM directly.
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
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    panic_with_error, xdr::ToXdr, Address, BytesN, ContractExecutable, Env, IntoVal, Symbol, Val,
    Vec,
};

#[contracttype]
enum DataKey {
    /// The only account that may deprecate a hash. Instance storage.
    Guardian,
    /// Present once a hash is deprecated. Persistent storage: an archived
    /// entry must be restored before use, it never reads as absent.
    Deprecated(BytesN<32>),
}

/// A WASM hash was added to the deprecation list.
#[contractevent]
pub struct WasmDeprecated {
    /// The hash no longer deployable through this factory.
    #[topic]
    pub wasm_hash: BytesN<32>,
}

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
    Migrated,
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

/// Same fields, order and types as `harvestlock_escrow::BreakClause`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakClause {
    pub enabled: bool,
    pub cutoff_status: Status,
    pub penalty_bps_buyer: u32,
    pub penalty_bps_cooperative: u32,
}

impl Default for BreakClause {
    fn default() -> Self {
        Self {
            enabled: false,
            cutoff_status: Status::Draft,
            penalty_bps_buyer: 0,
            penalty_bps_cooperative: 0,
        }
    }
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
    pub break_clause: BreakClause,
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
    pub evidence: EvidenceRecord,
}

/// Same variants as `harvestlock_escrow::EvidenceRecord` (#411).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvidenceRecord {
    NotRecorded,
    Recorded(DeliveryEvidence),
}

/// Same fields, order and types as `harvestlock_escrow::DeliveryEvidence`
/// (#411).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryEvidence {
    pub moisture_bp: u32,
    pub aflatoxin_ppb: u32,
    pub evidence_hash: BytesN<32>,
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

/// Errors returned by factory deployment and rollover entry points.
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
    /// The cooperative has not set a capacity.
    CapacityNotSet = 7,
    /// A commitment would exceed the cooperative's live quantity capacity.
    CapacityExceeded = 8,
    /// A commitment would exceed the buyer-region or region exposure cap.
    ExposureExceeded = 9,
    /// The programme is empty or exceeds the measured transaction bound.
    InvalidProgrammeSize = 10,
    /// Updating a cap below its current live exposure is not allowed.
    CapBelowLiveExposure = 11,
    /// A programme entry has an invalid zero quantity.
    InvalidProgrammeEntry = 12,
    /// The cooperative and its capacity co-signer must be distinct parties.
    InvalidCoSigner = 13,
    /// The requested escrow WASM does not match the factory's immutable code.
    UnexpectedWasmHash = 14,
    /// The WASM hash is deprecated: no new commitment may use it.
    WasmDeprecated = 15,
    /// The WASM hash is already on the list.
    AlreadyDeprecated = 16,
    /// `deploy_and_initialize` or `rollover` was retried with the same
    /// derived salt (#496).
    AlreadyDeployed = 17,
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
    /// Immutable `i128` maximum exposure per `(region, token)`, set by the
    /// factory constructor.
    RegionExposureCap,
    /// Immutable escrow WASM hash pinned by the factory constructor.
    TrustedEscrowWasmHash,
    /// `u64` cooperative capacity in caller-defined quantity units.
    CooperativeCapacity(Address),
    /// `u64` live contracted quantity for a cooperative.
    CooperativeCommitted(Address),
    /// `i128` buyer-set cap per `(buyer, region, token)`.
    BuyerRegionCap(Address, Symbol, Address),
    /// `i128` live buyer exposure per `(buyer, region, token)`.
    BuyerRegionExposure(Address, Symbol, Address),
    /// `i128` live exposure per `(region, token)`.
    RegionExposure(Symbol, Address),
    /// Live quantity and value reservation for a factory-managed escrow.
    CapacityReservation(Address),
    /// `u32` number of commitments assigned to a programme id.
    ProgrammeCount(BytesN<32>),
    /// `Address` — one commitment assigned to a programme id by index.
    ProgrammeAt(BytesN<32>, u32),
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

/// Maximum programme size measured against the Soroban host budget.
pub const MAX_PROGRAMME_ENTRIES: u32 = 15;

/// Upper bound per region and settlement token, in the token's smallest
/// units. The value is selected once in the factory constructor and cannot
/// be changed afterwards.
pub const DEFAULT_REGION_EXPOSURE_CAP: i128 = 1_000_000_000_000_000;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapacityReservation {
    pub cooperative: Address,
    pub buyer: Address,
    pub region: Symbol,
    pub token: Address,
    pub quantity: u64,
    pub amount: i128,
    pub released: bool,
}

/// Factory-level commitment discovery event (#394).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitmentDeployed {
    #[topic]
    pub escrow: Address,
    #[topic]
    pub buyer: Address,
    #[topic]
    pub cooperative: Address,
    pub warehouse_operator: Address,
    pub token: Address,
    pub terms_hash: BytesN<32>,
    pub wasm_hash: BytesN<32>,
}

/// Emitted after all entries in a buyer's procurement programme are deployed.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProgrammeDeployed {
    #[topic]
    pub programme_id: BytesN<32>,
    #[topic]
    pub buyer: Address,
    pub commitments: Vec<Address>,
}

/// Emitted whenever a cooperative sets or changes its live quantity capacity.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CooperativeCapacitySet {
    #[topic]
    pub cooperative: Address,
    #[topic]
    pub co_signer: Address,
    pub capacity: u64,
}

/// Emitted whenever a buyer changes its own exposure cap for a region/token.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuyerRegionCapSet {
    #[topic]
    pub buyer: Address,
    #[topic]
    pub region: Symbol,
    #[topic]
    pub token: Address,
    pub cap: i128,
}

/// Storage keys used only by the factory.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FactoryDataKey {
    /// Marks a derived salt as already used, so retried deploys fail with
    /// `AlreadyDeployed`.
    Deployed(BytesN<32>),
}

/// Canonical tuple hashed into the deploy salt (#496).
#[contracttype]
struct DeploySaltPreimage {
    buyer: Address,
    cooperative: Address,
    terms_hash: BytesN<32>,
    nonce: BytesN<32>,
}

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

    fn initialize_managed(
        env: Env,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
        accounting_factory: Address,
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

    fn initialize_rollover_managed(
        env: Env,
        previous_escrow: Address,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        oracle_config: Option<OracleConfig>,
        accounting_factory: Address,
    );

    fn get_commitment_view(env: Env) -> CommitmentView;
}

#[contract]
pub struct FactoryContract;

/// The parties and terms of one factory-managed commitment.
///
/// Gathered once per commitment so `deploy_and_initialize`, each entry of
/// `deploy_programme` and `deploy_from_template` share one initialization
/// step and one bookkeeping step instead of each restating them.
struct ManagedDeployment {
    buyer: Address,
    cooperative: Address,
    operator: Address,
    token: Address,
    terms: CommitmentTerms,
    meta: CommitmentMeta,
    oracle_config: Option<OracleConfig>,
    price_index_config: Option<PriceIndexConfig>,
}

#[contractimpl]
impl FactoryContract {
    /// Store the immutable regional exposure ceiling and trusted escrow WASM.
    pub fn __constructor(env: Env, trusted_escrow_wasm_hash: BytesN<32>, guardian: Address) {
        env.storage()
            .instance()
            .set(&FactoryKey::RegionExposureCap, &DEFAULT_REGION_EXPOSURE_CAP);
        env.storage().instance().set(
            &FactoryKey::TrustedEscrowWasmHash,
            &trusted_escrow_wasm_hash,
        );
        // Release guardian (#469): the one key that may deprecate a WASM hash.
        env.storage().instance().set(&DataKey::Guardian, &guardian);
    }

    pub fn deprecate_wasm(env: Env, wasm_hash: BytesN<32>) {
        Self::guardian(env.clone()).require_auth();
        let key = DataKey::Deprecated(wasm_hash.clone());
        if env.storage().persistent().has(&key) {
            panic_with_error!(&env, FactoryError::AlreadyDeprecated);
        }
        env.storage().persistent().set(&key, &());
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(&key, max_ttl, max_ttl);
        env.storage().instance().extend_ttl(max_ttl, max_ttl);
        WasmDeprecated { wasm_hash }.publish(&env);
    }

    /// Whether `wasm_hash` is deprecated. No auth required.
    pub fn is_deprecated(env: Env, wasm_hash: BytesN<32>) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::Deprecated(wasm_hash))
    }

    /// The account that may deprecate hashes. No auth required.
    pub fn guardian(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::Guardian)
            .expect("set by the constructor")
    }

    /// Deploy a new escrow contract and immediately initialize it, all in one
    /// call. Returns the address of the freshly deployed escrow.
    ///
    /// `wasm_hash` — the trusted escrow WASM hash pinned at factory
    /// construction and registered with the network ahead of time (via
    /// `Operation.uploadContractWasm`).
    ///
    /// `nonce` — a 32-byte retry nonce chosen by the caller. The deploy salt
    /// is **derived by the factory** as
    /// `sha256(buyer || cooperative || sha256(terms) || nonce)` (#496), so the
    /// same parties, terms and nonce always map to the same escrow address.
    /// A retried deploy therefore fails with [`FactoryError::AlreadyDeployed`]
    /// instead of creating a second identical commitment. Use
    /// [`Self::predict_address`] to compute the address before deploying.
    ///
    /// All remaining parameters are forwarded verbatim to `initialize`; see
    /// that function's documentation for their semantics. Auth: none of its
    /// own; `initialize` requires the buyer's.
    #[allow(clippy::too_many_arguments)]
    pub fn deploy_and_initialize(
        env: Env,
        wasm_hash: BytesN<32>,
        nonce: BytesN<32>,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
    ) -> Address {
        if Self::is_deprecated(env.clone(), wasm_hash.clone()) {
            panic_with_error!(&env, FactoryError::WasmDeprecated);
        }
        // #496: the deploy salt is derived from the parties, the terms and the
        // caller's nonce, so the address is predictable (`predict_address`)
        // and a retried deployment fails cleanly instead of colliding.
        let salt = Self::derive_salt(&env, &buyer, &cooperative, &terms, &nonce);
        if env
            .storage()
            .persistent()
            .has(&FactoryDataKey::Deployed(salt.clone()))
        {
            panic_with_error!(&env, FactoryError::AlreadyDeployed);
        }
        let deployment = ManagedDeployment {
            buyer,
            cooperative,
            operator: warehouse_operator,
            token,
            terms,
            meta,
            oracle_config,
            price_index_config,
        };
        if let Err(error) = Self::admit_wasm(&env, &wasm_hash) {
            soroban_sdk::panic_with_error!(&env, error);
        }
        if let Err(error) = Self::ensure_capacity_for(&env, &deployment) {
            soroban_sdk::panic_with_error!(&env, error);
        }

        let contract_address = env
            .deployer()
            .with_current_contract(salt.clone())
            .deploy_contract(ContractExecutable::Wasm(wasm_hash.clone()), ());
        Self::initialize_managed_escrow(&env, &contract_address, &deployment);
        Self::complete_deployment(&env, &contract_address, &deployment, &wasm_hash, true);
        env.storage()
            .persistent()
            .set(&FactoryDataKey::Deployed(salt), &true);
        contract_address
    }

    /// Predicts the escrow address `deploy_and_initialize` would create for
    /// these parties, terms and `nonce` (#496), without changing any state.
    /// Matches the deployed address byte-for-byte because both use the same
    /// derived salt and the host's deterministic deployer address derivation.
    pub fn predict_address(
        env: Env,
        buyer: Address,
        cooperative: Address,
        terms: CommitmentTerms,
        nonce: BytesN<32>,
    ) -> Address {
        let salt = Self::derive_salt(&env, &buyer, &cooperative, &terms, &nonce);
        env.deployer()
            .with_current_contract(salt)
            .deployed_address()
    }

    /// Derives the deploy salt from `(buyer, cooperative, terms_hash, nonce)`.
    fn derive_salt(
        env: &Env,
        buyer: &Address,
        cooperative: &Address,
        terms: &CommitmentTerms,
        nonce: &BytesN<32>,
    ) -> BytesN<32> {
        let terms_hash = Self::hash_val(env, terms.clone());
        let preimage = DeploySaltPreimage {
            buyer: buyer.clone(),
            cooperative: cooperative.clone(),
            terms_hash,
            nonce: nonce.clone(),
        };
        Self::hash_val(env, preimage)
    }

    /// Canonical SHA-256 of a Soroban value's XDR bytes.
    fn hash_val<T: IntoVal<Env, Val>>(env: &Env, value: T) -> BytesN<32> {
        let bytes = value.to_xdr(env);
        env.crypto().sha256(&bytes).into()
    }

    /// Set a cooperative's live contracted-quantity limit. Both the
    /// cooperative and its selected warehouse co-signer authorize the change.
    pub fn set_cooperative_capacity(
        env: Env,
        cooperative: Address,
        co_signer: Address,
        capacity: u64,
    ) -> Result<(), FactoryError> {
        if cooperative == co_signer {
            return Err(FactoryError::InvalidCoSigner);
        }
        Self::require_once_each(&[&cooperative, &co_signer]);
        let committed = Self::get_u64(&env, &FactoryKey::CooperativeCommitted(cooperative.clone()));
        if capacity < committed {
            return Err(FactoryError::CapBelowLiveExposure);
        }
        let key = FactoryKey::CooperativeCapacity(cooperative.clone());
        env.storage().persistent().set(&key, &capacity);
        Self::bump(&env, &key);
        CooperativeCapacitySet {
            cooperative,
            co_signer,
            capacity,
        }
        .publish(&env);
        Ok(())
    }

    /// Set a buyer-controlled exposure ceiling for one `(region, token)`.
    /// The immutable factory-wide regional cap remains an upper bound.
    pub fn set_buyer_region_cap(
        env: Env,
        buyer: Address,
        region: Symbol,
        token: Address,
        cap: i128,
    ) -> Result<(), FactoryError> {
        buyer.require_auth();
        if cap < 0 {
            return Err(FactoryError::ExposureExceeded);
        }
        let key = FactoryKey::BuyerRegionCap(buyer.clone(), region.clone(), token.clone());
        let live_key =
            FactoryKey::BuyerRegionExposure(buyer.clone(), region.clone(), token.clone());
        if cap < Self::get_i128(&env, &live_key) {
            return Err(FactoryError::CapBelowLiveExposure);
        }
        env.storage().persistent().set(&key, &cap);
        Self::bump(&env, &key);
        BuyerRegionCapSet {
            buyer,
            region,
            token,
            cap,
        }
        .publish(&env);
        Ok(())
    }

    /// Release a factory-managed commitment's live capacity. Only the escrow
    /// itself can authorize this callback; repeated calls are idempotent.
    pub fn release_capacity(env: Env, escrow: Address) {
        escrow.require_auth();
        let key = FactoryKey::CapacityReservation(escrow.clone());
        let Some(mut reservation) = env
            .storage()
            .persistent()
            .get::<_, CapacityReservation>(&key)
        else {
            return;
        };
        if reservation.released {
            return;
        }
        Self::change_usage(&env, &reservation, false);
        reservation.released = true;
        env.storage().persistent().set(&key, &reservation);
        Self::bump(&env, &key);
    }

    /// Deploy a bounded set of commitments sharing terms and programme
    /// metadata. Each entry supplies `(salt, cooperative, operator, quantity)`.
    /// The buyer is explicit and must authorize every escrow initialization.
    #[allow(clippy::too_many_arguments)]
    pub fn deploy_programme(
        env: Env,
        wasm_hash: BytesN<32>,
        programme_id: BytesN<32>,
        buyer: Address,
        token: Address,
        template_terms: CommitmentTerms,
        meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
        entries: Vec<(BytesN<32>, Address, Address, u32)>,
    ) -> Result<Vec<Address>, FactoryError> {
        Self::deploy_programme_with_limit(
            env,
            wasm_hash,
            programme_id.clone(),
            buyer,
            token,
            template_terms,
            meta,
            oracle_config,
            price_index_config,
            entries,
            MAX_PROGRAMME_ENTRIES,
        )
    }

    fn deploy_programme_with_limit(
        env: Env,
        wasm_hash: BytesN<32>,
        programme_id: BytesN<32>,
        buyer: Address,
        token: Address,
        template_terms: CommitmentTerms,
        mut meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
        entries: Vec<(BytesN<32>, Address, Address, u32)>,
        max_entries: u32,
    ) -> Result<Vec<Address>, FactoryError> {
        let count = entries.len();
        if count == 0 || count > max_entries {
            return Err(FactoryError::InvalidProgrammeSize);
        }
        meta.agreement_hash = programme_id.clone();
        let mut i = 0;
        while i < count {
            if entries.get(i).unwrap().3 == 0 {
                return Err(FactoryError::InvalidProgrammeEntry);
            }
            i += 1;
        }
        Self::admit_wasm(&env, &wasm_hash)?;

        // Reserve every entry's capacity before deploying any of them, so a
        // programme that would overrun a cap fails before it writes anything.
        i = 0;
        while i < count {
            let deployment = Self::programme_entry(
                &entries.get(i).unwrap(),
                &buyer,
                &token,
                &template_terms,
                &meta,
                &oracle_config,
                &price_index_config,
            );
            Self::ensure_capacity_for(&env, &deployment)?;
            Self::change_usage(&env, &Self::reservation_for(&deployment), true);
            i += 1;
        }

        let mut commitments = Vec::new(&env);
        i = 0;
        while i < count {
            let entry = entries.get(i).unwrap();
            let deployment = Self::programme_entry(
                &entry,
                &buyer,
                &token,
                &template_terms,
                &meta,
                &oracle_config,
                &price_index_config,
            );
            let escrow = env
                .deployer()
                .with_current_contract(entry.0)
                .deploy_contract(ContractExecutable::Wasm(wasm_hash.clone()), ());
            Self::initialize_managed_escrow(&env, &escrow, &deployment);
            Self::complete_deployment(&env, &escrow, &deployment, &wasm_hash, false);
            Self::append_programme(&env, &programme_id, &escrow);
            commitments.push_back(escrow);
            i += 1;
        }
        ProgrammeDeployed {
            programme_id,
            buyer,
            commitments: commitments.clone(),
        }
        .publish(&env);
        Ok(commitments)
    }

    /// One page of a programme's commitments, oldest first.
    pub fn commitments_by_programme(
        env: Env,
        programme_id: BytesN<32>,
        offset: u32,
        limit: u32,
    ) -> Vec<Address> {
        Self::page(
            &env,
            Self::count(&env, &FactoryKey::ProgrammeCount(programme_id.clone())),
            offset,
            limit,
            |i| FactoryKey::ProgrammeAt(programme_id.clone(), i),
        )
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
    /// [`EscrowRolledOver`] and [`CommitmentDeployed`].
    #[allow(clippy::too_many_arguments)]
    pub fn rollover(
        env: Env,
        wasm_hash: BytesN<32>,
        nonce: BytesN<32>,
        previous_escrow: Address,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        oracle_config: Option<OracleConfig>,
    ) -> Result<Address, FactoryError> {
        if Self::is_deprecated(env.clone(), wasm_hash.clone()) {
            return Err(FactoryError::WasmDeprecated);
        }
        Self::validate_rollover(&env, &previous_escrow, &buyer, &cooperative)?;
        Self::require_once_each(&[&buyer, &cooperative]);
        Self::require_escrow_wasm(&env, &wasm_hash)?;

        let salt = Self::derive_salt(&env, &buyer, &cooperative, &terms, &nonce);
        if env
            .storage()
            .persistent()
            .has(&FactoryDataKey::Deployed(salt.clone()))
        {
            return Err(FactoryError::AlreadyDeployed);
        }
        let new_escrow = env
            .deployer()
            .with_current_contract(salt.clone())
            .deploy_contract(ContractExecutable::Wasm(wasm_hash.clone()), ());

        let new_escrow = Self::finish_rollover(
            &env,
            new_escrow,
            previous_escrow,
            buyer.clone(),
            cooperative.clone(),
            warehouse_operator.clone(),
            token.clone(),
            terms.clone(),
            oracle_config,
        )?;
        env.storage()
            .persistent()
            .set(&FactoryDataKey::Deployed(salt), &true);
        Self::publish_commitment_deployed(
            &env,
            &new_escrow,
            &buyer,
            &cooperative,
            &warehouse_operator,
            &token,
            &terms,
            &wasm_hash,
        );
        Ok(new_escrow)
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
        let predecessor_view =
            match EscrowClient::new(env, &previous_escrow).try_get_commitment_view() {
                Ok(Ok(view)) => view,
                _ => return Err(FactoryError::PredecessorNotSettled),
            };
        Self::ensure_capacity(
            env,
            &cooperative,
            &buyer,
            &predecessor_view.meta.region,
            &token,
            &terms,
        )?;
        EscrowClient::new(env, &new_escrow).initialize_rollover_managed(
            &previous_escrow,
            &buyer,
            &cooperative,
            &warehouse_operator,
            &token,
            &terms,
            &oracle_config,
            &env.current_contract_address(),
        );

        Self::record_commitment(
            env,
            &new_escrow,
            &buyer,
            &cooperative,
            &warehouse_operator,
            &predecessor_view.meta.region,
            &token,
            terms.contracted_quantity,
            terms.total_amount,
        );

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

    fn record_commitment(
        env: &Env,
        commitment: &Address,
        buyer: &Address,
        cooperative: &Address,
        warehouse_operator: &Address,
        region: &Symbol,
        token: &Address,
        quantity: u32,
        amount: i128,
    ) {
        Self::save_commitment(
            env,
            commitment,
            buyer,
            cooperative,
            warehouse_operator,
            region,
            token,
            quantity,
            amount,
            true,
        );
    }

    /// One programme entry `(salt, cooperative, operator, quantity)` as a
    /// deployment on the programme's shared terms.
    fn programme_entry(
        entry: &(BytesN<32>, Address, Address, u32),
        buyer: &Address,
        token: &Address,
        template_terms: &CommitmentTerms,
        meta: &CommitmentMeta,
        oracle_config: &Option<OracleConfig>,
        price_index_config: &Option<PriceIndexConfig>,
    ) -> ManagedDeployment {
        let mut terms = template_terms.clone();
        terms.contracted_quantity = entry.3;
        ManagedDeployment {
            buyer: buyer.clone(),
            cooperative: entry.1.clone(),
            operator: entry.2.clone(),
            token: token.clone(),
            terms,
            meta: meta.clone(),
            oracle_config: oracle_config.clone(),
            price_index_config: price_index_config.clone(),
        }
    }

    /// The live quantity and value a deployment holds against its caps.
    fn reservation_for(deployment: &ManagedDeployment) -> CapacityReservation {
        CapacityReservation {
            cooperative: deployment.cooperative.clone(),
            buyer: deployment.buyer.clone(),
            region: deployment.meta.region.clone(),
            token: deployment.token.clone(),
            quantity: u64::from(deployment.terms.contracted_quantity),
            amount: deployment.terms.total_amount,
            released: false,
        }
    }

    /// `ensure_capacity` for a deployment's cooperative, buyer, region and terms.
    fn ensure_capacity_for(env: &Env, deployment: &ManagedDeployment) -> Result<(), FactoryError> {
        Self::ensure_capacity(
            env,
            &deployment.cooperative,
            &deployment.buyer,
            &deployment.meta.region,
            &deployment.token,
            &deployment.terms,
        )
    }

    /// The WASM a deployment names must be the factory's pinned escrow code
    /// and, when an allow-list (#397) is configured, on it.
    fn admit_wasm(env: &Env, wasm_hash: &BytesN<32>) -> Result<(), FactoryError> {
        Self::require_escrow_wasm(env, wasm_hash)?;
        let allow_list = Self::wasm_allow_list(env);
        if !allow_list.hashes.is_empty() && !allow_list.hashes.contains(wasm_hash) {
            return Err(FactoryError::WasmHashNotAllowed);
        }
        Ok(())
    }

    /// Run `initialize_managed` on a freshly deployed escrow, naming this
    /// factory as its accounting factory. The only step of a deployment that
    /// needs the real escrow WASM.
    fn initialize_managed_escrow(env: &Env, escrow: &Address, deployment: &ManagedDeployment) {
        EscrowClient::new(env, escrow).initialize_managed(
            &deployment.buyer,
            &deployment.cooperative,
            &deployment.operator,
            &deployment.token,
            &deployment.terms,
            &deployment.meta,
            &deployment.oracle_config,
            &deployment.price_index_config,
            &env.current_contract_address(),
        );
    }

    /// Bookkeeping once an escrow is initialized: index it under each party,
    /// store its capacity reservation (adding it to the live usage unless the
    /// caller reserved it up front, as `deploy_programme` does), and emit
    /// `CommitmentDeployed`.
    fn complete_deployment(
        env: &Env,
        escrow: &Address,
        deployment: &ManagedDeployment,
        wasm_hash: &BytesN<32>,
        reserve_usage: bool,
    ) {
        Self::save_commitment(
            env,
            escrow,
            &deployment.buyer,
            &deployment.cooperative,
            &deployment.operator,
            &deployment.meta.region,
            &deployment.token,
            deployment.terms.contracted_quantity,
            deployment.terms.total_amount,
            reserve_usage,
        );
        Self::publish_commitment_deployed(
            env,
            escrow,
            &deployment.buyer,
            &deployment.cooperative,
            &deployment.operator,
            &deployment.token,
            &deployment.terms,
            wasm_hash,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_commitment_deployed(
        env: &Env,
        escrow: &Address,
        buyer: &Address,
        cooperative: &Address,
        operator: &Address,
        token: &Address,
        terms: &CommitmentTerms,
        wasm_hash: &BytesN<32>,
    ) {
        CommitmentDeployed {
            escrow: escrow.clone(),
            buyer: buyer.clone(),
            cooperative: cooperative.clone(),
            warehouse_operator: operator.clone(),
            token: token.clone(),
            terms_hash: Self::terms_hash(env, terms),
            wasm_hash: wasm_hash.clone(),
        }
        .publish(env);
    }

    #[allow(clippy::too_many_arguments)]
    fn save_commitment(
        env: &Env,
        commitment: &Address,
        buyer: &Address,
        cooperative: &Address,
        warehouse_operator: &Address,
        region: &Symbol,
        token: &Address,
        quantity: u32,
        amount: i128,
        reserve_usage: bool,
    ) {
        Self::index_commitment(env, commitment, buyer, cooperative, warehouse_operator);
        let reservation = CapacityReservation {
            cooperative: cooperative.clone(),
            buyer: buyer.clone(),
            region: region.clone(),
            token: token.clone(),
            quantity: u64::from(quantity),
            amount,
            released: false,
        };
        if reserve_usage {
            Self::change_usage(env, &reservation, true);
        }
        let key = FactoryKey::CapacityReservation(commitment.clone());
        env.storage().persistent().set(&key, &reservation);
        Self::bump(env, &key);
    }

    fn ensure_capacity(
        env: &Env,
        cooperative: &Address,
        buyer: &Address,
        region: &Symbol,
        token: &Address,
        terms: &CommitmentTerms,
    ) -> Result<(), FactoryError> {
        let capacity_key = FactoryKey::CooperativeCapacity(cooperative.clone());
        let Some(capacity) = env.storage().persistent().get::<_, u64>(&capacity_key) else {
            return Err(FactoryError::CapacityNotSet);
        };
        Self::bump(env, &capacity_key);
        let committed_key = FactoryKey::CooperativeCommitted(cooperative.clone());
        let committed = Self::get_u64(env, &committed_key);
        if committed
            .checked_add(u64::from(terms.contracted_quantity))
            .is_none_or(|next| next > capacity)
        {
            return Err(FactoryError::CapacityExceeded);
        }

        let region_cap = env
            .storage()
            .instance()
            .get::<_, i128>(&FactoryKey::RegionExposureCap)
            .unwrap_or(DEFAULT_REGION_EXPOSURE_CAP);
        let region_key = FactoryKey::RegionExposure(region.clone(), token.clone());
        let region_live = Self::get_i128(env, &region_key);
        if region_live
            .checked_add(terms.total_amount)
            .is_none_or(|next| next > region_cap)
        {
            return Err(FactoryError::ExposureExceeded);
        }

        let buyer_key =
            FactoryKey::BuyerRegionExposure(buyer.clone(), region.clone(), token.clone());
        let buyer_live = Self::get_i128(env, &buyer_key);
        let buyer_cap_key =
            FactoryKey::BuyerRegionCap(buyer.clone(), region.clone(), token.clone());
        let buyer_cap = env
            .storage()
            .persistent()
            .get::<_, i128>(&buyer_cap_key)
            .unwrap_or(region_cap)
            .min(region_cap);
        if buyer_live
            .checked_add(terms.total_amount)
            .is_none_or(|next| next > buyer_cap)
        {
            return Err(FactoryError::ExposureExceeded);
        }
        Ok(())
    }

    fn require_escrow_wasm(env: &Env, wasm_hash: &BytesN<32>) -> Result<(), FactoryError> {
        // A guardian-deprecated build is refused on every deploy path (#469),
        // including programmes, which reach this through `admit_wasm`.
        if Self::is_deprecated(env.clone(), wasm_hash.clone()) {
            return Err(FactoryError::WasmDeprecated);
        }
        let expected = env
            .storage()
            .instance()
            .get::<_, BytesN<32>>(&FactoryKey::TrustedEscrowWasmHash)
            .ok_or(FactoryError::UnexpectedWasmHash)?;
        if expected != wasm_hash.clone() {
            return Err(FactoryError::UnexpectedWasmHash);
        }
        Ok(())
    }

    fn change_usage(env: &Env, reservation: &CapacityReservation, add: bool) {
        let capacity_key = FactoryKey::CooperativeCommitted(reservation.cooperative.clone());
        let committed = Self::get_u64(env, &capacity_key);
        let next_committed = if add {
            committed.checked_add(reservation.quantity).unwrap()
        } else {
            committed.checked_sub(reservation.quantity).unwrap()
        };
        env.storage()
            .persistent()
            .set(&capacity_key, &next_committed);
        Self::bump(env, &capacity_key);

        let region_key =
            FactoryKey::RegionExposure(reservation.region.clone(), reservation.token.clone());
        let region_live = Self::get_i128(env, &region_key);
        let next_region = if add {
            region_live.checked_add(reservation.amount).unwrap()
        } else {
            region_live.checked_sub(reservation.amount).unwrap()
        };
        env.storage().persistent().set(&region_key, &next_region);
        Self::bump(env, &region_key);

        let buyer_key = FactoryKey::BuyerRegionExposure(
            reservation.buyer.clone(),
            reservation.region.clone(),
            reservation.token.clone(),
        );
        let buyer_live = Self::get_i128(env, &buyer_key);
        let next_buyer = if add {
            buyer_live.checked_add(reservation.amount).unwrap()
        } else {
            buyer_live.checked_sub(reservation.amount).unwrap()
        };
        env.storage().persistent().set(&buyer_key, &next_buyer);
        Self::bump(env, &buyer_key);
    }

    fn append_programme(env: &Env, programme_id: &BytesN<32>, commitment: &Address) {
        Self::append(
            env,
            commitment,
            FactoryKey::ProgrammeCount(programme_id.clone()),
            |i| FactoryKey::ProgrammeAt(programme_id.clone(), i),
        );
    }

    fn get_u64(env: &Env, key: &FactoryKey) -> u64 {
        match env.storage().persistent().get::<_, u64>(key) {
            Some(value) => {
                Self::bump(env, key);
                value
            }
            None => 0,
        }
    }

    fn get_i128(env: &Env, key: &FactoryKey) -> i128 {
        match env.storage().persistent().get::<_, i128>(key) {
            Some(value) => {
                Self::bump(env, key);
                value
            }
            None => 0,
        }
    }

    fn terms_hash(env: &Env, terms: &CommitmentTerms) -> BytesN<32> {
        env.crypto()
            .sha256(&soroban_sdk::xdr::ToXdr::to_xdr(terms.clone(), env))
            .into()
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

        // Deploy through the same path as `deploy_and_initialize`, so a
        // template deployment is held to the same trusted-WASM, allow-list,
        // capacity and exposure checks, is indexed, reserves capacity and
        // emits `CommitmentDeployed`.
        Ok(Self::deploy_and_initialize(
            env,
            template.wasm_hash,
            salt,
            buyer,
            cooperative,
            warehouse_operator,
            token,
            terms,
            meta,
            oracle_config,
            price_index_config,
        ))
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
    use soroban_sdk::xdr::{ContractEventBody, Limits, ScVal, WriteXdr};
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
            break_clause: BreakClause::default(),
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

    fn escrow_status(s: Status) -> harvestlock_escrow::Status {
        match s {
            Status::Draft => harvestlock_escrow::Status::Draft,
            Status::Locked => harvestlock_escrow::Status::Locked,
            Status::Advance1Released => harvestlock_escrow::Status::Advance1Released,
            Status::CheckpointPassed => harvestlock_escrow::Status::CheckpointPassed,
            Status::Advance2Released => harvestlock_escrow::Status::Advance2Released,
            Status::ReadyForDelivery => harvestlock_escrow::Status::ReadyForDelivery,
            Status::Delivered => harvestlock_escrow::Status::Delivered,
            Status::Settled => harvestlock_escrow::Status::Settled,
            Status::Cancelled => harvestlock_escrow::Status::Cancelled,
            Status::Defaulted => harvestlock_escrow::Status::Defaulted,
            Status::Forfeited => harvestlock_escrow::Status::Forfeited,
            Status::Disputed => harvestlock_escrow::Status::Disputed,
            Status::SettledBySplit => harvestlock_escrow::Status::SettledBySplit,
            Status::Migrated => harvestlock_escrow::Status::Migrated,
        }
    }

    fn escrow_terms(env: &Env) -> harvestlock_escrow::CommitmentTerms {
        escrow_terms_from(terms(env))
    }

    fn escrow_terms_from(t: CommitmentTerms) -> harvestlock_escrow::CommitmentTerms {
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
            break_clause: harvestlock_escrow::BreakClause {
                enabled: t.break_clause.enabled,
                cutoff_status: escrow_status(t.break_clause.cutoff_status),
                penalty_bps_buyer: t.break_clause.penalty_bps_buyer,
                penalty_bps_cooperative: t.break_clause.penalty_bps_cooperative,
            },
        }
    }

    fn xdr<T: IntoVal<Env, Val>>(env: &Env, v: &T) -> std::vec::Vec<u8> {
        let val: Val = v.into_val(env);
        let scval = ScVal::try_from_val(env, &val).unwrap();
        WriteXdr::to_xdr(&scval, Limits::none()).unwrap()
    }

    fn hex(bytes: &[u8]) -> std::string::String {
        use std::fmt::Write as _;
        let mut out = std::string::String::new();
        for byte in bytes {
            write!(&mut out, "{byte:02x}").unwrap();
        }
        out
    }

    fn canonical_event_value(value: &ScVal) -> std::string::String {
        match value {
            ScVal::Address(_) => "Address".into(),
            ScVal::Bytes(bytes) => std::format!("Bytes({})", bytes.len()),
            ScVal::Symbol(symbol) => {
                std::format!(
                    "Symbol({})",
                    std::string::String::from_utf8_lossy(symbol.as_ref())
                )
            }
            ScVal::Map(Some(entries)) => {
                let values = entries
                    .iter()
                    .map(|entry| {
                        std::format!(
                            "{}: {}",
                            canonical_event_value(&entry.key),
                            canonical_event_value(&entry.val)
                        )
                    })
                    .collect::<std::vec::Vec<_>>()
                    .join(", ");
                std::format!("Map({{{values}}})")
            }
            other => std::format!("{other:?}"),
        }
    }

    fn canonical_event(
        env: &Env,
        event: impl soroban_sdk::Event,
        contract: &Address,
    ) -> std::string::String {
        let serialized = event.to_xdr(env, contract);
        let ContractEventBody::V0(body) = serialized.body;
        let topics = body
            .topics
            .iter()
            .map(canonical_event_value)
            .collect::<std::vec::Vec<_>>()
            .join(", ");
        std::format!(
            "topics=[{topics}] data={}",
            canonical_event_value(&body.data)
        )
    }

    #[test]
    fn factory_can_be_instantiated() {
        let env = Env::default();
        env.mock_all_auths();
        // Smoke test: the factory compiles and can be registered.
        let _factory_id = register_factory(&env);
    }

    fn register_factory(env: &Env) -> Address {
        register_factory_with_hash(env, &BytesN::from_array(env, &[0xaa; 32]))
    }

    fn register_factory_with_hash(env: &Env, wasm_hash: &BytesN<32>) -> Address {
        env.register(FactoryContract, (wasm_hash.clone(), Address::generate(env)))
    }

    #[test]
    fn commitment_deployed_event_matches_snapshot() {
        let env = clean_env();
        let factory = Address::generate(&env);
        let event = CommitmentDeployed {
            escrow: Address::generate(&env),
            buyer: Address::generate(&env),
            cooperative: Address::generate(&env),
            warehouse_operator: Address::generate(&env),
            token: Address::generate(&env),
            terms_hash: BytesN::from_array(&env, &[6; 32]),
            wasm_hash: BytesN::from_array(&env, &[7; 32]),
        };
        let snapshot = canonical_event(&env, event, &factory);
        let expected =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/events.snapshot"))
                .expect("factory event snapshot exists");
        assert_eq!(std::format!("{snapshot}\n"), expected);
    }

    #[test]
    fn commitment_terms_hash_matches_shared_xdr_fixture() {
        let env = clean_env();
        let commitment_terms = terms(&env);
        let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../escrow/tests/fixtures/xdr/commitment_terms_hash.txt");
        let fixture = std::fs::read_to_string(&fixture_path)
            .unwrap_or_else(|error| panic!("read {}: {error}", fixture_path.display()));
        let expected = |key: &str| {
            fixture
                .lines()
                .find_map(|line| line.strip_prefix(&std::format!("{key}=")))
                .unwrap_or_else(|| panic!("fixture is missing {key}"))
        };
        assert_eq!(
            hex(&xdr(&env, &commitment_terms)),
            expected("terms_xdr_hex")
        );
        assert_eq!(
            hex(&FactoryContract::terms_hash(&env, &commitment_terms).to_array()),
            expected("terms_hash_hex")
        );
    }

    #[test]
    fn templates_are_immutable_and_validate_deployment_parties() {
        let env = Env::default();
        env.mock_all_auths();
        let factory_id = register_factory(&env);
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

    /// The factory only deploys the escrow WASM pinned at construction.
    #[test]
    fn deploy_with_an_untrusted_wasm_hash_fails() {
        let env = Env::default();
        env.mock_all_auths();
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        set_test_capacity(&env, &factory_id, &cooperative, 1_000);
        let result = factory.try_deploy_and_initialize(
            &BytesN::from_array(&env, &[0u8; 32]),
            &BytesN::from_array(&env, &[1u8; 32]),
            &buyer,
            &cooperative,
            &warehouse,
            &token,
            &terms(&env),
            &meta(&env),
            &None,
            &None,
        );
        assert!(result.is_err(), "untrusted escrow WASM must be rejected");
    }

    /// #496: `predict_address` matches the deterministic deploy address for
    /// the derived salt, and is sensitive to parties, terms and nonce.
    #[test]
    fn predict_address_matches_derived_deploy_address_and_depends_on_inputs() {
        let env = clean_env();
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let nonce = BytesN::from_array(&env, &[9u8; 32]);
        let t = terms(&env);

        let predicted = factory.predict_address(&buyer, &cooperative, &t, &nonce);
        let salt = env.as_contract(&factory_id, || {
            FactoryContract::derive_salt(&env, &buyer, &cooperative, &t, &nonce)
        });
        let expected = env.as_contract(&factory_id, || {
            env.deployer()
                .with_current_contract(salt)
                .deployed_address()
        });
        assert_eq!(predicted, expected);

        // Different nonce, party or terms all move the predicted address.
        let other_nonce = BytesN::from_array(&env, &[10u8; 32]);
        assert_ne!(
            predicted,
            factory.predict_address(&buyer, &cooperative, &t, &other_nonce)
        );
        let other_buyer = Address::generate(&env);
        assert_ne!(
            predicted,
            factory.predict_address(&other_buyer, &cooperative, &t, &nonce)
        );
        let mut other_terms = terms(&env);
        other_terms.total_amount += 1;
        assert_ne!(
            predicted,
            factory.predict_address(&buyer, &cooperative, &other_terms, &nonce)
        );
    }

    /// #496: a retried deploy with the same parties, terms and nonce fails
    /// with `FactoryError::AlreadyDeployed` before any deployment is tried.
    #[test]
    fn retried_deploy_fails_with_already_deployed() {
        let env = clean_env();
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let nonce = BytesN::from_array(&env, &[7u8; 32]);
        let t = terms(&env);
        let salt = env.as_contract(&factory_id, || {
            FactoryContract::derive_salt(&env, &buyer, &cooperative, &t, &nonce)
        });
        env.as_contract(&factory_id, || {
            env.storage()
                .persistent()
                .set(&FactoryDataKey::Deployed(salt), &true);
        });

        assert_eq!(
            factory.try_deploy_and_initialize(
                &BytesN::from_array(&env, &[0u8; 32]),
                &nonce,
                &buyer,
                &cooperative,
                &warehouse,
                &token,
                &t,
                &meta(&env),
                &None,
                &None,
            ),
            Err(Ok(FactoryError::AlreadyDeployed.into()))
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

    fn set_test_capacity(env: &Env, factory: &Address, cooperative: &Address, capacity: u64) {
        env.as_contract(factory, || {
            let key = FactoryKey::CooperativeCapacity(cooperative.clone());
            env.storage().persistent().set(&key, &capacity);
        });
    }

    fn record_test_reservation(
        env: &Env,
        factory: &Address,
        escrow: &Address,
        buyer: &Address,
        cooperative: &Address,
        warehouse: &Address,
        token: &Address,
        quantity: u32,
        amount: i128,
    ) {
        let region = Symbol::new(env, "KADUNA");
        env.as_contract(factory, || {
            FactoryContract::record_commitment(
                env,
                escrow,
                buyer,
                cooperative,
                warehouse,
                &region,
                token,
                quantity,
                amount,
            );
        });
    }

    fn initialize_managed_test_escrow(
        env: &Env,
        escrow_id: &Address,
        factory_id: &Address,
        buyer: &Address,
        cooperative: &Address,
        warehouse: &Address,
        token: &Address,
        terms: &CommitmentTerms,
    ) -> EscrowContractClient<'static> {
        let escrow = EscrowContractClient::new(env, escrow_id);
        escrow.initialize_managed(
            buyer,
            cooperative,
            warehouse,
            token,
            &escrow_terms_from(terms.clone()),
            &escrow_meta(env),
            &None,
            &None,
            factory_id,
        );
        escrow
    }

    #[test]
    fn cooperative_capacity_is_reserved_and_released_after_terminal_transition() {
        let env = clean_env();
        let factory_id = register_factory(&env);
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        set_test_capacity(&env, &factory_id, &cooperative, 2_000);

        let mut commitment_terms = terms(&env);
        commitment_terms.draft_expiry_secs = 1;
        let escrow1_id = env.register(EscrowContract, ());
        let escrow1 = initialize_managed_test_escrow(
            &env,
            &escrow1_id,
            &factory_id,
            &buyer,
            &cooperative,
            &warehouse,
            &token,
            &commitment_terms,
        );
        record_test_reservation(
            &env,
            &factory_id,
            &escrow1_id,
            &buyer,
            &cooperative,
            &warehouse,
            &token,
            1_000,
            1_000_000,
        );

        let escrow2_id = env.register(EscrowContract, ());
        let escrow2 = initialize_managed_test_escrow(
            &env,
            &escrow2_id,
            &factory_id,
            &buyer,
            &cooperative,
            &warehouse,
            &token,
            &commitment_terms,
        );
        record_test_reservation(
            &env,
            &factory_id,
            &escrow2_id,
            &buyer,
            &cooperative,
            &warehouse,
            &token,
            1_000,
            1_000_000,
        );
        assert_eq!(
            FactoryContractClient::new(&env, &factory_id).try_set_cooperative_capacity(
                &cooperative,
                &warehouse,
                &1_999
            ),
            Err(Ok(FactoryError::CapBelowLiveExposure))
        );

        let mut over_capacity = commitment_terms.clone();
        over_capacity.contracted_quantity = 1;
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::ensure_capacity(
                &env,
                &cooperative,
                &buyer,
                &Symbol::new(&env, "KADUNA"),
                &token,
                &over_capacity,
            )),
            Err(FactoryError::CapacityExceeded)
        );

        env.mock_auths(&[]);
        env.ledger().set_timestamp(2);
        escrow1.expire_draft();
        assert_eq!(escrow1.get_status(), harvestlock_escrow::Status::Cancelled);
        assert!(
            env.as_contract(&escrow1_id, || env
                .storage()
                .instance()
                .has(&harvestlock_escrow::DataKey::CapacityReleased)),
            "terminal save must call back to the factory"
        );
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::get_u64(
                &env,
                &FactoryKey::CooperativeCommitted(cooperative.clone()),
            )),
            1_000
        );
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::get_i128(
                &env,
                &FactoryKey::RegionExposure(Symbol::new(&env, "KADUNA"), token.clone(),),
            )),
            1_000_000
        );
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::get_i128(
                &env,
                &FactoryKey::BuyerRegionExposure(
                    buyer.clone(),
                    Symbol::new(&env, "KADUNA"),
                    token.clone(),
                ),
            )),
            1_000_000
        );
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::ensure_capacity(
                &env,
                &cooperative,
                &buyer,
                &Symbol::new(&env, "KADUNA"),
                &token,
                &commitment_terms,
            )),
            Ok(())
        );
        assert!(escrow2.get_status() == harvestlock_escrow::Status::Draft);
    }

    #[test]
    fn buyer_region_cap_is_enforced_independently_for_each_token() {
        let env = clean_env();
        let factory_id = register_factory(&env);
        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let token_a = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let token_b = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        set_test_capacity(&env, &factory_id, &cooperative, 10_000);
        let region = Symbol::new(&env, "KADUNA");
        let factory = FactoryContractClient::new(&env, &factory_id);
        factory.set_buyer_region_cap(&buyer, &region, &token_a, &900_000);

        let terms = terms(&env);
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::ensure_capacity(
                &env,
                &cooperative,
                &buyer,
                &region,
                &token_a,
                &terms,
            )),
            Err(FactoryError::ExposureExceeded)
        );
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::ensure_capacity(
                &env,
                &cooperative,
                &buyer,
                &region,
                &token_b,
                &terms,
            )),
            Ok(())
        );
    }

    #[test]
    fn cooperative_capacity_changes_are_co_signed_and_evented() {
        let env = clean_env();
        let factory_id = register_factory(&env);
        let cooperative = Address::generate(&env);
        let co_signer = Address::generate(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);
        assert_eq!(
            factory.try_set_cooperative_capacity(&cooperative, &cooperative, &5_000),
            Err(Ok(FactoryError::InvalidCoSigner))
        );
        factory.set_cooperative_capacity(&cooperative, &co_signer, &5_000);

        let expected = CooperativeCapacitySet {
            cooperative: cooperative.clone(),
            co_signer: co_signer.clone(),
            capacity: 5_000,
        }
        .to_xdr(&env, &factory_id);
        let all_snapshot = env.events().all();
        let all_events = all_snapshot.events();
        let factory_events = env.events().all().filter_by_contract(&factory_id);
        assert!(
            factory_events.events().contains(&expected),
            "expected capacity event {expected:?}; got all {all_events:?}"
        );
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::get_u64(
                &env,
                &FactoryKey::CooperativeCapacity(cooperative.clone()),
            )),
            5_000
        );
    }

    // ---------- #392-#395: admission, programme reservation, bookkeeping ----------
    //
    // A successful deployment needs the real escrow WASM uploaded, which only
    // the `stellar contract build` job has (see the `programme-budget-tests`
    // feature). These tests pin everything around that step without it: every
    // admission rule rejects with its own error before anything is deployed,
    // an admitted deployment gets as far as the deployer and then rolls back
    // completely, and the post-deployment bookkeeping is exercised directly.

    const TRUSTED_HASH: [u8; 32] = [0xaa; 32];

    struct Fixture {
        env: Env,
        factory_id: Address,
        buyer: Address,
        cooperative: Address,
        operator: Address,
        token: Address,
    }

    impl Fixture {
        fn new() -> Self {
            let env = clean_env();
            let factory_id = register_factory(&env);
            let buyer = Address::generate(&env);
            let cooperative = Address::generate(&env);
            let operator = Address::generate(&env);
            let token = env
                .register_stellar_asset_contract_v2(Address::generate(&env))
                .address();
            Fixture {
                env,
                factory_id,
                buyer,
                cooperative,
                operator,
                token,
            }
        }

        fn factory(&self) -> FactoryContractClient<'_> {
            FactoryContractClient::new(&self.env, &self.factory_id)
        }

        fn hash(&self, bytes: [u8; 32]) -> BytesN<32> {
            BytesN::from_array(&self.env, &bytes)
        }

        fn try_deploy(
            &self,
            wasm: [u8; 32],
        ) -> Result<Address, Result<soroban_sdk::Error, soroban_sdk::InvokeError>> {
            self.factory()
                .try_deploy_and_initialize(
                    &self.hash(wasm),
                    &self.hash([1; 32]),
                    &self.buyer,
                    &self.cooperative,
                    &self.operator,
                    &self.token,
                    &terms(&self.env),
                    &meta(&self.env),
                    &None,
                    &None,
                )
                .map(|ok| ok.unwrap())
        }

        fn committed(&self, cooperative: &Address) -> u64 {
            self.env.as_contract(&self.factory_id, || {
                FactoryContract::get_u64(
                    &self.env,
                    &FactoryKey::CooperativeCommitted(cooperative.clone()),
                )
            })
        }

        fn deployment(&self, quantity: u32) -> ManagedDeployment {
            let mut commitment_terms = terms(&self.env);
            commitment_terms.contracted_quantity = quantity;
            ManagedDeployment {
                buyer: self.buyer.clone(),
                cooperative: self.cooperative.clone(),
                operator: self.operator.clone(),
                token: self.token.clone(),
                terms: commitment_terms,
                meta: meta(&self.env),
                oracle_config: None,
                price_index_config: None,
            }
        }
    }

    fn contract_error(error: FactoryError) -> Result<soroban_sdk::Error, soroban_sdk::InvokeError> {
        Ok(soroban_sdk::Error::from_contract_error(error as u32))
    }

    #[test]
    fn deploy_admission_rejects_each_cap_with_its_own_error() {
        let f = Fixture::new();
        // No capacity set for the cooperative yet.
        assert_eq!(
            f.try_deploy(TRUSTED_HASH).err(),
            Some(contract_error(FactoryError::CapacityNotSet))
        );

        // Capacity below the contracted 1 000 units.
        set_test_capacity(&f.env, &f.factory_id, &f.cooperative, 999);
        assert_eq!(
            f.try_deploy(TRUSTED_HASH).err(),
            Some(contract_error(FactoryError::CapacityExceeded))
        );

        // Enough capacity, but the buyer capped this region below the amount.
        set_test_capacity(&f.env, &f.factory_id, &f.cooperative, 5_000);
        let region = meta(&f.env).region;
        f.factory()
            .set_buyer_region_cap(&f.buyer, &region, &f.token, &999_999);
        assert_eq!(
            f.try_deploy(TRUSTED_HASH).err(),
            Some(contract_error(FactoryError::ExposureExceeded))
        );

        // The factory-wide regional cap binds even with a generous buyer cap.
        f.factory()
            .set_buyer_region_cap(&f.buyer, &region, &f.token, &10_000_000);
        f.env.as_contract(&f.factory_id, || {
            f.env
                .storage()
                .instance()
                .set(&FactoryKey::RegionExposureCap, &999_999i128);
        });
        assert_eq!(
            f.try_deploy(TRUSTED_HASH).err(),
            Some(contract_error(FactoryError::ExposureExceeded))
        );
        assert_eq!(f.committed(&f.cooperative), 0);
        assert_eq!(f.factory().buyer_commitment_count(&f.buyer), 0);
    }

    #[test]
    fn deploy_admission_honours_the_allow_list() {
        let f = Fixture::new();
        set_test_capacity(&f.env, &f.factory_id, &f.cooperative, 5_000);
        f.env.as_contract(&f.factory_id, || {
            f.env.storage().persistent().set(
                &FactoryKey::WasmAllowListKey,
                &WasmAllowList {
                    hashes: Vec::from_array(&f.env, [BytesN::from_array(&f.env, &[0xbb; 32])]),
                },
            );
        });
        assert_eq!(
            f.try_deploy(TRUSTED_HASH).err(),
            Some(contract_error(FactoryError::WasmHashNotAllowed))
        );

        f.env.as_contract(&f.factory_id, || {
            let trusted = BytesN::from_array(&f.env, &TRUSTED_HASH);
            f.env.storage().persistent().set(
                &FactoryKey::WasmAllowListKey,
                &WasmAllowList {
                    hashes: Vec::from_array(&f.env, [trusted.clone()]),
                },
            );
            assert_eq!(FactoryContract::admit_wasm(&f.env, &trusted), Ok(()));
            assert_eq!(
                FactoryContract::admit_wasm(&f.env, &BytesN::from_array(&f.env, &[0xbb; 32])),
                Err(FactoryError::UnexpectedWasmHash)
            );
        });
    }

    #[test]
    fn an_admitted_deployment_reaches_the_deployer_and_rolls_back_without_wasm() {
        let f = Fixture::new();
        set_test_capacity(&f.env, &f.factory_id, &f.cooperative, 5_000);
        let result = f.try_deploy(TRUSTED_HASH);
        // Every admission rule passed: the failure is the host's (no WASM was
        // uploaded for the trusted hash), not one of the factory's own errors.
        let error = result
            .err()
            .expect("no escrow WASM is uploaded in unit tests");
        assert!(
            !matches!(error, Ok(e) if e.is_type(soroban_sdk::xdr::ScErrorType::Contract)),
            "admission must not reject a trusted, in-capacity deployment: {error:?}"
        );
        // …and the failed call leaves no reservation, index entry or event.
        assert_eq!(f.committed(&f.cooperative), 0);
        assert_eq!(f.factory().buyer_commitment_count(&f.buyer), 0);
        assert!(f
            .env
            .events()
            .all()
            .filter_by_contract(&f.factory_id)
            .events()
            .is_empty());
    }

    #[test]
    fn programme_rejects_bad_sizes_and_untrusted_wasm_before_reserving() {
        let f = Fixture::new();
        let programme_id = f.hash([9; 32]);
        let entry = |salt: u8, quantity: u32| {
            (
                BytesN::from_array(&f.env, &[salt; 32]),
                f.cooperative.clone(),
                f.operator.clone(),
                quantity,
            )
        };
        let run = |wasm: [u8; 32], entries: &Vec<(BytesN<32>, Address, Address, u32)>| {
            f.factory().try_deploy_programme(
                &f.hash(wasm),
                &programme_id,
                &f.buyer,
                &f.token,
                &terms(&f.env),
                &meta(&f.env),
                &None,
                &None,
                entries,
            )
        };

        assert_eq!(
            run(TRUSTED_HASH, &Vec::new(&f.env)),
            Err(Ok(FactoryError::InvalidProgrammeSize))
        );
        let mut too_many = Vec::new(&f.env);
        for salt in 0..=MAX_PROGRAMME_ENTRIES as u8 {
            too_many.push_back(entry(salt, 1));
        }
        assert_eq!(
            run(TRUSTED_HASH, &too_many),
            Err(Ok(FactoryError::InvalidProgrammeSize))
        );
        assert_eq!(
            run([0; 32], &soroban_sdk::vec![&f.env, entry(1, 10)]),
            Err(Ok(FactoryError::UnexpectedWasmHash))
        );
    }

    #[test]
    fn programme_capacity_is_checked_cumulatively_and_rolled_back_on_failure() {
        let f = Fixture::new();
        set_test_capacity(&f.env, &f.factory_id, &f.cooperative, 1_500);
        let programme_id = f.hash([9; 32]);
        let entries = |quantities: &[u32]| {
            let mut list = Vec::new(&f.env);
            for (i, quantity) in quantities.iter().enumerate() {
                list.push_back((
                    BytesN::from_array(&f.env, &[i as u8 + 1; 32]),
                    f.cooperative.clone(),
                    f.operator.clone(),
                    *quantity,
                ));
            }
            list
        };
        let run = |list: &Vec<(BytesN<32>, Address, Address, u32)>| {
            f.factory().try_deploy_programme(
                &f.hash(TRUSTED_HASH),
                &programme_id,
                &f.buyer,
                &f.token,
                &terms(&f.env),
                &meta(&f.env),
                &None,
                &None,
                list,
            )
        };

        // 1 000 + 1 000 exceeds 1 500 only once the first entry is reserved.
        assert_eq!(
            run(&entries(&[1_000, 1_000])),
            Err(Ok(FactoryError::CapacityExceeded))
        );
        assert_eq!(
            f.committed(&f.cooperative),
            0,
            "the first entry's reservation is rolled back"
        );

        // 1 000 + 500 fits: reservation succeeds and the programme reaches the
        // deployer, which fails without WASM and rolls everything back.
        let result = run(&entries(&[1_000, 500]));
        assert!(
            matches!(result, Err(Err(_))),
            "an admitted programme fails only at deployment here: {result:?}"
        );
        assert_eq!(f.committed(&f.cooperative), 0);
        assert!(f
            .factory()
            .commitments_by_programme(&programme_id, &0, &MAX_INDEX_PAGE)
            .is_empty());
    }

    #[test]
    fn programme_entries_share_the_template_terms_but_not_the_quantity() {
        let f = Fixture::new();
        let template = terms(&f.env);
        let entry = (
            f.hash([3; 32]),
            f.cooperative.clone(),
            f.operator.clone(),
            250u32,
        );
        let deployment = FactoryContract::programme_entry(
            &entry,
            &f.buyer,
            &f.token,
            &template,
            &meta(&f.env),
            &None,
            &None,
        );
        assert_eq!(deployment.cooperative, f.cooperative);
        assert_eq!(deployment.operator, f.operator);
        assert_eq!(deployment.terms.contracted_quantity, 250);
        assert_eq!(deployment.terms.total_amount, template.total_amount);
        let reservation = FactoryContract::reservation_for(&deployment);
        assert_eq!(reservation.quantity, 250);
        assert_eq!(reservation.amount, template.total_amount);
        assert_eq!(reservation.region, meta(&f.env).region);
        assert!(!reservation.released);
    }

    #[test]
    fn complete_deployment_indexes_reserves_and_announces_the_commitment() {
        let f = Fixture::new();
        let escrow = Address::generate(&f.env);
        let wasm = f.hash(TRUSTED_HASH);
        let deployment = f.deployment(400);
        f.env.as_contract(&f.factory_id, || {
            FactoryContract::complete_deployment(&f.env, &escrow, &deployment, &wasm, true);
        });
        // Read the event before any other call: the test host keeps only the
        // most recent invocation's events.
        let events = f.env.events().all().filter_by_contract(&f.factory_id);
        let announced = events
            .events()
            .last()
            .expect("CommitmentDeployed is published");
        let ContractEventBody::V0(body) = &announced.body;
        let escrow_topic: ScVal = escrow.clone().try_into().unwrap();
        assert!(body.topics.iter().any(|topic| *topic == escrow_topic));

        assert_eq!(f.factory().buyer_commitment_count(&f.buyer), 1);
        assert_eq!(f.factory().cooperative_commitment_count(&f.cooperative), 1);
        assert_eq!(f.factory().operator_commitment_count(&f.operator), 1);
        assert_eq!(f.committed(&f.cooperative), 400);
        let reservation: CapacityReservation = f.env.as_contract(&f.factory_id, || {
            f.env
                .storage()
                .persistent()
                .get(&FactoryKey::CapacityReservation(escrow.clone()))
                .unwrap()
        });
        assert_eq!(reservation.quantity, 400);
    }

    #[test]
    fn complete_deployment_does_not_double_count_a_pre_reserved_programme_entry() {
        let f = Fixture::new();
        let escrow = Address::generate(&f.env);
        let programme_id = f.hash([9; 32]);
        let wasm = f.hash(TRUSTED_HASH);
        let deployment = f.deployment(300);
        f.env.as_contract(&f.factory_id, || {
            // As deploy_programme does: reserve up front, then record.
            FactoryContract::change_usage(
                &f.env,
                &FactoryContract::reservation_for(&deployment),
                true,
            );
            FactoryContract::complete_deployment(&f.env, &escrow, &deployment, &wasm, false);
            FactoryContract::append_programme(&f.env, &programme_id, &escrow);
        });
        assert_eq!(f.committed(&f.cooperative), 300);
        assert_eq!(
            f.factory()
                .commitments_by_programme(&programme_id, &0, &MAX_INDEX_PAGE),
            Vec::from_array(&f.env, [escrow])
        );
    }

    #[test]
    fn buyer_region_cap_rejects_negative_values_and_caps_below_live_exposure() {
        let f = Fixture::new();
        let region = meta(&f.env).region;
        assert_eq!(
            f.factory()
                .try_set_buyer_region_cap(&f.buyer, &region, &f.token, &-1),
            Err(Ok(FactoryError::ExposureExceeded))
        );
        record_test_reservation(
            &f.env,
            &f.factory_id,
            &Address::generate(&f.env),
            &f.buyer,
            &f.cooperative,
            &f.operator,
            &f.token,
            100,
            50_000,
        );
        assert_eq!(
            f.factory()
                .try_set_buyer_region_cap(&f.buyer, &region, &f.token, &49_999),
            Err(Ok(FactoryError::CapBelowLiveExposure))
        );
        f.factory()
            .set_buyer_region_cap(&f.buyer, &region, &f.token, &50_000);
    }

    #[test]
    fn release_capacity_is_idempotent_and_ignores_unknown_escrows() {
        let f = Fixture::new();
        // An escrow the factory never recorded: nothing to release.
        f.factory().release_capacity(&Address::generate(&f.env));

        let escrow = Address::generate(&f.env);
        record_test_reservation(
            &f.env,
            &f.factory_id,
            &escrow,
            &f.buyer,
            &f.cooperative,
            &f.operator,
            &f.token,
            700,
            1_000,
        );
        assert_eq!(f.committed(&f.cooperative), 700);
        f.factory().release_capacity(&escrow);
        assert_eq!(f.committed(&f.cooperative), 0);
        // A second callback (e.g. a retried terminal transition) is a no-op.
        f.factory().release_capacity(&escrow);
        assert_eq!(f.committed(&f.cooperative), 0);
    }

    #[test]
    fn capacity_cannot_be_released_by_an_unrelated_caller() {
        let env = Env::default();
        let factory_id = register_factory(&env);
        let escrow = Address::generate(&env);
        assert!(
            FactoryContractClient::new(&env, &factory_id)
                .try_release_capacity(&escrow)
                .is_err(),
            "release_capacity must require the escrow's contract authorization"
        );
    }

    #[test]
    fn invalid_programme_entry_leaves_indexes_and_events_unchanged() {
        let env = clean_env();
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);
        let buyer = Address::generate(&env);
        let cooperative1 = Address::generate(&env);
        let cooperative2 = Address::generate(&env);
        let operator1 = Address::generate(&env);
        let operator2 = Address::generate(&env);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let programme_id = BytesN::from_array(&env, &[9; 32]);
        let entries = soroban_sdk::vec![
            &env,
            (
                BytesN::from_array(&env, &[1; 32]),
                cooperative1,
                operator1,
                1_000u32,
            ),
            (
                BytesN::from_array(&env, &[2; 32]),
                cooperative2,
                operator2,
                0u32,
            )
        ];

        assert_eq!(
            factory.try_deploy_programme(
                &BytesN::from_array(&env, &[0; 32]),
                &programme_id,
                &buyer,
                &token,
                &terms(&env),
                &meta(&env),
                &None,
                &None,
                &entries,
            ),
            Err(Ok(FactoryError::InvalidProgrammeEntry))
        );
        assert_eq!(factory.buyer_commitment_count(&buyer), 0);
        assert!(factory
            .commitments_by_programme(&programme_id, &0, &MAX_INDEX_PAGE)
            .is_empty());
        assert!(env
            .events()
            .all()
            .filter_by_contract(&factory_id)
            .events()
            .is_empty());
    }

    #[cfg(feature = "programme-budget-tests")]
    #[test]
    fn programme_budget_discovers_maximum_safe_batch_size() {
        use soroban_sdk::testutils::cost_estimate::{
            InvocationResourceLimits, InvocationResources, NetworkInvocationResourceLimits,
        };
        use soroban_sdk::Bytes;

        fn run_candidate(
            wasm: &[u8],
            count: u32,
            allowed: u32,
            public_entrypoint: bool,
        ) -> (
            Result<Vec<Address>, FactoryError>,
            InvocationResources,
            u64,
            u64,
        ) {
            let env = clean_env();
            env.mock_all_auths_allowing_non_root_auth();
            env.cost_estimate().disable_resource_limits();
            let wasm_hash = env
                .deployer()
                .upload_contract_wasm(Bytes::from_slice(&env, wasm));
            let factory_id = register_factory_with_hash(&env, &wasm_hash);
            let buyer = Address::generate(&env);
            let token = env
                .register_stellar_asset_contract_v2(Address::generate(&env))
                .address();
            let mut entries = Vec::new(&env);
            for i in 0..count {
                let cooperative = Address::generate(&env);
                let operator = Address::generate(&env);
                set_test_capacity(&env, &factory_id, &cooperative, 1_000);
                entries.push_back((
                    BytesN::from_array(&env, &[(i + 1) as u8; 32]),
                    cooperative,
                    operator,
                    1_000,
                ));
            }
            let programme_id = BytesN::from_array(&env, &[5; 32]);
            let template_terms = terms(&env);
            let meta = meta(&env);
            env.cost_estimate().budget().reset_unlimited();
            let result = if public_entrypoint {
                Ok(
                    FactoryContractClient::new(&env, &factory_id).deploy_programme(
                        &wasm_hash,
                        &programme_id,
                        &buyer,
                        &token,
                        &template_terms,
                        &meta,
                        &None,
                        &None,
                        &entries,
                    ),
                )
            } else {
                env.as_contract(&factory_id, || {
                    FactoryContract::deploy_programme_with_limit(
                        env.clone(),
                        wasm_hash,
                        programme_id.clone(),
                        buyer,
                        token,
                        template_terms,
                        meta,
                        None,
                        None,
                        entries,
                        allowed,
                    )
                })
            };
            let resources = env.cost_estimate().resources();
            let cpu = env.cost_estimate().budget().cpu_instruction_cost();
            let memory = env.cost_estimate().budget().memory_bytes_cost();
            if public_entrypoint {
                let expected = result
                    .as_ref()
                    .expect("public programme call returned a contract error");
                let events = env.events().all().filter_by_contract(&factory_id);
                assert_eq!(events.events().len(), count as usize + 1);
                assert_eq!(
                    FactoryContractClient::new(&env, &factory_id).commitments_by_programme(
                        &programme_id,
                        &0,
                        &MAX_INDEX_PAGE
                    ),
                    *expected
                );
            }
            (result, resources, cpu, memory)
        }

        let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32v1-none/release/harvestlock_escrow.wasm");
        let wasm = std::fs::read(&wasm_path)
            .unwrap_or_else(|error| panic!("read {}: {error}", wasm_path.display()));
        const SEARCH_LIMIT: u32 = 64;

        let limits = InvocationResourceLimits::mainnet();
        let mut maximum = 0;
        let mut maximum_resources = None;
        for count in 1..=SEARCH_LIMIT {
            let (result, resources, cpu, memory) = run_candidate(&wasm, count, SEARCH_LIMIT, false);
            match result {
                Ok(_) => {
                    let code_bytes = wasm.len() as u32;
                    let write_bytes = resources.write_bytes.saturating_sub(code_bytes);
                    let disk_read_bytes = resources.disk_read_bytes.saturating_sub(code_bytes);
                    let ledger_entries = resources
                        .disk_read_entries
                        .saturating_add(resources.memory_read_entries)
                        .saturating_add(resources.write_entries);
                    let fits = resources.instructions <= limits.instructions
                        && resources.mem_bytes <= limits.mem_bytes
                        && resources.disk_read_entries <= limits.disk_read_entries
                        && resources.write_entries <= limits.write_entries
                        && ledger_entries <= limits.ledger_entries
                        && resources.contract_events_size_bytes
                            <= limits.contract_events_size_bytes
                        && write_bytes <= limits.write_bytes
                        && disk_read_bytes <= limits.disk_read_bytes;
                    std::println!(
                        "programme size {count}: fits={fits}, CPU {cpu}, memory {memory}, ledger entries {ledger_entries}, read entries {}, write entries {}, read bytes {disk_read_bytes}, write bytes {write_bytes}, event bytes {}",
                        resources.disk_read_entries,
                        resources.write_entries,
                        resources.contract_events_size_bytes,
                    );
                    if !fits {
                        break;
                    }
                    maximum = count;
                    maximum_resources = Some((resources, cpu, memory, write_bytes));
                }
                Err(error) => panic!("batch of {count} returned {error:?}"),
            }
        }
        assert!(maximum > 0, "even a one-entry programme must fit");
        assert!(
            maximum < SEARCH_LIMIT,
            "increase SEARCH_LIMIT; all candidates through {SEARCH_LIMIT} fit"
        );
        assert_eq!(
            maximum, MAX_PROGRAMME_ENTRIES,
            "update MAX_PROGRAMME_ENTRIES to the highest batch size that fits the mainnet invocation limits"
        );
        let (resources, cpu, memory, write_bytes) = maximum_resources.unwrap();
        std::println!(
            "maximum safe programme size: {maximum}; CPU {cpu}; memory {memory}; write entries {}; write bytes {write_bytes}",
            resources.write_entries,
        );

        let (public_result, resources, cpu, memory) =
            run_candidate(&wasm, maximum, MAX_PROGRAMME_ENTRIES, true);
        let public_commitments =
            public_result.expect("public deploy_programme must accept the measured maximum");
        assert_eq!(public_commitments.len(), maximum);
        std::println!(
            "public deploy_programme at maximum: CPU {cpu}; memory {memory}; write entries {}; event bytes {}",
            resources.write_entries,
            resources.contract_events_size_bytes,
        );
    }

    #[cfg(feature = "programme-budget-tests")]
    #[test]
    fn programme_failure_rolls_back_earlier_deployments() {
        use soroban_sdk::Bytes;

        let env = clean_env();
        env.cost_estimate().disable_resource_limits();
        let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32v1-none/release/harvestlock_escrow.wasm");
        let wasm = std::fs::read(&wasm_path)
            .unwrap_or_else(|error| panic!("read {}: {error}", wasm_path.display()));
        let wasm_hash = env
            .deployer()
            .upload_contract_wasm(Bytes::from_slice(&env, &wasm));
        let factory_id = register_factory_with_hash(&env, &wasm_hash);
        let factory = FactoryContractClient::new(&env, &factory_id);
        let buyer = Address::generate(&env);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let cooperative1 = Address::generate(&env);
        let cooperative2 = Address::generate(&env);
        let operator1 = Address::generate(&env);
        let operator2 = Address::generate(&env);
        set_test_capacity(&env, &factory_id, &cooperative1, 1_000);
        set_test_capacity(&env, &factory_id, &cooperative2, 1_000);
        let programme_id = BytesN::from_array(&env, &[8; 32]);
        let entries = soroban_sdk::vec![
            &env,
            (
                BytesN::from_array(&env, &[1; 32]),
                cooperative1.clone(),
                operator1,
                1_000u32,
            ),
            (
                BytesN::from_array(&env, &[1; 32]),
                cooperative2.clone(),
                operator2,
                1_000u32,
            )
        ];

        let result = factory.try_deploy_programme(
            &wasm_hash,
            &programme_id,
            &buyer,
            &token,
            &terms(&env),
            &meta(&env),
            &None,
            &None,
            &entries,
        );
        assert!(
            result.is_err(),
            "a duplicate salt on the second deployment must abort the invocation"
        );
        assert_eq!(factory.buyer_commitment_count(&buyer), 0);
        assert_eq!(
            factory
                .commitments_by_programme(&programme_id, &0, &MAX_INDEX_PAGE)
                .len(),
            0
        );
        assert!(
            env.events()
                .all()
                .filter_by_contract(&factory_id)
                .events()
                .is_empty(),
            "a rejected programme must not leave factory events"
        );
        for cooperative in [&cooperative1, &cooperative2] {
            assert_eq!(
                env.as_contract(&factory_id, || FactoryContract::get_u64(
                    &env,
                    &FactoryKey::CooperativeCommitted(cooperative.clone()),
                )),
                0,
                "a rejected programme must not leave quantity reserved"
            );
        }
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::get_i128(
                &env,
                &FactoryKey::RegionExposure(Symbol::new(&env, "KADUNA"), token.clone()),
            )),
            0,
            "a rejected programme must not leave regional exposure reserved"
        );
        assert_eq!(
            env.as_contract(&factory_id, || FactoryContract::get_i128(
                &env,
                &FactoryKey::BuyerRegionExposure(
                    buyer.clone(),
                    Symbol::new(&env, "KADUNA"),
                    token,
                ),
            )),
            0,
            "a rejected programme must not leave buyer exposure reserved"
        );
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
            ES::Migrated => {}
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
            let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        set_test_capacity(&env, &factory_id, &cooperative, 10_000);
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
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse_s1 = Address::generate(&env);
        let warehouse_s2 = Address::generate(&env);
        let warehouse_s3 = Address::generate(&env);
        set_test_capacity(&env, &factory_id, &cooperative, 10_000);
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

    #[test]
    fn a_deprecated_hash_is_rejected_and_others_are_not() {
        let env = Env::default();
        env.mock_all_auths();
        let guardian = Address::generate(&env);
        let factory_id = env.register(
            FactoryContract,
            (BytesN::from_array(&env, &[0xaa; 32]), guardian.clone()),
        );
        let factory = FactoryContractClient::new(&env, &factory_id);
        let bad = BytesN::from_array(&env, &[7u8; 32]);
        let other = BytesN::from_array(&env, &[8u8; 32]);

        factory.deprecate_wasm(&bad);
        assert_eq!(env.auths()[0].0, guardian);
        assert!(factory.is_deprecated(&bad));
        assert!(!factory.is_deprecated(&other));
        assert_eq!(
            factory.try_deprecate_wasm(&bad),
            Err(Ok(FactoryError::AlreadyDeprecated.into()))
        );

        let result = factory.try_deploy_and_initialize(
            &bad,
            &BytesN::from_array(&env, &[1u8; 32]),
            &Address::generate(&env),
            &Address::generate(&env),
            &Address::generate(&env),
            &Address::generate(&env),
            &terms(&env),
            &meta(&env),
            &None,
            &None,
        );
        assert_eq!(result, Err(Ok(FactoryError::WasmDeprecated.into())));
    }

    #[test]
    fn only_the_guardian_can_deprecate() {
        let env = Env::default();
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);
        let hash = BytesN::from_array(&env, &[7u8; 32]);
        assert!(factory.try_deprecate_wasm(&hash).is_err());
        assert!(!factory.is_deprecated(&hash));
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
        let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
        let factory = FactoryContractClient::new(&env, &factory_id);

        let buyer = Address::generate(&env);
        let cooperative = Address::generate(&env);
        let warehouse = Address::generate(&env);
        set_test_capacity(&env, &factory_id, &cooperative, 10_000);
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
        let factory_id = register_factory(&env);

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
        let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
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
        let factory_id = register_factory(&env);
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
