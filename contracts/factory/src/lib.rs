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
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype, xdr::ToXdr,
    Address, BytesN, ContractExecutable, Env, IntoVal, Symbol, Val, Vec,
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

/// Same fields, order and types as `harvestlock_escrow::CommitmentTranches`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentTranches {
    pub advance1: TrancheView,
    pub advance2: TrancheView,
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
    pub price_asset: Symbol,
    pub max_age_secs: u64,
    pub denominated_amount: i128,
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
    /// The derived salt already produced a deployed escrow from this factory
    /// — a retried deploy of the same terms and nonce (#496).
    AlreadyDeployed = 3,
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
    ) -> Result<Address, FactoryError> {
        let salt = Self::derive_salt(&env, &buyer, &cooperative, &terms, &nonce);
        if env
            .storage()
            .persistent()
            .has(&FactoryDataKey::Deployed(salt.clone()))
        {
            return Err(FactoryError::AlreadyDeployed);
        }

        let contract_address = env
            .deployer()
            .with_current_contract(salt.clone())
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

        env.storage()
            .persistent()
            .set(&FactoryDataKey::Deployed(salt), &true);
        Ok(contract_address)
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
        nonce: BytesN<32>,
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
            .deploy_contract(ContractExecutable::Wasm(wasm_hash), ());

        let result = Self::finish_rollover(
            &env,
            new_escrow,
            previous_escrow,
            buyer,
            cooperative,
            warehouse_operator,
            token,
            terms,
            oracle_config,
        );
        if result.is_ok() {
            env.storage()
                .persistent()
                .set(&FactoryDataKey::Deployed(salt), &true);
        }
        result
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

        EscrowRolledOver {
            previous_escrow,
            new_escrow: new_escrow.clone(),
            buyer,
            cooperative,
        }
        .publish(env);

        Ok(new_escrow)
    }

    fn require_once_each(addresses: &[&Address]) {
        for (i, addr) in addresses.iter().enumerate() {
            if addresses[..i].iter().all(|seen| seen != addr) {
                addr.require_auth();
            }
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

    #[test]
    fn factory_can_be_instantiated() {
        let env = Env::default();
        env.mock_all_auths();
        // Smoke test: the factory compiles and can be registered.
        let _factory_id = env.register(FactoryContract, ());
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
            price_asset: Symbol::new(&env, "NGN"),
            max_age_secs: 300,
            denominated_amount: 500_000,
        };
        let theirs = harvestlock_escrow::OracleConfig {
            oracle_contract,
            price_asset: Symbol::new(&env, "NGN"),
            max_age_secs: 300,
            denominated_amount: 500_000,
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

    /// #496: `predict_address` matches the deterministic deploy address for
    /// the derived salt, and is sensitive to parties, terms and nonce.
    #[test]
    fn predict_address_matches_derived_deploy_address_and_depends_on_inputs() {
        let env = clean_env();
        let factory_id = env.register(FactoryContract, ());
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
        let factory_id = env.register(FactoryContract, ());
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
            Err(Ok(FactoryError::AlreadyDeployed))
        );
    }

    // ---------- #450: multi-season rollover tests ----------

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
}
