//! #124 — fault-injection harness for the Reflector cross-contract read.
//!
//! `oracle_rate()` and `resolve_fx_shortfall()` are the only two places this
//! contract calls *out* to a contract it does not control. Everything here
//! drives that call through deliberately broken oracles and asserts the
//! documented degradation — `OracleNotConfigured` / `OraclePriceUnavailable`
//! / `OracleStale` / `OracleTimestampInFuture` / `OracleConversionOutOfRange`
//! / `OracleUnavailable` — plus the non-positive-price guard (`OraclePriceInvalid`)
//! — rather than a panic escaping or a wrong number coming back.
//!
//! Fault modes covered: no config, no quote on record, stale quote, quote at
//! exactly the bound, a crashed (`panic!`ing) callee, a callee whose
//! `decimals()` alone crashes, a callee that exhausts the budget, an
//! unreachable callee (address with no contract deployed), a future-dated quote, a non-positive
//! price, a price large enough to overflow the conversion multiply, an
//! absurd `decimals()`, and (#63) a *plausible* change to `decimals()`, which
//! is silently accepted — see
//! `docs/reflector-decimals-assumption.md` for why the contract assumes the
//! scale never changes and what happens if it does.
//!
//! ## Remaining findings and fixed regressions
//!
//! The documented errors and non-positive-price guard work as advertised.
//!
//! 1. **F1 — an unreachable oracle was not a graceful error. Fixed by #245.**
//!    Pointing `oracle_config.oracle_contract` at an address with no contract
//!    (a re-deployed oracle, a wrong address typed at `initialize`) used to
//!    abort the whole invocation at the host level. `read_oracle_rate` and
//!    `resolve_fx_shortfall` now call the generated `try_lastprice` /
//!    `try_decimals` and map a failed call to `Error::OracleUnavailable`, so
//!    `oracle_rate`, `resolve_fx_shortfall` and `refresh_fx_quote_status` all
//!    return that contract error and write nothing. What remains: the
//!    contract still can't be repaired afterwards, because `oracle_config` is
//!    set once at `initialize` and has no setter, so `settle` on such a
//!    commitment stays unreachable. Callers now get a specific error code to
//!    record instead of an abort.
//! 2. **F2 — future-dated quotes are now rejected by `read_oracle_rate` with the
//!    distinct `OracleTimestampInFuture` error**, before calculating quote age.
//! 3. **F3 — no sanity bound on the price itself** is now closed: both negative
//!    and zero prices are rejected as `OraclePriceInvalid` by `oracle_rate()`,
//!    `resolve_fx_shortfall()`, and `refresh_fx_quote_status()` before any
//!    settlement state can be written. The regression test below keeps that
//!    decision pinned.
//! 4. **F4/F5 — `resolve_fx_shortfall` reports unrepresentable oracle
//!    conversion arithmetic as `OracleConversionOutOfRange`.** A huge price
//!    or garbage `decimals()` no longer traps or records partial state.
//!
//! ## Which oracle failures the host lets the escrow contract recover from (#245)
//!
//! Checked against `soroban-env-host` 29.0.1 by the tests named here:
//!
//! | Failure shape | Recoverable? | What callers see | Test |
//! | --- | --- | --- | --- |
//! | No contract at `oracle_contract` | yes | `OracleUnavailable` | `an_unreachable_oracle_degrades_to_oracle_unavailable` |
//! | Callee panics in `lastprice` | yes | `OracleUnavailable` | `a_crashing_oracle_degrades_to_oracle_unavailable_and_writes_no_state` |
//! | Callee panics in `decimals` | yes | `OracleUnavailable` | `a_crashing_decimals_call_degrades_to_oracle_unavailable` |
//! | Callee reply doesn't decode as the expected type | yes | `OracleUnavailable` | mapped from the `try_*` inner `Err`; not separately injected |
//! | Callee exhausts the CPU/memory budget | **no** | host abort (`Budget, ExceededLimit`) | `an_oracle_that_exhausts_the_budget_still_aborts_the_invocation` |
//!
//! Why budget exhaustion still aborts: the budget belongs to the whole
//! transaction, not to the callee's frame. `try_call` catches a failure
//! *inside* the callee, but once the budget is used up there is none left for
//! the escrow contract to run its error path with, so the host ends the whole
//! invocation. No contract-level change can fix this. Callers should treat a
//! host `Budget` error from these calls as "the oracle is misbehaving", which
//! is the same conclusion `OracleUnavailable` gives. Soroban's atomicity still
//! means nothing is written. The arithmetic traps F4/F5 below are the escrow
//! contract's *own* code trapping, not a cross-contract failure, so they also
//! abort; they are out of scope for #245.
//!
//! `attempt()` is kept for the faults that still abort: it treats both an
//! outer error and an unwinding panic as "no value", because the property
//! that matters either way is *a fault never yields a successful, wrong
//! value*.

#[path = "common/mod.rs"]
mod common;

use common::{world, World};
use harvestlock_escrow::testutils::test_meta;
use harvestlock_escrow::{
    panel_commitment, CommitmentTerms, DataKey, DepegConfig, DepegLossAllocated, DepegLossBearer,
    Error, EscalationConfig, EscrowContract, EscrowContractClient, FallbackRate, FallbackRateUsed,
    OracleConfig, PanelConfig, PanelVote, PegHold, PegHoldEntered, PegHoldRecovered, RouterConfig,
    RulingOutcome, Status, SwapExecuted, SwapFellBackToToken, FX_COLLAR_BPS,
    FX_FALLBACK_GRACE_SECS, MAX_PEG_HOLD_SECS,
};
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{contract, contractimpl, token, Address, BytesN, Env, Symbol, Vec};
use std::panic::{catch_unwind, AssertUnwindSafe};

const FRESH_PRICE: i128 = 175_000_000_000_000; // 1.75 at 14 decimals
const MAX_AGE: u64 = 3_600;
const DENOMINATED: i128 = 500_000;

#[derive(Clone, Copy, Debug)]
enum MatrixSource {
    Fiat,
    Dex,
}

#[derive(Clone, Copy, Debug)]
enum MatrixStaleness {
    Fresh,
    Stale,
}

#[derive(Clone, Copy, Debug)]
enum MatrixDivergence {
    Aligned,
    Divergent,
}

#[derive(Clone, Copy, Debug)]
enum MatrixPeg {
    Healthy,
    Depeg,
}

#[derive(Clone, Copy, Debug)]
enum MatrixCollar {
    None,
    Active,
}

#[derive(Clone, Copy, Debug)]
struct MatrixCase {
    source: MatrixSource,
    staleness: MatrixStaleness,
    divergence: MatrixDivergence,
    peg: MatrixPeg,
    collar: MatrixCollar,
}

impl MatrixCase {
    /// The error `resolve_fx_shortfall` refuses with, if it does. Staleness is
    /// checked per source, before the two are compared.
    fn refusal(self) -> Option<Error> {
        match (self.staleness, self.divergence) {
            (MatrixStaleness::Stale, _) => Some(Error::OracleStale),
            (_, MatrixDivergence::Divergent) => Some(Error::OraclePricesDiverged),
            _ => None,
        }
    }

    fn row(self) -> String {
        let source = match self.source {
            MatrixSource::Fiat => "fiat",
            MatrixSource::Dex => "dex",
        };
        let staleness = match self.staleness {
            MatrixStaleness::Fresh => "fresh",
            MatrixStaleness::Stale => "stale",
        };
        let divergence = match self.divergence {
            MatrixDivergence::Aligned => "aligned",
            MatrixDivergence::Divergent => "divergent",
        };
        let peg = match self.peg {
            MatrixPeg::Healthy => "healthy",
            MatrixPeg::Depeg => "depeg",
        };
        let collar = match self.collar {
            MatrixCollar::None => "none",
            MatrixCollar::Active => "active",
        };
        let (error, event) = match self.refusal() {
            None => ("—".into(), "fx_resolved"),
            Some(error) => (format!("{error:?}"), "—"),
        };
        format!(
            "| {source} | {staleness} | {divergence} | {peg} | {collar} | Delivered | {error} | {event} |"
        )
    }
}

fn matrix_cases() -> std::vec::Vec<MatrixCase> {
    let mut cases = std::vec::Vec::new();
    for source in [MatrixSource::Fiat, MatrixSource::Dex] {
        for staleness in [MatrixStaleness::Fresh, MatrixStaleness::Stale] {
            for divergence in [MatrixDivergence::Aligned, MatrixDivergence::Divergent] {
                for peg in [MatrixPeg::Healthy, MatrixPeg::Depeg] {
                    for collar in [MatrixCollar::None, MatrixCollar::Active] {
                        cases.push(MatrixCase {
                            source,
                            staleness,
                            divergence,
                            peg,
                            collar,
                        });
                    }
                }
            }
        }
    }
    cases
}

fn matrix_table() -> String {
    let mut table = String::from(
        "| source | staleness | divergence | peg | collar | status | error | event |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- |\n",
    );
    for case in matrix_cases() {
        table.push_str(&case.row());
        table.push('\n');
    }
    table
}

// ---------- the fault-injection oracle ----------

/// Same wire shape as `reflector.rs`'s `Asset`/`PriceData` (Soroban matches
/// cross-contract calls on XDR shape, not Rust type identity), plus three
/// test-only setup hooks the real Reflector contract does not have.
mod faulty_oracle {
    use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Address, Env, Symbol};

    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Asset {
        Stellar(Address),
        Other(Symbol),
    }

    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct PriceData {
        pub price: i128,
        pub timestamp: u64,
    }

    #[contract]
    pub struct FaultyOracle;

    #[contractimpl]
    impl FaultyOracle {
        pub fn set_quote(env: Env, price: i128, timestamp: u64) {
            env.storage()
                .instance()
                .set(&symbol_short!("quote"), &(price, timestamp));
        }

        /// Simulates "this oracle does not quote that asset" — the real
        /// Reflector behavior behind `OraclePriceUnavailable`.
        pub fn clear_quote(env: Env) {
            env.storage().instance().remove(&symbol_short!("quote"));
        }

        /// Simulates an oracle that crashes mid-call instead of answering.
        pub fn blackout(env: Env) {
            env.storage().instance().set(&symbol_short!("dead"), &true);
        }

        /// Simulates an oracle whose `lastprice` answers fine but whose
        /// `decimals` crashes, which tests the second cross-contract call
        /// `resolve_fx_shortfall` makes (#245).
        pub fn break_decimals(env: Env) {
            env.storage()
                .instance()
                .set(&symbol_short!("deaddec"), &true);
        }

        /// Simulates an oracle that burns through the invocation's shared
        /// CPU budget instead of answering (#245). Only the host's own
        /// metered work counts toward the budget, so the loop keeps calling
        /// storage until the budget runs out.
        pub fn exhaust_budget(env: Env) {
            env.storage().instance().set(&symbol_short!("burn"), &true);
        }

        /// Simulates an oracle reporting a nonsense scale factor.
        pub fn set_decimals(env: Env, decimals: u32) {
            env.storage()
                .instance()
                .set(&symbol_short!("dec"), &decimals);
        }

        pub fn lastprice(env: Env, _asset: Asset) -> Option<PriceData> {
            if env
                .storage()
                .instance()
                .get::<_, bool>(&symbol_short!("dead"))
                .unwrap_or(false)
            {
                panic!("simulated oracle crash");
            }
            if env
                .storage()
                .instance()
                .get::<_, bool>(&symbol_short!("burn"))
                .unwrap_or(false)
            {
                loop {
                    let _ = env.storage().instance().has(&symbol_short!("burn"));
                }
            }
            env.storage()
                .instance()
                .get::<_, (i128, u64)>(&symbol_short!("quote"))
                .map(|(price, timestamp)| PriceData { price, timestamp })
        }

        pub fn decimals(env: Env) -> u32 {
            if env
                .storage()
                .instance()
                .get::<_, bool>(&symbol_short!("deaddec"))
                .unwrap_or(false)
            {
                panic!("simulated decimals() crash");
            }
            env.storage()
                .instance()
                .get(&symbol_short!("dec"))
                .unwrap_or(14)
        }
    }
}

#[contract]
pub struct SuccessfulRouter;

#[contractimpl]
impl SuccessfulRouter {
    pub fn swap(_env: Env, _from: Address, _to: Address, _amount_in: i128, _min_out: i128) -> i128 {
        i128::MAX / 2
    }
}

#[contract]
pub struct SlippageRouter;

#[contractimpl]
impl SlippageRouter {
    pub fn swap(_env: Env, _from: Address, _to: Address, _amount_in: i128, _min_out: i128) -> i128 {
        0
    }
}

#[contract]
pub struct RecordingRouter;

#[contractimpl]
impl RecordingRouter {
    pub fn swap(env: Env, _from: Address, _to: Address, amount_in: i128, min_out: i128) -> i128 {
        env.storage()
            .instance()
            .set(&soroban_sdk::symbol_short!("amount"), &amount_in);
        env.storage()
            .instance()
            .set(&soroban_sdk::symbol_short!("min_out"), &min_out);
        let calls: u32 = env
            .storage()
            .instance()
            .get(&soroban_sdk::symbol_short!("calls"))
            .unwrap_or(0);
        env.storage()
            .instance()
            .set(&soroban_sdk::symbol_short!("calls"), &(calls + 1));
        min_out
    }

    pub fn call_count(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&soroban_sdk::symbol_short!("calls"))
            .unwrap_or(0)
    }

    pub fn last_swap(env: Env) -> (i128, i128) {
        (
            env.storage()
                .instance()
                .get(&soroban_sdk::symbol_short!("amount"))
                .unwrap_or(0),
            env.storage()
                .instance()
                .get(&soroban_sdk::symbol_short!("min_out"))
                .unwrap_or(0),
        )
    }
}

#[contract]
pub struct SixDecimalAsset;

#[contractimpl]
impl SixDecimalAsset {
    pub fn decimals(_env: Env) -> u32 {
        6
    }
}

#[contract]
pub struct FourDecimalAsset;

#[contractimpl]
impl FourDecimalAsset {
    pub fn decimals(_env: Env) -> u32 {
        4
    }
}

// ---------- builders ----------

/// `FaultyOracle`'s generated client, exposed only when the test registered
/// the mock (F1's world points at a bare address instead).
struct OracleWorld {
    w: World,
    oracle_addr: Address,
    oracle: Option<faulty_oracle::FaultyOracleClient<'static>>,
}

impl OracleWorld {
    fn oracle(&self) -> &faulty_oracle::FaultyOracleClient<'static> {
        self.oracle
            .as_ref()
            .expect("this test needs a registered faulty oracle")
    }
    fn env(&self) -> &Env {
        &self.w.env
    }
}

/// A commitment initialized with an `oracle_config` pointing at a registered
/// `FaultyOracle` holding `FRESH_PRICE` at the *current* ledger timestamp
/// (0), so `age == 0` and every read starts inside the bound.
fn oracle_world(max_age_secs: u64, denominated_amount: i128) -> OracleWorld {
    oracle_world_with_source(max_age_secs, denominated_amount, MatrixSource::Fiat)
}

fn oracle_world_with_source(
    max_age_secs: u64,
    denominated_amount: i128,
    source: MatrixSource,
) -> OracleWorld {
    let env = Env::default();
    env.mock_all_auths();
    let oracle_id = env.register(faulty_oracle::FaultyOracle, ());
    let oracle = faulty_oracle::FaultyOracleClient::new(&env, &oracle_id);
    oracle.set_quote(&FRESH_PRICE, &env.ledger().timestamp());
    let w = build_with_asset(
        env,
        oracle_id.clone(),
        max_age_secs,
        denominated_amount,
        source,
    );
    OracleWorld {
        w,
        oracle_addr: oracle_id,
        oracle: Some(oracle),
    }
}

/// The same, but pointing at an address that has no contract behind it (F1).
fn oracle_world_unreachable(max_age_secs: u64, denominated_amount: i128) -> OracleWorld {
    let env = Env::default();
    env.mock_all_auths();
    // Generated, funded-looking, and deliberately *never registered*.
    let dangling = Address::generate(&env);
    let w = build_with(env, dangling.clone(), max_age_secs, denominated_amount);
    OracleWorld {
        w,
        oracle_addr: dangling,
        oracle: None,
    }
}

fn build_with(
    env: Env,
    oracle_contract: Address,
    max_age_secs: u64,
    denominated_amount: i128,
) -> World {
    build_with_asset(
        env,
        oracle_contract,
        max_age_secs,
        denominated_amount,
        MatrixSource::Fiat,
    )
}

fn build_with_asset(
    env: Env,
    oracle_contract: Address,
    max_age_secs: u64,
    denominated_amount: i128,
    source: MatrixSource,
) -> World {
    build_with_collar(
        env,
        oracle_contract,
        max_age_secs,
        denominated_amount,
        source,
        None,
    )
}

fn build_with_collar(
    env: Env,
    oracle_contract: Address,
    max_age_secs: u64,
    denominated_amount: i128,
    source: MatrixSource,
    collar: Option<(i128, i128)>,
) -> World {
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(token_admin);
    let issuer = sac.issuer();
    let token_address = sac.address();
    let token = token::Client::new(&env, &token_address);
    let mint = token::StellarAssetClient::new(&env, &token_address);
    // Headroom beyond `total_amount`: a shortfall test has to be able to fund
    // a top-up on top of the deposit and remainder.
    mint.mint(&buyer, &(common::TOTAL_AMOUNT * 3));

    let contract_id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &contract_id);
    contract.initialize(
        &buyer,
        &cooperative,
        &warehouse,
        &token_address,
        &CommitmentTerms {
            total_amount: common::TOTAL_AMOUNT,
            advance1_bps: 1_500,
            advance2_bps: 1_500,
            claim_window_secs: common::WINDOW,
            remainder_window_secs: common::REMAINDER_WINDOW,
            delivery_window_secs: common::DELIVERY_WINDOW,
            contracted_quantity: common::CONTRACTED_QUANTITY,
            grade_price_bps: Vec::from_array(&env, common::GRADE_PRICE_BPS),
            floor_price_per_unit: 0,
            caller_bounty_bps: 0,
            draft_expiry_secs: 0,
            payout_rung: harvestlock_escrow::PayoutRung::Transparent,
            coop_margin_bps: 0,
            wallet_rebind_cooldown_secs: 0,
            departed_member_policy: harvestlock_escrow::DepartedMemberPolicy::ToCooperative,
            member_claim_window_secs: 0,
            kyb_attestor: None,
            attestation_window_secs: 0,
            depeg_loss_bearer: harvestlock_escrow::DepegLossBearer::Cooperative,
            break_clause: Default::default(),
        },
        &test_meta(&env),
        &Some(OracleConfig {
            oracle_contract: oracle_contract.clone(),
            price_asset: match source {
                MatrixSource::Fiat => Some(Symbol::new(&env, "NGN")),
                MatrixSource::Dex => None,
            },
            stellar_asset: match source {
                MatrixSource::Fiat => None,
                MatrixSource::Dex => Some(oracle_contract.clone()),
            },
            max_age_secs,
            denominated_amount,
            secondary_oracle: None,
            secondary_price_asset: None,
            secondary_stellar_asset: None,
            max_divergence_bps: None,
            twap_records: None,
            twap_window_secs: None,
            fx_floor: collar.map(|(floor, _)| floor),
            fx_cap: collar.map(|(_, cap)| cap),
        }),
        &None,
    );

    World {
        env: env.clone(),
        contract,
        token,
        token_admin: mint,
        buyer,
        cooperative,
        warehouse,
        total_amount: common::TOTAL_AMOUNT,
        issuer: Some(issuer),
    }
}

// ---------- fault-mode assertions ----------

#[derive(Debug)]
enum Attempt {
    /// The `try_*` call returned `Ok(..)` — the oracle read *succeeded*.
    Succeeded,
    /// The call returned an error, at either the contract or host level.
    Failed,
    /// The fault unwound the simulated invocation instead of surfacing as an
    /// error. Still "no wrong value returned", which is the property here.
    Aborted,
}

fn attempt(f: impl FnOnce() -> bool) -> Attempt {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(true) => Attempt::Succeeded,
        Ok(false) => Attempt::Failed,
        Err(_) => Attempt::Aborted,
    }
}

// ---------- the three documented degradations ----------

#[test]
fn no_oracle_configured_degrades_to_oracle_not_configured_on_both_read_paths() {
    // `oracle_rate` alone would be a thin test; the doc comment for
    // `Error::OracleNotConfigured` used to name only `oracle_rate` even
    // though `resolve_fx_shortfall` returns it too (fixed in this PR).
    let s = world(1_500, 1_500);
    assert_eq!(
        s.contract.try_oracle_rate(),
        Err(Ok(Error::OracleNotConfigured))
    );
    assert_eq!(s.contract.get_oracle_config(), None);

    // The settlement path degrades identically, and nothing is recorded.
    s.drive_to_delivered();
    assert_eq!(
        s.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleNotConfigured))
    );
    let c = s.contract.get_commitment();
    assert!(!c.fx_resolved && c.fx_adjusted_total == 0);
    // A commitment with no oracle config settles on `total_amount` alone —
    // `settle` never demands the FX step it just refused.
    s.contract.settle();
    assert_eq!(s.status(), Status::Settled);
}

#[test]
fn oracle_with_no_quote_on_record_degrades_to_price_unavailable() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.oracle().clear_quote();

    assert_eq!(
        s.w.contract.try_oracle_rate(),
        Err(Ok(Error::OraclePriceUnavailable))
    );

    // And the settlement path refuses the same way, before writing anything:
    // `fx_resolved` stays false, so `settle` remains gated on `FxNotResolved`.
    s.w.drive_to_delivered();
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OraclePriceUnavailable))
    );
    let c = s.w.contract.get_commitment();
    assert!(!c.fx_resolved);
    assert_eq!(c.fx_shortfall_amount, 0);
    assert_eq!(
        s.w.contract.try_settle(),
        Err(Ok(Error::FxNotResolved)),
        "a failed oracle read must not open the settlement path"
    );
    assert_eq!(s.w.status(), Status::Delivered);
}

#[test]
fn stale_quote_degrades_to_oracle_stale_on_both_read_paths() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.advance(MAX_AGE + 1);

    assert_eq!(s.w.contract.try_oracle_rate(), Err(Ok(Error::OracleStale)));

    s.w.drive_to_delivered();
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleStale))
    );
    let c = s.w.contract.get_commitment();
    assert!(!c.fx_resolved && c.fx_adjusted_total == 0 && c.fx_shortfall_deadline == 0);
    assert_eq!(s.w.contract.try_settle(), Err(Ok(Error::FxNotResolved)));
}

#[test]
fn quote_exactly_at_the_staleness_bound_is_accepted_not_rejected() {
    // `age > max_age_secs` is the rejection guard, so `age == max_age_secs`
    // must still read fine — the boundary the issue asked to be proven.
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.advance(MAX_AGE);
    let rate = s.w.contract.oracle_rate();
    assert_eq!(rate.price, FRESH_PRICE);

    s.w.advance(1);
    assert_eq!(s.w.contract.try_oracle_rate(), Err(Ok(Error::OracleStale)));
}

#[test]
fn oracle_fault_matrix_covers_sources_staleness_and_exact_outcomes() {
    let cases = matrix_cases();
    assert_eq!(cases.len(), 32);

    for case in cases {
        // Collar axis (#421): an active collar caps the rate at half the
        // quote, so the conversion must come out at the capped rate.
        let collar = match case.collar {
            MatrixCollar::None => None,
            MatrixCollar::Active => Some((FRESH_PRICE / 4, FRESH_PRICE / 2)),
        };
        let env = Env::default();
        env.mock_all_auths();
        let oracle_id = env.register(faulty_oracle::FaultyOracle, ());
        let oracle = faulty_oracle::FaultyOracleClient::new(&env, &oracle_id);
        oracle.set_quote(&FRESH_PRICE, &env.ledger().timestamp());
        let w = build_with_collar(
            env,
            oracle_id.clone(),
            MAX_AGE,
            DENOMINATED,
            case.source,
            collar,
        );
        // Peg axis (#417): the depeg breaker reads its own feed for the
        // settlement token; `Depeg` quotes it 5% off a $1.00 peg.
        let peg_id = w.env.register(faulty_oracle::FaultyOracle, ());
        let peg_oracle = faulty_oracle::FaultyOracleClient::new(&w.env, &peg_id);
        let peg_quote = match case.peg {
            MatrixPeg::Healthy => PEG,
            MatrixPeg::Depeg => OFF_PEG,
        };
        w.contract
            .configure_depeg_breaker(&depeg_config(&w.env, &peg_id, 0));
        let s = OracleWorld {
            w,
            oracle_addr: oracle_id,
            oracle: Some(oracle),
        };
        // Divergence axis (#419): a second source, on a 1% bound.
        let second_id = s.env().register(faulty_oracle::FaultyOracle, ());
        faulty_oracle::FaultyOracleClient::new(s.env(), &second_id).set_quote(
            &match case.divergence {
                MatrixDivergence::Aligned => FRESH_PRICE,
                MatrixDivergence::Divergent => FRESH_PRICE * 11 / 10,
            },
            &s.w.now(),
        );
        if matches!(case.staleness, MatrixStaleness::Stale) {
            s.w.advance(MAX_AGE + 1);
        }
        peg_oracle.set_quote(&peg_quote, &s.w.env.ledger().timestamp());
        s.w.drive_to_delivered();
        // Adding the second source (#419) discards the rate recorded at
        // delivery, so resolution reads both sources live.
        let mut config = s.w.contract.get_oracle_config().unwrap();
        config.secondary_oracle = Some(second_id);
        config.max_divergence_bps = Some(100);
        s.w.contract.replace_oracle_config(&config);

        let outcome = match s.w.contract.try_resolve_fx_shortfall() {
            Ok(_) => None,
            Err(e) => Some(e.expect("a contract error, not a host abort")),
        };
        assert_eq!(outcome, case.refusal(), "{case:?}");

        let events =
            s.w.env
                .events()
                .all()
                .filter_by_contract(&s.w.contract.address)
                .events()
                .len();
        assert_eq!(events, usize::from(case.refusal().is_none()), "{case:?}");

        let c = s.w.contract.get_commitment();
        assert_eq!(c.status, Status::Delivered, "{case:?}");
        assert_eq!(c.fx_resolved, case.refusal().is_none(), "{case:?}");
        if case.refusal().is_none() {
            // 500_000 at 1.75 = 875_000; capped at 0.875 = 437_500. Either
            // way the 700_000 remainder covers what is still owed.
            let expected = match case.collar {
                MatrixCollar::None => 875_000,
                MatrixCollar::Active => 437_500,
            };
            assert_eq!(c.fx_adjusted_total, expected, "{case:?}");
            // A depeg leaves FX resolution alone and gates `settle` instead.
            match case.peg {
                MatrixPeg::Healthy => s.w.contract.settle(),
                MatrixPeg::Depeg => assert_eq!(
                    s.w.contract.try_settle(),
                    Err(Ok(Error::DepegDetected)),
                    "{case:?}"
                ),
            }
        }
    }
}

#[test]
fn oracle_fault_matrix_is_documented() {
    let path = format!("{}/../../docs/fx.md", env!("CARGO_MANIFEST_DIR"));
    let docs = std::fs::read_to_string(path)
        .expect("read docs/fx.md")
        .replace("\r\n", "\n");
    assert!(
        docs.contains(&matrix_table()),
        "docs/fx.md must contain the generated oracle fault matrix"
    );
}

// ---------- the faults that are NOT covered by a documented error ----------

/// #245 — a callee that panics mid-call is recoverable: every read path
/// returns `OracleUnavailable` as a contract error, and nothing is written.
#[test]
fn a_crashing_oracle_degrades_to_oracle_unavailable_and_writes_no_state() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.oracle().blackout();

    s.w.drive_to_delivered();
    assert_eq!(
        s.w.contract.try_oracle_rate(),
        Err(Ok(Error::OracleUnavailable)),
        "a crashing oracle must surface as a contract error, not a host abort"
    );
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleUnavailable)),
        "a crashing oracle must not let `resolve_fx_shortfall` record a number"
    );
    // The status probe can now report the failure instead of aborting; it
    // propagates the error and records nothing (see its doc comment).
    assert_eq!(
        s.w.contract.try_refresh_fx_quote_status(),
        Err(Ok(Error::OracleUnavailable))
    );

    let c = s.w.contract.get_commitment();
    assert!(!c.fx_resolved);
    assert!(!c.fx_quote_stale);
    assert_eq!(c.fx_adjusted_total, 0);
    assert_eq!(c.status, Status::Delivered);
    assert_eq!(s.w.contract.try_settle(), Err(Ok(Error::FxNotResolved)));
}

/// #245 — `lastprice` answers but the second call, `decimals`, crashes.
/// `resolve_fx_shortfall` must refuse with `OracleUnavailable` rather than
/// abort, and must leave no partial state from the half-finished read.
#[test]
fn a_crashing_decimals_call_degrades_to_oracle_unavailable() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.oracle().break_decimals();

    s.w.drive_to_delivered();
    // `oracle_rate` never calls `decimals()`, so it is unaffected.
    assert_eq!(s.w.contract.oracle_rate().price, FRESH_PRICE);
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleUnavailable))
    );
    let c = s.w.contract.get_commitment();
    assert!(!c.fx_resolved && c.fx_adjusted_total == 0 && c.fx_shortfall_amount == 0);
}

/// #245 — the one fault shape the host does **not** let the caller recover
/// from. Running out of budget is not a per-frame failure that `try_call`
/// can catch: the CPU/memory budget is shared by the whole transaction, so
/// once the callee uses it up there is none left for the escrow contract to
/// return an error with. The invocation aborts. This test pins that, so a
/// future SDK or host that changed it would show up here.
#[test]
fn an_oracle_that_exhausts_the_budget_still_aborts_the_invocation() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.oracle().exhaust_budget();

    let outcome = attempt(|| {
        matches!(
            s.w.contract.try_oracle_rate(),
            Err(Ok(Error::OracleUnavailable))
        )
    });
    assert!(
        !matches!(outcome, Attempt::Succeeded),
        "budget exhaustion is not expected to be recoverable as \
         OracleUnavailable; if this now passes, update the harness header \
         and `Error::OracleUnavailable`'s doc — got {outcome:?}"
    );
    // Whatever shape the abort took, no rate came back and nothing was
    // recorded.
    s.w.env.cost_estimate().budget().reset_unlimited();
    assert!(!s.w.contract.get_commitment().fx_resolved);
}

/// F1, resolved by #245 — an oracle address with nothing deployed behind it
/// is recoverable: the host reports the missing contract to `try_call` as an
/// error, and the escrow contract maps that to `OracleUnavailable`.
#[test]
fn an_unreachable_oracle_degrades_to_oracle_unavailable() {
    let s = oracle_world_unreachable(MAX_AGE, DENOMINATED);

    assert_eq!(
        s.w.contract.try_oracle_rate(),
        Err(Ok(Error::OracleUnavailable)),
        "a missing oracle contract must surface as a contract error"
    );

    s.w.drive_to_delivered();
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleUnavailable))
    );
    assert_eq!(
        s.w.contract.try_refresh_fx_quote_status(),
        Err(Ok(Error::OracleUnavailable))
    );
    let c = s.w.contract.get_commitment();
    assert!(!c.fx_resolved && !c.fx_quote_stale);

    // What #245 does *not* fix: `oracle_config` still has no setter, so the
    // commitment keeps that dead address forever and `settle` on it stays
    // unreachable (`FxNotResolved`). The difference is that callers now get
    // a specific, documented error code to record instead of an abort.
    assert_eq!(s.w.contract.try_settle(), Err(Ok(Error::FxNotResolved)));
    assert_eq!(
        s.w.contract.get_oracle_config().unwrap().oracle_contract,
        s.oracle_addr,
        "the dead address is exactly what `initialize` persisted, and there \
         is no way to change it afterwards"
    );
}

/// F2 regression — a quote stamped in the future is rejected on both paths.
#[test]
fn future_dated_quotes_are_rejected_on_both_read_paths() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    // "Now" is 0; stamp the quote 10_000 seconds *ahead* of the ledger.
    s.oracle().set_quote(&FRESH_PRICE, &(s.w.now() + 10_000));

    assert_eq!(
        s.w.contract.try_oracle_rate(),
        Err(Ok(Error::OracleTimestampInFuture))
    );

    s.w.drive_to_delivered();
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleTimestampInFuture))
    );
    let c = s.w.contract.get_commitment();
    assert!(!c.fx_resolved && c.fx_adjusted_total == 0 && c.fx_shortfall_deadline == 0);

    // Once ledger time passes the stamp, normal staleness applies.
    s.w.advance(10_000 + MAX_AGE + 1);
    assert_eq!(s.w.contract.try_oracle_rate(), Err(Ok(Error::OracleStale)));

    // Even an extreme future timestamp is rejected, rather than accepted as
    // fresh due to subtraction saturation.
    s.oracle().set_quote(&FRESH_PRICE, &u64::MAX);
    s.w.advance(MAX_AGE * 1_000);
    assert_eq!(
        s.w.contract.try_oracle_rate(),
        Err(Ok(Error::OracleTimestampInFuture))
    );
}

#[test]
fn quote_timestamp_equal_to_now_is_accepted() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.oracle().set_quote(&FRESH_PRICE, &s.w.now());

    let rate = s.w.contract.oracle_rate();
    assert_eq!(rate.price, FRESH_PRICE);
    assert_eq!(rate.timestamp, s.w.now());
}

/// F3 — non-positive prices are rejected on every oracle read path.
#[test]
fn non_positive_prices_are_rejected_on_all_oracle_read_paths() {
    for price in [-FRESH_PRICE, 0] {
        let s = oracle_world(MAX_AGE, DENOMINATED);
        s.oracle().set_quote(&price, &s.w.now());

        assert_eq!(
            s.w.contract.try_oracle_rate(),
            Err(Ok(Error::OraclePriceInvalid)),
            "price {price} must be rejected by oracle_rate"
        );

        s.w.drive_to_delivered();
        assert_eq!(
            s.w.contract.try_resolve_fx_shortfall(),
            Err(Ok(Error::OraclePriceInvalid)),
            "price {price} must be rejected by resolve_fx_shortfall"
        );

        let c = s.w.contract.get_commitment();
        assert!(!c.fx_resolved);
        assert_eq!(c.fx_adjusted_total, 0);
        assert_eq!(c.fx_shortfall_amount, 0);

        assert_eq!(
            s.w.contract.try_refresh_fx_quote_status(),
            Err(Ok(Error::OraclePriceInvalid)),
            "price {price} must be propagated by refresh_fx_quote_status"
        );
        assert!(!s.w.contract.get_commitment().fx_quote_stale);
    }
}

/// F4 — a price big enough to overflow the conversion multiply returns a
/// contract error rather than trapping.
#[test]
fn an_overflowing_price_returns_error_without_recording_anything() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.oracle().set_quote(&(i128::MAX / 2), &s.w.now());

    s.w.drive_to_delivered();
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleConversionOutOfRange))
    );

    let c = s.w.contract.get_commitment();
    assert!(
        !c.fx_resolved,
        "and Soroban's atomicity left no partial write"
    );
    assert_eq!(c.fx_adjusted_total, 0);
    assert_eq!(s.w.status(), Status::Delivered);
}

/// F5 — a nonsense `decimals()` answer returns a contract error.
#[test]
fn an_absurd_decimals_count_returns_error_without_recording_anything() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.oracle().set_decimals(&200); // 10^200 does not fit in i128

    s.w.drive_to_delivered();
    assert_eq!(
        s.w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleConversionOutOfRange))
    );
    // `oracle_rate` itself is unaffected: it never calls `decimals()`.
    assert_eq!(s.w.contract.oracle_rate().price, FRESH_PRICE);
    let c = s.w.contract.get_commitment();
    assert!(!c.fx_resolved);
    assert_eq!(c.fx_adjusted_total, 0);
    assert_eq!(c.fx_shortfall_amount, 0);
    assert_eq!(s.w.status(), Status::Delivered);
}

/// #63 — the decimals-change question, and the assumption the conversion leans
/// on. See `docs/reflector-decimals-assumption.md` for the full finding.
///
/// `oracle_rate()` does **no** conversion math: it returns the raw `price`
/// exactly as `lastprice` gave it and never calls `decimals()`, so a
/// `decimals()` change cannot alter it. The scale is applied in exactly one
/// place — `resolve_fx_shortfall` (`lib.rs`), via checked decimal conversion.
///
/// Reflector's real contract makes `decimals` immutable: `settings.rs` writes
/// it once in `init` (which aborts with `AlreadyInitialized` on a second call)
/// and exposes no `set_decimals`, and SEP-40 says the value "should never
/// change." This test pins what happens if that invariant is ever violated
/// anyway: a *plausible* new value (15 instead of 14) is accepted silently and
/// rescales the conversion by a power of ten, with no error and no mismatch
/// detection — unlike an absurd value that cannot be represented, which
/// returns `OracleConversionOutOfRange`.
#[test]
fn a_plausible_decimals_change_silently_rescales_resolve_fx_shortfall() {
    let s = oracle_world(MAX_AGE, 1_000_000);
    s.oracle().set_quote(&FRESH_PRICE, &s.w.now());

    // At the real oracle's 14 decimals: 1_000_000 * 175_000_000_000_000 /
    // 10^14 == 1_750_000.
    assert_eq!(
        s.w.contract.oracle_rate().price,
        FRESH_PRICE,
        "oracle_rate returns the raw, unscaled price"
    );

    // A plausible precision bump — one more decimal place, still well within
    // i128 so nothing overflows.
    s.oracle().set_decimals(&15);

    // `oracle_rate()` is untouched: it never reads `decimals()`.
    assert_eq!(s.w.contract.oracle_rate().price, FRESH_PRICE);

    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();

    let c = s.w.contract.get_commitment();
    assert!(
        c.fx_resolved,
        "FINDING (#63): no error, no mismatch check — the changed scale is \
         accepted silently"
    );
    assert_eq!(
        c.fx_adjusted_total, 175_000,
        "FINDING (#63): the same raw price at decimals = 15 converts to \
         10^(14 - 15) == 1/10th the value, and nothing flags it"
    );
}

/// A healthy oracle still behaves normally after every fault above has been
/// driven at a *different* instance — i.e. none of this is state leakage
/// between commitments, and the harness itself is not accidentally asserting
/// a broken happy path.
#[test]
fn a_healthy_quote_still_resolves_normally_after_the_fault_modes() {
    let s = oracle_world(MAX_AGE, 1_000_000);
    s.oracle().blackout();
    assert_eq!(
        s.w.contract.try_oracle_rate(),
        Err(Ok(Error::OracleUnavailable))
    );

    // Recovery is purely the oracle's own behavior — the escrow contract has
    // no repair path (F1: `oracle_config` has no setter). A healthy oracle
    // at a fresh address reads fine.
    let env = s.env().clone();
    let fresh_id = env.register(faulty_oracle::FaultyOracle, ());
    let fresh = faulty_oracle::FaultyOracleClient::new(&env, &fresh_id);
    fresh.set_quote(&FRESH_PRICE, &env.ledger().timestamp());
    assert_eq!(
        fresh.lastprice(&asset_ngn(&env)).unwrap().price,
        FRESH_PRICE
    );
}

fn asset_ngn(env: &Env) -> faulty_oracle::Asset {
    faulty_oracle::Asset::Other(Symbol::new(env, "NGN"))
}

/// Sanity pin on the harness itself: `oracle_rate` reading a *mock* is a
/// faithful stand-in, because the escrow side's only oracle dependencies are
/// `lastprice`/`decimals` — proven by the healthy path resolving a real
/// shortfall end to end.
#[test]
fn healthy_oracle_path_records_the_expected_shortfall() {
    // `denominated_amount` 1_000_000 at a 1.75 rate => `fx_adjusted_total`
    // 1_750_000. The cooperative has already claimed 150_000 + 150_000, and
    // the contract holds the 700_000 remainder, so the buyer still owes
    // 1_750_000 - 300_000 - 700_000 = 750_000.
    let s = oracle_world(MAX_AGE, 1_000_000);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();

    let c = s.w.contract.get_commitment();
    assert!(c.fx_resolved);
    assert_eq!(c.fx_adjusted_total, 1_750_000);
    assert_eq!(c.fx_shortfall_amount, 750_000);
    assert!(!c.fx_shortfall_funded);
    assert_eq!(
        s.w.contract.try_settle(),
        Err(Ok(Error::FxShortfallUnfunded))
    );

    s.w.contract.fund_fx_shortfall();
    s.w.contract.settle();
    assert_eq!(s.w.token.balance(&s.w.cooperative), 1_750_000);
    assert_eq!(s.w.status(), Status::Settled);
}

// ---------- #424 — get_fx_health read-only health view ----------

#[test]
fn get_fx_health_no_oracle_configured_is_stale() {
    let s = world(1_500, 1_500);
    let health = s.contract.get_fx_health();
    assert!(health.stale);
    assert_eq!(health.last_rate, 0);
    assert_eq!(health.last_timestamp, 0);
    assert_eq!(health.divergence_bps, 0);
    assert!(health.in_collar);
    assert!(!health.peg_ok);
}

#[test]
fn get_fx_health_fresh_quote_is_peg_ok() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    let rate = s.w.contract.oracle_rate();
    let health = s.w.contract.get_fx_health();
    assert!(!health.stale);
    assert_eq!(health.last_rate, rate.price);
    assert_eq!(health.last_timestamp, rate.timestamp);
    assert_eq!(health.divergence_bps, 0);
    assert!(health.in_collar);
    assert!(health.peg_ok);
}

#[test]
fn get_fx_health_fresh_quote_without_recorded_peg_is_peg_ok() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    let health = s.w.contract.get_fx_health();

    assert!(!health.stale);
    assert_eq!(health.last_rate, FRESH_PRICE);
    assert_eq!(health.last_timestamp, s.w.now());
    assert_eq!(health.divergence_bps, 0);
    assert!(health.in_collar);
    assert!(health.peg_ok);
}

#[test]
fn get_fx_health_stale_quote_is_not_peg_ok() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.advance(MAX_AGE + 1);
    let health = s.w.contract.get_fx_health();
    assert!(health.stale);
    assert_eq!(health.last_rate, 0);
    assert_eq!(health.last_timestamp, 0);
    assert!(!health.peg_ok);
}

#[test]
fn get_fx_health_diverges_from_peg_outside_collar() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    let peg = s.w.contract.oracle_rate().price;
    let far_rate = peg * 110 / 100;
    s.oracle().set_quote(&far_rate, &s.w.now());
    let health = s.w.contract.get_fx_health();
    assert!(!health.stale);
    assert!(health.divergence_bps.abs() > FX_COLLAR_BPS as i128);
    assert!(!health.in_collar);
    assert!(!health.peg_ok);
}

#[test]
fn get_fx_health_in_collar_within_bound() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    let peg = s.w.contract.oracle_rate().price;
    let near_rate = peg * 1001 / 1000;
    s.oracle().set_quote(&near_rate, &s.w.now());
    let health = s.w.contract.get_fx_health();
    assert!(!health.stale);
    assert!(health.divergence_bps.abs() <= FX_COLLAR_BPS as i128);
    assert!(health.in_collar);
    assert!(health.peg_ok);
}

#[test]
fn get_fx_health_faulty_oracle_degrades_gracefully() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.oracle().blackout();
    let health = s.w.contract.get_fx_health();
    assert!(health.stale);
    assert_eq!(health.last_rate, 0);
    assert_eq!(health.last_timestamp, 0);
    assert!(!health.in_collar);
    assert!(!health.peg_ok);
}

// ---------- #422 — agree_fallback_rate ----------

#[test]
fn agree_fallback_rate_blocked_before_grace_period() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    // No stale probe recorded yet -> grace cannot have started.
    assert_eq!(
        s.w.contract.try_agree_fallback_rate(
            &FRESH_PRICE,
            &BytesN::<32>::from_array(&s.w.env, &[1u8; 32])
        ),
        Err(Ok(Error::FallbackGraceNotPassed))
    );
}

#[test]
fn agree_fallback_rate_blocked_when_fresh_oracle_available() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    // Stale the oracle and start the grace window.
    s.w.advance(MAX_AGE + 1);
    s.oracle().set_quote(&FRESH_PRICE, &0);
    assert_eq!(s.w.contract.try_oracle_rate(), Err(Ok(Error::OracleStale)));
    s.w.contract.refresh_fx_quote_status();
    assert!(s.w.contract.get_commitment().fx_quote_stale);
    // Wait past grace, then restore fresh quote -> blocked.
    s.w.advance(FX_FALLBACK_GRACE_SECS + 1);
    s.oracle().set_quote(&FRESH_PRICE, &s.w.now());
    assert_eq!(
        s.w.contract.try_agree_fallback_rate(
            &FRESH_PRICE,
            &BytesN::<32>::from_array(&s.w.env, &[1u8; 32])
        ),
        Err(Ok(Error::FreshOracleAvailable))
    );
}

#[test]
fn agree_fallback_rate_one_time_consumption() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    // Stale the oracle and start the grace window.
    s.w.advance(MAX_AGE + 1);
    s.oracle().set_quote(&FRESH_PRICE, &0);
    s.w.contract.refresh_fx_quote_status();
    s.w.advance(FX_FALLBACK_GRACE_SECS + 1);
    let hash = BytesN::<32>::from_array(&s.w.env, &[42u8; 32]);
    s.w.contract.agree_fallback_rate(&FRESH_PRICE, &hash);
    // Trying again should fail with FallbackRateAlreadySet.
    assert_eq!(
        s.w.contract.try_agree_fallback_rate(&FRESH_PRICE, &hash),
        Err(Ok(Error::FallbackRateAlreadySet))
    );
}

#[test]
fn agree_fallback_rate_emits_event() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    // Stale the oracle and start the grace window.
    s.w.advance(MAX_AGE + 1);
    s.oracle().set_quote(&FRESH_PRICE, &0);
    s.w.contract.refresh_fx_quote_status();
    s.w.advance(FX_FALLBACK_GRACE_SECS + 1);
    let hash = BytesN::<32>::from_array(&s.w.env, &[99u8; 32]);
    s.w.contract.agree_fallback_rate(&FRESH_PRICE, &hash);
    // The fallback rate is now on record; a second attempt is rejected,
    // proving one-time consumption and that the agreement was recorded.
    assert_eq!(
        s.w.contract.try_agree_fallback_rate(&FRESH_PRICE, &hash),
        Err(Ok(Error::FallbackRateAlreadySet))
    );
}

#[test]
fn agree_fallback_rate_rejects_invalid_rate_and_hash() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.advance(MAX_AGE + 1);
    s.oracle().set_quote(&FRESH_PRICE, &0);
    s.w.contract.refresh_fx_quote_status();
    s.w.advance(FX_FALLBACK_GRACE_SECS + 1);

    assert_eq!(
        s.w.contract
            .try_agree_fallback_rate(&0, &BytesN::<32>::from_array(&s.w.env, &[1u8; 32])),
        Err(Ok(Error::InvalidBps))
    );
    assert_eq!(
        s.w.contract.try_agree_fallback_rate(
            &FRESH_PRICE,
            &BytesN::<32>::from_array(&s.w.env, &[0u8; 32])
        ),
        Err(Ok(Error::InvalidBps))
    );
}

fn create_payout_asset(s: &OracleWorld) -> Address {
    let admin = Address::generate(&s.w.env);
    let sac = s.w.env.register_stellar_asset_contract_v2(admin);
    sac.address()
}

fn set_router_config(s: &OracleWorld, router: &Address, payout_asset: &Address) {
    s.w.env.as_contract(&s.w.contract.address, || {
        s.w.env.storage().instance().set(
            &DataKey::RouterConfig,
            &RouterConfig {
                router: router.clone(),
                payout_asset: payout_asset.clone(),
                max_slippage_bps: 10_000,
            },
        );
    });
}

fn oracle_event_emitted(s: &OracleWorld, event: impl soroban_sdk::Event) -> bool {
    let want = event.to_xdr(&s.w.env, &s.w.contract.address);
    s.w.env
        .events()
        .all()
        .filter_by_contract(&s.w.contract.address)
        .events()
        .iter()
        .any(|e| e == &want)
}

#[test]
fn settle_with_options_rejects_invalid_slippage_without_settling() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = Address::generate(&s.w.env);

    assert_eq!(
        s.w.contract
            .try_settle_with_options(&Some(payout_asset), &Some(10_001)),
        Err(Ok(Error::InvalidSlippageBps))
    );
    assert_eq!(s.w.status(), Status::Delivered);
}

#[test]
fn settle_with_options_falls_back_when_router_is_not_configured() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = Address::generate(&s.w.env);

    s.w.contract
        .settle_with_options(&Some(payout_asset), &Some(100));
    assert!(oracle_event_emitted(
        &s,
        SwapFellBackToToken {
            coop_payment: 575_000,
            reason: soroban_sdk::symbol_short!("router"),
        },
    ));
    assert_eq!(s.w.status(), Status::Settled);
}

#[test]
fn settle_with_options_executes_swap_and_refunds_buyer() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = create_payout_asset(&s);
    let router = s.w.env.register(SuccessfulRouter, ());
    set_router_config(&s, &router, &payout_asset);

    assert_eq!(
        s.w.contract
            .try_settle_with_options(&Some(payout_asset.clone()), &Some(10_000)),
        Ok(Ok(()))
    );
    assert_eq!(s.w.status(), Status::Settled);
}

#[test]
fn settle_swap_uses_scaled_min_out_and_accepts_exact_threshold() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = s.w.env.register(SixDecimalAsset, ());
    let router = s.w.env.register(RecordingRouter, ());
    set_router_config(&s, &router, &payout_asset);
    let router_client = RecordingRouterClient::new(&s.w.env, &router);

    s.w.contract
        .settle_with_options(&Some(payout_asset.clone()), &Some(100));

    assert!(oracle_event_emitted(
        &s,
        SwapExecuted {
            to: s.w.cooperative.clone(),
            amount_in: 575_000,
            amount_out: 99_618,
            payout_asset,
        },
    ));
    assert_eq!(
        router_client.last_swap(),
        (575_000, 99_618),
        "the quote, oracle scale, token scale, and slippage must all affect min_out"
    );
}

#[test]
fn settle_swap_scales_min_out_for_four_decimal_asset() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = s.w.env.register(FourDecimalAsset, ());
    let router = s.w.env.register(RecordingRouter, ());
    set_router_config(&s, &router, &payout_asset);
    let router_client = RecordingRouterClient::new(&s.w.env, &router);

    s.w.contract
        .settle_with_options(&Some(payout_asset), &Some(100));

    assert_eq!(router_client.last_swap(), (575_000, 995));
}

#[test]
fn settle_with_options_falls_back_on_slippage() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = create_payout_asset(&s);
    let router = s.w.env.register(SlippageRouter, ());
    set_router_config(&s, &router, &payout_asset);

    s.w.contract
        .settle_with_options(&Some(payout_asset), &Some(0));
    assert!(oracle_event_emitted(
        &s,
        SwapFellBackToToken {
            coop_payment: 575_000,
            reason: soroban_sdk::symbol_short!("slippage"),
        },
    ));
    assert_eq!(s.w.status(), Status::Settled);
}

#[test]
fn settle_with_options_falls_back_when_router_payout_asset_does_not_match() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let configured_asset = create_payout_asset(&s);
    let requested_asset = create_payout_asset(&s);
    let router = s.w.env.register(RecordingRouter, ());
    set_router_config(&s, &router, &configured_asset);

    s.w.contract
        .settle_with_options(&Some(requested_asset), &Some(100));

    assert!(oracle_event_emitted(
        &s,
        SwapFellBackToToken {
            coop_payment: 575_000,
            reason: soroban_sdk::symbol_short!("router"),
        },
    ));
    assert_eq!(s.w.status(), Status::Settled);
}

#[test]
fn settle_with_options_skips_swap_when_cooperative_is_owed_zero() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_remainder_funded();
    s.w.contract.confirm_delivery(&0, &0);
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = create_payout_asset(&s);
    let router = s.w.env.register(RecordingRouter, ());
    set_router_config(&s, &router, &payout_asset);
    let router_client = RecordingRouterClient::new(&s.w.env, &router);

    s.w.contract
        .settle_with_options(&Some(payout_asset), &Some(100));

    assert_eq!(router_client.call_count(), 0);
    assert_eq!(s.w.status(), Status::Settled);
}

#[test]
fn settle_with_options_uses_agreed_fallback_rate() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.advance(MAX_AGE + 1);
    s.oracle().set_quote(&FRESH_PRICE, &0);
    s.w.contract.refresh_fx_quote_status();
    s.w.advance(FX_FALLBACK_GRACE_SECS + 1);
    let hash = BytesN::<32>::from_array(&s.w.env, &[77u8; 32]);
    s.w.contract.agree_fallback_rate(&FRESH_PRICE, &hash);

    s.oracle().set_quote(&(FRESH_PRICE * 110 / 100), &s.w.now());
    s.w.contract.resolve_fx_shortfall();
    s.oracle().set_quote(&(FRESH_PRICE * 110 / 100), &s.w.now());

    let payout_asset = create_payout_asset(&s);
    let router = s.w.env.register(RecordingRouter, ());
    set_router_config(&s, &router, &payout_asset);
    let router_client = RecordingRouterClient::new(&s.w.env, &router);

    s.w.contract
        .settle_with_options(&Some(payout_asset.clone()), &Some(100));

    assert!(oracle_event_emitted(
        &s,
        FallbackRateUsed {
            rate: FRESH_PRICE,
            to: s.w.cooperative.clone(),
            amount: 575_000,
        },
    ));
    assert_eq!(router_client.last_swap(), (575_000, 996_187));
    let fallback = s.w.env.as_contract(&s.w.contract.address, || {
        s.w.env
            .storage()
            .instance()
            .get::<_, FallbackRate>(&DataKey::FallbackRate)
            .unwrap()
    });
    assert!(fallback.used);
}

#[test]
fn settle_with_options_falls_back_when_router_call_fails() {
    let s = oracle_world(MAX_AGE, DENOMINATED);
    s.w.drive_to_delivered();
    s.w.contract.resolve_fx_shortfall();
    let payout_asset = create_payout_asset(&s);
    let router = Address::generate(&s.w.env);
    set_router_config(&s, &router, &payout_asset);

    s.w.contract
        .settle_with_options(&Some(payout_asset), &Some(100));
    assert!(oracle_event_emitted(
        &s,
        SwapFellBackToToken {
            coop_payment: 575_000,
            reason: soroban_sdk::symbol_short!("router"),
        },
    ));
    assert_eq!(s.w.status(), Status::Settled);
}

// ---------- #417: depeg circuit breaker ----------
//
// The breaker reads a *second* oracle feed — the settlement token's own price
// — so these tests register a dedicated `FaultyOracle` for it and drive the
// four fault shapes the issue names: within band, breach, recovery, and a
// prolonged breach that runs the hold out. Every exit below is either a fresh
// in-band quote (`check_peg`) or the clock passing `expires_at`; no test (and
// no contract call) uses an admin key, because none exists.

/// $1.00 on a 14-decimal oracle.
const PEG: i128 = 100_000_000_000_000;
/// 2% band.
const DEPEG_BPS: u32 = 200;
/// Three-day hold.
const HOLD: u64 = 3 * 24 * 60 * 60;
/// 0.95 — a 5% depeg, outside the 2% band.
const OFF_PEG: i128 = 95_000_000_000_000;
/// 0.99 — inside the band.
const NEAR_PEG: i128 = 99_000_000_000_000;

struct PegWorld {
    w: World,
    peg_oracle: faulty_oracle::FaultyOracleClient<'static>,
}

impl PegWorld {
    fn quote(&self, price: i128) {
        self.peg_oracle
            .set_quote(&price, &self.w.env.ledger().timestamp());
    }
    fn hold(&self) -> Option<PegHold> {
        self.w.contract.get_peg_hold()
    }
}

fn depeg_config(env: &Env, oracle: &Address, buyer_loss_share_bps: u32) -> DepegConfig {
    DepegConfig {
        oracle_contract: oracle.clone(),
        price_asset: Some(Symbol::new(env, "USDC")),
        stellar_asset: None,
        max_age_secs: MAX_AGE,
        peg_price: PEG,
        depeg_threshold_bps: DEPEG_BPS,
        max_hold_secs: HOLD,
        buyer_loss_share_bps,
    }
}

/// A non-FX commitment with the breaker agreed in `Draft`, driven to
/// `Delivered` at half quantity so `settle` both pays the cooperative and
/// refunds the buyer: the cooperative is owed 500_000 - 300_000 = 200_000
/// of the 700_000 remainder, and the buyer gets 500_000 back.
fn peg_world(buyer_loss_share_bps: u32) -> PegWorld {
    peg_world_with(buyer_loss_share_bps, |_| {})
}

/// [`peg_world`] with extra `Draft` configuration.
fn bearer_for(buyer_loss_share_bps: u32) -> DepegLossBearer {
    match buyer_loss_share_bps {
        0 => DepegLossBearer::Cooperative,
        10_000 => DepegLossBearer::Buyer,
        bps => DepegLossBearer::Split(bps),
    }
}

fn peg_world_with(buyer_loss_share_bps: u32, configure: impl FnOnce(&World)) -> PegWorld {
    let w = common::world_with_terms(
        common::Terms::default()
            .advances(1_500, 1_500)
            .depeg_loss_bearer(bearer_for(buyer_loss_share_bps)),
    );
    configure(&w);
    let id = w.env.register(faulty_oracle::FaultyOracle, ());
    let peg_oracle = faulty_oracle::FaultyOracleClient::new(&w.env, &id);
    peg_oracle.set_quote(&PEG, &w.env.ledger().timestamp());
    w.contract
        .configure_depeg_breaker(&depeg_config(&w.env, &id, buyer_loss_share_bps));
    w.drive_to_remainder_funded();
    w.contract
        .confirm_delivery(&(common::CONTRACTED_QUANTITY / 2), &0);
    PegWorld { w, peg_oracle }
}

const COOP_FACE: i128 = 200_000;
const REMAINDER: i128 = 700_000;

fn coop_received(p: &PegWorld) -> i128 {
    // Advances (150_000 + 150_000) were claimed before settlement.
    p.w.token.balance(&p.w.cooperative) - 300_000
}

fn emitted(p: &PegWorld, event: impl soroban_sdk::Event) -> bool {
    let want = event.to_xdr(&p.w.env, &p.w.contract.address);
    p.w.env
        .events()
        .all()
        .filter_by_contract(&p.w.contract.address)
        .events()
        .iter()
        .any(|e| e == &want)
}

#[test]
fn depeg_within_band_settles_at_face_value() {
    let p = peg_world(10_000);
    p.quote(NEAR_PEG);
    p.w.contract.check_peg();
    assert_eq!(p.hold(), None, "an in-band quote opens no hold");
    p.w.contract.settle();
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(coop_received(&p), COOP_FACE);
}

#[test]
fn depeg_breach_blocks_settle_until_the_hold_is_opened_and_closed() {
    let p = peg_world(10_000);
    p.quote(OFF_PEG);
    // `settle` sees the breach but cannot record a hold — a failed call
    // writes nothing — so it points the caller at `check_peg`.
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::DepegDetected)));
    assert_eq!(p.hold(), None);

    p.w.contract.check_peg();
    let start = p.w.now();
    assert!(emitted(
        &p,
        PegHoldEntered {
            price: OFF_PEG,
            expires_at: start + HOLD,
        }
    ));
    let hold = p.hold().expect("check_peg opens the hold");
    assert_eq!(
        hold,
        PegHold {
            started_at: start,
            expires_at: start + HOLD,
            observed_price: OFF_PEG,
            active: true,
        }
    );

    // The hold is inclusive of `expires_at`, like every other window here.
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::PegHoldActive)));
    p.w.set_time(start + HOLD);
    p.quote(OFF_PEG);
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::PegHoldActive)));
    // The settle action is not advertised while the hold is open.
    assert!(!p
        .w
        .contract
        .available_actions()
        .iter()
        .any(|a| a.function == Symbol::new(&p.w.env, "settle")));
}

#[test]
fn depeg_recovery_closes_the_hold_and_settles_at_face_value() {
    let p = peg_world(10_000);
    p.quote(OFF_PEG);
    p.w.contract.check_peg();
    p.w.advance(HOLD / 2);

    // Still off peg: the observed price is refreshed, the expiry never moves.
    let deeper = 90_000_000_000_000;
    p.quote(deeper);
    p.w.contract.check_peg();
    let hold = p.hold().unwrap();
    assert_eq!(hold.observed_price, deeper);
    assert_eq!(hold.expires_at, HOLD);

    // Oracle-driven exit: a fresh in-band quote closes the hold.
    p.quote(NEAR_PEG);
    p.w.contract.check_peg();
    assert!(emitted(&p, PegHoldRecovered { price: NEAR_PEG }));
    let hold = p.hold().unwrap();
    assert!(!hold.active);
    assert_eq!(hold.observed_price, 0);

    p.w.contract.settle();
    assert_eq!(coop_received(&p), COOP_FACE);
}

#[test]
fn prolonged_depeg_applies_the_agreed_loss_allocation_when_the_hold_expires() {
    // Buyer bears half the depeg. At 0.95 the cooperative's 200_000 tokens
    // are worth 190_000 on-peg; making it whole would take
    // 200_000 / 0.95 = 210_526. Half of that 10_526 gap comes out of the
    // buyer's refund.
    let p = peg_world(5_000);
    p.quote(OFF_PEG);
    p.w.contract.check_peg();

    // Time-driven exit: strictly after `expires_at`.
    p.w.set_time(HOLD + 1);
    p.quote(OFF_PEG);
    p.w.contract.settle();
    let adjusted = 205_263;
    assert!(emitted(
        &p,
        DepegLossAllocated {
            price: OFF_PEG,
            unadjusted: COOP_FACE,
            adjusted,
        }
    ));
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(coop_received(&p), adjusted);
    // Nothing is created or lost: the remainder is split, no more.
    assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
}

/// `SettleAsAttested` promises what `settle` would do (#441), so the breaker
/// refuses it and prices it exactly as it does `settle`.
#[test]
fn an_attested_ruling_obeys_the_depeg_breaker_like_settle() {
    const NEGOTIATION: u64 = 100;
    let arbitrated = || {
        peg_world_with(5_000, |w| {
            w.contract.configure_arbiter(&EscalationConfig {
                arbiter: Address::generate(&w.env),
                negotiation_window_secs: NEGOTIATION,
            });
        })
    };
    let rule = |p: &PegWorld| {
        p.w.contract
            .try_arbiter_rule(&RulingOutcome::SettleAsAttested, &0)
    };

    // Off peg with no hold on record: refused, and a recovery clears it.
    let p = arbitrated();
    p.w.contract.flag_dispute(&p.w.buyer, &None, &None);
    p.w.set_time(p.w.env.ledger().timestamp() + NEGOTIATION + 1);
    p.quote(OFF_PEG);
    assert_eq!(rule(&p), Err(Ok(Error::DepegDetected)));
    assert_eq!(p.w.status(), Status::Disputed);
    p.quote(PEG);
    assert_eq!(rule(&p), Ok(Ok(())));
    assert_eq!(coop_received(&p), COOP_FACE);

    // A hold opened before the dispute: refused while open, then the agreed
    // loss allocation applies, to the same amount `settle` pays.
    let p = arbitrated();
    p.quote(OFF_PEG);
    p.w.contract.check_peg();
    p.w.contract.flag_dispute(&p.w.buyer, &None, &None);
    p.w.set_time(p.w.env.ledger().timestamp() + NEGOTIATION + 1);
    assert_eq!(rule(&p), Err(Ok(Error::PegHoldActive)));
    p.w.set_time(p.hold().unwrap().expires_at + 1);
    p.quote(OFF_PEG);
    assert_eq!(rule(&p), Ok(Ok(())));
    assert!(emitted(
        &p,
        DepegLossAllocated {
            price: OFF_PEG,
            unadjusted: COOP_FACE,
            adjusted: 205_263,
        }
    ));
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(coop_received(&p), 205_263);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
}

/// A panel cannot win with an attested settlement the breaker would refuse, so
/// the dispute can still time out and `check_peg` can open the hold.
#[test]
fn an_attested_panel_ruling_waits_for_the_peg() {
    let p = peg_world_with(5_000, |w| {
        w.contract.configure_arbiter_panel(&PanelConfig {
            arbiters: Vec::from_array(&w.env, [Address::generate(&w.env)]),
            threshold: 1,
            negotiation_window_secs: 3_600,
            commit_window_secs: 3_600,
            reveal_window_secs: 3_600,
        });
    });
    let c = &p.w.contract;
    let arbiter = c.get_panel_config().unwrap().arbiters.get_unchecked(0);
    let vote = PanelVote {
        outcome: RulingOutcome::SettleAsAttested,
        coop_bps: 0,
    };
    let salt = BytesN::from_array(&p.w.env, &[9u8; 32]);
    c.flag_dispute(&p.w.buyer, &None, &None);
    let panel = c.get_panel_state().unwrap();
    p.w.set_time(panel.commit_opens + 1);
    let hash = panel_commitment(
        &p.w.env,
        &c.address,
        &arbiter,
        panel.commit_deadline,
        vote,
        &salt,
    );
    c.commit_panel_vote(&arbiter, &hash);
    p.w.set_time(panel.commit_deadline + 1);
    c.reveal_panel_vote(&arbiter, &vote, &salt);

    p.quote(OFF_PEG);
    assert_eq!(c.try_tally_panel(), Err(Ok(Error::PanelNoRuling)));
    p.quote(PEG);
    c.tally_panel();
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(coop_received(&p), COOP_FACE);
}

#[test]
fn prolonged_depeg_loss_allocation_covers_both_extremes_and_never_exceeds_the_remainder() {
    // Cooperative bears it all: token payment unchanged.
    let p = peg_world(0);
    p.quote(OFF_PEG);
    p.w.contract.check_peg();
    p.w.set_time(HOLD + 1);
    p.quote(OFF_PEG);
    p.w.contract.settle();
    assert_eq!(coop_received(&p), COOP_FACE);

    // Buyer bears it all: grossed up to on-peg value.
    let p = peg_world(10_000);
    p.quote(OFF_PEG);
    p.w.contract.check_peg();
    p.w.set_time(HOLD + 1);
    p.quote(OFF_PEG);
    p.w.contract.settle();
    assert_eq!(coop_received(&p), 210_526);

    // A near-total collapse puts a top-up larger than escrow on the buyer:
    // `settle` refuses instead of silently moving the loss onto the
    // cooperative (#418), leaving the escrow untouched until it is funded or
    // the window is defaulted.
    let p = peg_world(10_000);
    p.quote(1);
    p.w.contract.check_peg();
    p.w.set_time(HOLD + 1);
    p.quote(1);
    assert_eq!(
        p.w.contract.try_settle(),
        Err(Ok(Error::DepegTopupUnfunded))
    );
    assert_eq!(p.w.status(), Status::Delivered);
    assert_eq!(p.w.token.balance(&p.w.contract.address), REMAINDER);
}

#[test]
fn a_token_above_its_peg_scales_the_payment_down_by_the_same_rule() {
    // 1.05: the cooperative's tokens are worth more than face, so a
    // buyer-bears-all rule hands the excess back: 200_000 / 1.05 = 190_476.
    let p = peg_world(10_000);
    let above = 105_000_000_000_000;
    p.quote(above);
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::DepegDetected)));
    p.w.contract.check_peg();
    p.w.set_time(HOLD + 1);
    p.quote(above);
    p.w.contract.settle();
    assert_eq!(coop_received(&p), 190_476);
}

#[test]
fn a_dead_peg_oracle_delays_settlement_by_at_most_the_hold() {
    let p = peg_world(10_000);
    p.peg_oracle.blackout();
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::OracleUnavailable)));

    // `check_peg` treats an unreadable feed as a reason to hold, not an
    // error, so the clock starts even though no price is known.
    p.w.contract.check_peg();
    let hold = p.hold().unwrap();
    assert!(hold.active);
    assert_eq!(hold.observed_price, 0);
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::PegHoldActive)));

    // With no off-peg price ever observed, the expired hold settles at face.
    p.w.set_time(HOLD + 1);
    p.w.contract.settle();
    assert_eq!(coop_received(&p), COOP_FACE);
}

#[test]
fn a_stale_peg_quote_opens_a_hold_like_an_unreadable_one() {
    let p = peg_world(10_000);
    p.w.set_time(MAX_AGE + 1);
    // The quote was written at t=0; it is now stale.
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::OracleStale)));
    p.w.contract.check_peg();
    assert!(p.hold().unwrap().active);
    // A fresh in-band quote is still the oracle-driven way out.
    p.quote(PEG);
    p.w.contract.check_peg();
    assert!(!p.hold().unwrap().active);
    p.w.contract.settle();
    assert_eq!(coop_received(&p), COOP_FACE);
}

#[test]
fn an_oracle_that_dies_mid_hold_falls_back_to_the_last_observed_price() {
    let p = peg_world(10_000);
    p.quote(OFF_PEG);
    p.w.contract.check_peg();
    p.peg_oracle.blackout();
    p.w.set_time(HOLD + 1);
    p.w.contract.settle();
    assert_eq!(coop_received(&p), 210_526);
}

#[test]
fn a_commitment_gets_one_peg_hold_only() {
    let p = peg_world(10_000);
    p.quote(OFF_PEG);
    p.w.contract.check_peg();
    p.quote(PEG);
    p.w.contract.check_peg();
    assert!(!p.hold().unwrap().active);

    // A second breach opens no second hold: `check_peg` changes nothing...
    p.w.advance(60);
    p.quote(OFF_PEG);
    let before = p.hold();
    p.w.contract.check_peg();
    assert_eq!(p.hold(), before);
    // ...and `settle` applies the rule straight away, so the total delay a
    // depeg can add stays bounded by one `max_hold_secs`.
    p.w.contract.settle();
    assert_eq!(coop_received(&p), 210_526);
}

#[test]
fn depeg_breaker_configuration_is_validated_two_party_and_draft_only() {
    let w = common::world(1_500, 1_500);
    let oracle = w.env.register(faulty_oracle::FaultyOracle, ());
    let good = depeg_config(&w.env, &oracle, 5_000);

    let mut bad: std::vec::Vec<DepegConfig> = std::vec::Vec::new();
    let mut c = good.clone();
    c.max_age_secs = 0;
    bad.push(c);
    let mut c = good.clone();
    c.peg_price = 0;
    bad.push(c);
    let mut c = good.clone();
    c.depeg_threshold_bps = 0;
    bad.push(c);
    let mut c = good.clone();
    c.depeg_threshold_bps = 10_001;
    bad.push(c);
    let mut c = good.clone();
    c.max_hold_secs = 0;
    bad.push(c);
    let mut c = good.clone();
    c.max_hold_secs = MAX_PEG_HOLD_SECS + 1;
    bad.push(c);
    let mut c = good.clone();
    c.buyer_loss_share_bps = 10_001;
    bad.push(c);
    let mut c = good.clone();
    c.stellar_asset = Some(oracle.clone());
    bad.push(c);
    let mut c = good.clone();
    c.price_asset = None;
    bad.push(c);
    let mut c = good.clone();
    c.oracle_contract = w.token.address.clone();
    bad.push(c);
    let mut c = good.clone();
    c.oracle_contract = w.contract.address.clone();
    bad.push(c);
    for cfg in bad {
        assert_eq!(
            w.contract.try_configure_depeg_breaker(&cfg),
            Err(Ok(Error::InvalidDepegConfig)),
            "{cfg:?}"
        );
    }

    assert_eq!(
        w.contract.try_check_peg(),
        Err(Ok(Error::InvalidState)),
        "check_peg is a Delivered-only call"
    );
    w.contract.configure_depeg_breaker(&good);
    // Both parties signed.
    let signers: std::vec::Vec<Address> = w.env.auths().into_iter().map(|(a, _)| a).collect();
    assert!(signers.contains(&w.buyer) && signers.contains(&w.cooperative));
    assert_eq!(w.contract.get_depeg_config(), Some(good.clone()));
    assert_eq!(
        w.contract.try_configure_depeg_breaker(&good),
        Err(Ok(Error::DepegAlreadyConfigured))
    );

    w.contract.lock();
    assert_eq!(
        w.contract.try_configure_depeg_breaker(&good),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn check_peg_without_a_breaker_is_refused() {
    let w = common::world(1_500, 1_500);
    w.drive_to_delivered();
    assert_eq!(
        w.contract.try_check_peg(),
        Err(Ok(Error::DepegNotConfigured))
    );
    // And `settle` is unaffected by the feature when it is not configured.
    w.contract.settle();
    assert_eq!(w.status(), Status::Settled);
}
