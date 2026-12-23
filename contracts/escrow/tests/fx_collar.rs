//! #421 — FX collar: an agreed minimum and maximum rate band.
//!
//! `OracleConfig::fx_floor` / `fx_cap` bound the rate `resolve_fx_shortfall`
//! converts at. The property this suite pins is the issue's acceptance
//! criterion: **settlement never uses a rate outside the collar**, whatever
//! the oracle quotes. It is checked end to end — a real commitment, a mock
//! Reflector feed, `resolve_fx_shortfall`, the `FxResolved` event and the
//! final `settle` payout — not against a restatement of the clamp.
//!
//! Runs 64 cases per property by default; override with `PROPTEST_CASES`:
//!
//! ```text
//! PROPTEST_CASES=2000 cargo test --locked --manifest-path contracts/escrow/Cargo.toml --test fx_collar
//! ```
//!
//! The worked NGN/USDC example is in `docs/fx.md` §"FX collar".

#[path = "common/mod.rs"]
mod common;

use common::mock_oracle::{MockOracle, MockOracleClient};
use common::{test_meta, World};
use harvestlock_escrow::{
    CommitmentTerms, Error, EscrowContract, EscrowContractClient, FxResolved, OracleConfig,
};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{token, Address, Env, Event, Symbol, Vec};

/// ₦1,000,000 at the 7-decimal convention.
const DENOMINATED: i128 = 10_000_000_000_000;
/// The mock oracle quotes 14 decimals.
const ORACLE_SCALE: i128 = 100_000_000_000_000;

/// ≈1 NGN = 0.000667 USD (≈1,500 NGN/USD) — the live-tested rate in
/// `resolve_fx_shortfall`'s doc comment.
const RATE_1500: i128 = 66_700_000_000;

fn proptest_config() -> ProptestConfig {
    let mut cfg = ProptestConfig::default();
    if std::env::var("PROPTEST_CASES").is_err() {
        cfg.cases = 64;
    }
    cfg
}

struct CollarWorld {
    w: World,
    oracle: MockOracleClient<'static>,
}

/// An oracle-configured commitment for ₦1,000,000 with the given collar,
/// funded with enough settlement token that any shortfall in range can be
/// topped up. `total_amount` is 1,000 USDC.
fn collar_world(fx_floor: Option<i128>, fx_cap: Option<i128>) -> CollarWorld {
    let env = Env::default();
    env.mock_all_auths();
    let oracle_id = env.register(MockOracle, ());
    let oracle = MockOracleClient::new(&env, &oracle_id);
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
    let token_address = sac.address();
    let token = token::Client::new(&env, &token_address);
    let mint = token::StellarAssetClient::new(&env, &token_address);
    let total_amount: i128 = 10_000_000_000;
    mint.mint(&buyer, &(total_amount * 100));

    let contract_id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &contract_id);
    contract.initialize(
        &buyer,
        &cooperative,
        &warehouse,
        &token_address,
        &CommitmentTerms {
            total_amount,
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
            break_clause: harvestlock_escrow::BreakClause::default(),
        },
        &test_meta(&env),
        &Some(OracleConfig {
            oracle_contract: oracle_id,
            price_asset: Some(Symbol::new(&env, "NGN")),
            stellar_asset: None,
            max_age_secs: 3_600,
            denominated_amount: DENOMINATED,
            fx_floor,
            fx_cap,
            secondary_oracle: None,
            secondary_price_asset: None,
            secondary_stellar_asset: None,
            max_divergence_bps: None,
            twap_records: None,
            twap_window_secs: None,
        }),
        &None,
    );
    CollarWorld {
        w: World {
            env: env.clone(),
            contract,
            token,
            token_admin: mint,
            buyer,
            cooperative,
            warehouse,
            total_amount,
            issuer: None,
        },
        oracle,
    }
}

/// The settlement-token value of the full ₦1,000,000 at `rate`, exactly as
/// `resolve_fx_shortfall` converts it (7-decimal token, 14-decimal oracle).
fn converted(rate: i128) -> i128 {
    DENOMINATED * rate / ORACLE_SCALE
}

/// Drives to `Delivered` at full quantity and grade with the oracle quoting
/// `raw`, resolves FX, and returns the `FxResolved` event it emitted.
fn resolve_at(cw: &CollarWorld, raw: i128) -> FxResolved {
    cw.oracle.set_price(&raw, &cw.w.env.ledger().timestamp());
    cw.w.drive_to_delivered();
    cw.w.contract.resolve_fx_shortfall();
    let events =
        cw.w.env
            .events()
            .all()
            .filter_by_contract(&cw.w.contract.address);
    let c = cw.w.contract.get_commitment();
    let expected = FxResolved {
        rate: clamp(raw, cw.floor(), cw.cap()),
        raw_rate: raw,
        rate_timestamp: c.fx_recorded_timestamp,
        fx_adjusted_total: c.fx_adjusted_total,
        shortfall: c.fx_shortfall_amount,
        deadline: c.fx_shortfall_deadline,
    };
    let want = expected.to_xdr(&cw.w.env, &cw.w.contract.address);
    assert!(
        events.events().iter().any(|e| e == &want),
        "FxResolved must record both the raw and the clamped rate"
    );
    expected
}

impl CollarWorld {
    fn floor(&self) -> Option<i128> {
        self.w.contract.get_oracle_config().unwrap().fx_floor
    }
    fn cap(&self) -> Option<i128> {
        self.w.contract.get_oracle_config().unwrap().fx_cap
    }
}

fn clamp(raw: i128, floor: Option<i128>, cap: Option<i128>) -> i128 {
    let mut r = raw;
    if let Some(f) = floor {
        r = r.max(f);
    }
    if let Some(c) = cap {
        r = r.min(c);
    }
    r
}

proptest! {
    #![proptest_config(proptest_config())]

    /// Settlement never uses a rate outside the collar: whatever the oracle
    /// quotes, the rate `FxResolved` reports, the `fx_adjusted_total` it
    /// recorded, and what `settle` finally pays the cooperative all sit
    /// inside the band the collar bounds, and the raw quote is recorded
    /// alongside.
    #[test]
    fn settlement_never_uses_a_rate_outside_the_collar(
        // Every rate here converts to at least the 300 USDC of advances the
        // cooperative claimed before delivery, so the payout is exactly the
        // converted total and the bound can be read straight off it.
        floor in 30_000_000_000i128..=200_000_000_000,
        width in 0i128..=200_000_000_000,
        raw in 30_000_000_000i128..=600_000_000_000,
        has_floor in any::<bool>(),
        has_cap in any::<bool>(),
    ) {
        let cap = floor + width;
        let (fx_floor, fx_cap) = (has_floor.then_some(floor), has_cap.then_some(cap));
        let cw = collar_world(fx_floor, fx_cap);
        let ev = resolve_at(&cw, raw);

        prop_assert_eq!(ev.raw_rate, raw);
        if let Some(f) = fx_floor {
            prop_assert!(ev.rate >= f, "rate {} below floor {}", ev.rate, f);
        }
        if let Some(c) = fx_cap {
            prop_assert!(ev.rate <= c, "rate {} above cap {}", ev.rate, c);
        }
        if (fx_floor.is_none() || raw >= floor) && (fx_cap.is_none() || raw <= cap) {
            prop_assert_eq!(ev.rate, raw, "a quote inside the collar passes through");
        }
        prop_assert_eq!(ev.fx_adjusted_total, converted(ev.rate));

        // The payout is bounded by the collar too.
        if ev.shortfall > 0 {
            cw.w.contract.fund_fx_shortfall();
        }
        cw.w.contract.settle();
        let paid = cw.w.token.balance(&cw.w.cooperative);
        prop_assert_eq!(paid, converted(ev.rate));
        if let Some(f) = fx_floor {
            prop_assert!(paid >= converted(f));
        }
        if let Some(c) = fx_cap {
            prop_assert!(paid <= converted(c));
        }
    }
}

/// The `docs/fx.md` worked example: a ₦1,000,000 deal, 1,000 USDC escrowed,
/// collar ₦1,400–₦1,600 per USD. The naira weakens to ₦2,000/USD; without
/// the collar the deal is worth 500 USDC, with it the floor holds it at
/// ₦1,600/USD = 625 USDC.
#[test]
fn worked_example_ngn_weakens_past_the_collar() {
    let floor = ORACLE_SCALE / 1_600; // 62_500_000_000
    let cap = ORACLE_SCALE / 1_400; // 71_428_571_428
    let raw = ORACLE_SCALE / 2_000; // 50_000_000_000

    let cw = collar_world(Some(floor), Some(cap));
    let ev = resolve_at(&cw, raw);
    assert_eq!(ev.rate, floor);
    assert_eq!(ev.fx_adjusted_total, 6_250_000_000);
    cw.w.contract.settle();
    assert_eq!(cw.w.token.balance(&cw.w.cooperative), 6_250_000_000);

    let open = collar_world(None, None);
    let ev = resolve_at(&open, raw);
    assert_eq!(ev.rate, raw);
    assert_eq!(ev.fx_adjusted_total, 5_000_000_000);
}

/// The same deal with the naira strengthening to ₦1,000/USD: uncollared, the
/// buyer would owe 1,000 USDC of value on a deal priced at ≈667; the cap
/// limits it to ₦1,400/USD ≈ 714.29 USDC.
#[test]
fn worked_example_ngn_strengthens_past_the_collar() {
    let floor = ORACLE_SCALE / 1_600;
    let cap = ORACLE_SCALE / 1_400;
    let raw = ORACLE_SCALE / 1_000;

    let cw = collar_world(Some(floor), Some(cap));
    let ev = resolve_at(&cw, raw);
    assert_eq!(ev.rate, cap);
    assert_eq!(ev.fx_adjusted_total, 7_142_857_142);
}

/// Inside the band the collar is invisible: the live-tested ≈₦1,500/USD
/// quote converts exactly as it does with no collar at all.
#[test]
fn a_rate_inside_the_collar_is_used_unchanged() {
    let cw = collar_world(Some(ORACLE_SCALE / 1_600), Some(ORACLE_SCALE / 1_400));
    let ev = resolve_at(&cw, RATE_1500);
    assert_eq!(ev.rate, RATE_1500);
    assert_eq!(ev.fx_adjusted_total, 6_670_000_000);
}

/// `initialize` refuses a collar it could not honour: a non-positive bound,
/// or a floor above the cap. `floor == cap` (a fixed agreed rate) is fine.
#[test]
fn initialize_validates_the_collar() {
    let env = Env::default();
    env.mock_all_auths();
    let bad = [
        (Some(0), None),
        (None, Some(0)),
        (Some(-5), Some(10)),
        (Some(11), Some(10)),
    ];
    for (fx_floor, fx_cap) in bad {
        let contract = EscrowContractClient::new(&env, &env.register(EscrowContract, ()));
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let res = contract.try_initialize(
            &Address::generate(&env),
            &Address::generate(&env),
            &Address::generate(&env),
            &token,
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
                break_clause: harvestlock_escrow::BreakClause::default(),
            },
            &test_meta(&env),
            &Some(OracleConfig {
                oracle_contract: Address::generate(&env),
                price_asset: Some(Symbol::new(&env, "NGN")),
                stellar_asset: None,
                max_age_secs: 3_600,
                denominated_amount: DENOMINATED,
                fx_floor,
                fx_cap,
                secondary_oracle: None,
                secondary_price_asset: None,
                secondary_stellar_asset: None,
                max_divergence_bps: None,
                twap_records: None,
                twap_window_secs: None,
            }),
            &None,
        );
        assert_eq!(
            res,
            Err(Ok(Error::InvalidOracleConfig)),
            "{fx_floor:?}..{fx_cap:?}"
        );
    }

    let fixed = collar_world(Some(RATE_1500), Some(RATE_1500));
    let ev = resolve_at(&fixed, RATE_1500 * 2);
    assert_eq!(ev.rate, RATE_1500);
}

/// `replace_oracle_config` validates the collar the same way.
#[test]
fn replace_oracle_config_validates_the_collar() {
    let cw = collar_world(None, None);
    cw.w.drive_to_delivered();
    let mut cfg = cw.w.contract.get_oracle_config().unwrap();
    cfg.fx_floor = Some(20);
    cfg.fx_cap = Some(10);
    assert_eq!(
        cw.w.contract.try_replace_oracle_config(&cfg),
        Err(Ok(Error::InvalidOracleConfig))
    );
}
