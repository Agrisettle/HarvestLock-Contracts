//! #418 — depeg loss-allocation rule agreed at lock and applied at settlement.
//!
//! The worked examples in `docs/fx.md` §"Depeg loss-allocation rule" are
//! reproduced here, together with the buyer top-up window that opens when the
//! buyer's agreed share exceeds the escrow balance, and a conservation check
//! over every bearer and a range of off-peg prices.

#[path = "common/mod.rs"]
mod common;

use common::mock_oracle::{MockOracle, MockOracleClient};
use common::{commitment_terms, test_meta, world_with_terms, Terms, World};
use harvestlock_escrow::{
    DepegConfig, DepegLossBearer, DepegTopUp, Error, EscrowContract, EscrowContractClient, Status,
};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, Env, Symbol};

const PEG: i128 = 100_000_000_000_000;
const DEPEG_BPS: u32 = 200;
const HOLD: u64 = 3 * 24 * 60 * 60;
const OFF_PEG: i128 = 95_000_000_000_000;
const ABOVE_PEG: i128 = 105_000_000_000_000;
const MAX_AGE: u64 = 3_600;
const COOP_FACE: i128 = 200_000;
const REMAINDER: i128 = 700_000;

struct PegFix {
    w: World,
    oracle: MockOracleClient<'static>,
}

impl PegFix {
    fn quote(&self, price: i128) {
        self.oracle
            .set_price(&price, &self.w.env.ledger().timestamp());
    }

    fn open_hold_and_expire(&self) {
        self.quote(OFF_PEG);
        self.w.contract.check_peg();
        self.w.set_time(HOLD + 1);
        self.quote(OFF_PEG);
    }

    fn coop_received(&self, claimed_advances: i128) -> i128 {
        self.w.token.balance(&self.w.cooperative) - claimed_advances
    }
}

fn breaker(env: &Env, oracle: &Address) -> DepegConfig {
    DepegConfig {
        oracle_contract: oracle.clone(),
        price_asset: Some(Symbol::new(env, "USDC")),
        stellar_asset: None,
        max_age_secs: MAX_AGE,
        peg_price: PEG,
        depeg_threshold_bps: DEPEG_BPS,
        max_hold_secs: HOLD,
        buyer_loss_share_bps: 0,
    }
}

fn fixture_terms(terms: Terms, quantity: u32) -> PegFix {
    let w = world_with_terms(terms);
    let id = w.env.register(MockOracle, ());
    let oracle = MockOracleClient::new(&w.env, &id);
    oracle.set_price(&PEG, &w.env.ledger().timestamp());
    w.contract.configure_depeg_breaker(&breaker(&w.env, &id));
    w.drive_to_remainder_funded();
    w.contract.confirm_delivery(&quantity, &0);
    PegFix { w, oracle }
}

/// Half delivery of the default deal: the cooperative is owed 200,000 from
/// the 700,000 remainder and the buyer's face refund is 500,000.
fn standard(bearer: DepegLossBearer) -> PegFix {
    fixture_terms(
        Terms::default()
            .advances(1_500, 1_500)
            .depeg_loss_bearer(bearer),
        common::CONTRACTED_QUANTITY / 2,
    )
}

/// Advances covering 9,000 bps leave only 100,000 escrowed at settlement, so
/// a buyer-bears share of even a small depeg needs a top-up beyond escrow.
fn thin_remainder() -> PegFix {
    fixture_terms(
        Terms::default()
            .advances(4_500, 4_500)
            .depeg_loss_bearer(DepegLossBearer::Buyer),
        common::CONTRACTED_QUANTITY,
    )
}

#[test]
fn worked_example_cooperative_bears_the_whole_depeg() {
    let p = standard(DepegLossBearer::Cooperative);
    p.open_hold_and_expire();
    p.w.contract.settle();
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(p.coop_received(300_000), COOP_FACE);
    assert_eq!(p.w.token.balance(&p.w.buyer), REMAINDER - COOP_FACE);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
}

#[test]
fn worked_example_buyer_bears_the_whole_depeg() {
    // At $0.95, 200,000 tokens are worth 190,000 on-peg; making the
    // cooperative whole takes 200,000 / 0.95 = 210,526 tokens.
    let p = standard(DepegLossBearer::Buyer);
    p.open_hold_and_expire();
    p.w.contract.settle();
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(p.coop_received(300_000), 210_526);
    assert_eq!(p.w.token.balance(&p.w.buyer), REMAINDER - 210_526);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
}

#[test]
fn worked_example_split_bearer() {
    // Buyer bears 5,000 bps of the 10,526 gap: 205,263.
    let p = standard(DepegLossBearer::Split(5_000));
    p.open_hold_and_expire();
    p.w.contract.settle();
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(p.coop_received(300_000), 205_263);
    assert_eq!(p.w.token.balance(&p.w.buyer), REMAINDER - 205_263);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
}

#[test]
fn worked_example_token_above_peg_scales_down_by_the_same_rule() {
    // 1.05: the cooperative's tokens are worth more than face, so a
    // buyer-bears-all rule hands the excess back: 200,000 / 1.05 = 190,476.
    let p = standard(DepegLossBearer::Buyer);
    p.quote(ABOVE_PEG);
    assert_eq!(p.w.contract.try_settle(), Err(Ok(Error::DepegDetected)));
    p.w.contract.check_peg();
    p.w.set_time(HOLD + 1);
    p.quote(ABOVE_PEG);
    p.w.contract.settle();
    assert_eq!(p.coop_received(300_000), 190_476);
    assert_eq!(p.w.token.balance(&p.w.buyer), REMAINDER - 190_476);
}

#[test]
fn buyer_topup_window_funds_the_reference_asset_difference() {
    let p = thin_remainder();
    p.open_hold_and_expire();
    p.w.contract.check_peg();

    let topup =
        p.w.contract
            .get_depeg_topup()
            .expect("top-up window opened");
    assert_eq!(
        topup,
        DepegTopUp {
            price: OFF_PEG,
            unadjusted: 100_000,
            adjusted: 105_263,
            amount: 5_263,
            deadline: p.w.now() + common::REMAINDER_WINDOW,
            funded: false,
        }
    );

    // Settlement refuses instead of taking the unfunded part from the
    // cooperative, and writes nothing.
    assert_eq!(
        p.w.contract.try_settle(),
        Err(Ok(Error::DepegTopupUnfunded))
    );
    assert_eq!(p.w.status(), Status::Delivered);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 100_000);

    p.w.token_admin.mint(&p.w.buyer, &10_000);
    p.w.contract.fund_depeg_topup();
    let funded = p.w.contract.get_depeg_topup().unwrap();
    assert!(funded.funded);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 105_263);
    assert_eq!(p.w.token.balance(&p.w.buyer), 10_000 - 5_263);

    p.w.contract.settle();
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(p.coop_received(900_000), 105_263);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
    assert_eq!(p.w.token.balance(&p.w.buyer), 10_000 - 5_263);
}

#[test]
fn fund_depeg_topup_opens_the_window_on_demand() {
    let p = thin_remainder();
    p.open_hold_and_expire();
    assert_eq!(p.w.contract.get_depeg_topup(), None);

    // No post-expiry `check_peg`: settlement computes the same obligation
    // and refuses, then the buyer's top-up call opens and funds it at once.
    assert_eq!(
        p.w.contract.try_settle(),
        Err(Ok(Error::DepegTopupUnfunded))
    );
    p.w.token_admin.mint(&p.w.buyer, &10_000);
    p.w.contract.fund_depeg_topup();
    let opened = p.w.contract.get_depeg_topup().unwrap();
    assert_eq!(opened.amount, 5_263);
    assert!(opened.funded);

    p.w.contract.settle();
    assert_eq!(p.coop_received(900_000), 105_263);
}

#[test]
fn expired_depeg_topup_defaults_the_buyer_to_the_cooperative() {
    let p = thin_remainder();
    p.open_hold_and_expire();
    p.w.contract.check_peg();
    let deadline = p.w.contract.get_depeg_topup().unwrap().deadline;

    p.w.set_time(deadline);
    assert_eq!(
        p.w.contract.try_expire_depeg_topup_window(),
        Err(Ok(Error::DepegTopupWindowNotPassed))
    );

    p.w.set_time(deadline + 1);
    assert_eq!(
        p.w.contract.try_fund_depeg_topup(),
        Err(Ok(Error::DepegTopupWindowPassed))
    );
    p.w.contract.expire_depeg_topup_window();
    assert_eq!(p.w.status(), Status::Defaulted);
    assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
    assert_eq!(p.w.token.balance(&p.w.cooperative), 1_000_000);
}

#[test]
fn funding_exactly_at_the_topup_deadline_succeeds() {
    let p = thin_remainder();
    p.open_hold_and_expire();
    p.w.contract.check_peg();
    let deadline = p.w.contract.get_depeg_topup().unwrap().deadline;

    p.w.token_admin.mint(&p.w.buyer, &10_000);
    p.w.set_time(deadline);
    p.w.contract.fund_depeg_topup();
    assert!(p.w.contract.get_depeg_topup().unwrap().funded);
    assert_eq!(
        p.w.contract.try_expire_depeg_topup_window(),
        Err(Ok(Error::DepegTopupAlreadyFunded))
    );
}

#[test]
fn peg_recovery_clears_an_unfunded_topup_and_settles_at_face() {
    let p = thin_remainder();
    p.open_hold_and_expire();
    p.w.contract.check_peg();
    assert!(p.w.contract.get_depeg_topup().is_some());

    p.quote(PEG);
    p.w.contract.check_peg();
    assert_eq!(p.w.contract.get_depeg_topup(), None);
    p.w.contract.settle();
    assert_eq!(p.coop_received(900_000), 100_000);
}

#[test]
fn split_bps_above_ten_thousand_is_rejected_at_initialize() {
    let env = Env::default();
    env.mock_all_auths();
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &id);
    let terms = commitment_terms(
        &env,
        &Terms::default().depeg_loss_bearer(DepegLossBearer::Split(10_001)),
    );
    assert_eq!(
        contract.try_initialize(
            &buyer,
            &cooperative,
            &warehouse,
            &token,
            &terms,
            &test_meta(&env),
            &None,
            &None,
        ),
        Err(Ok(Error::InvalidDepegConfig))
    );
}

#[test]
fn depeg_settlement_conserves_the_remainder_for_every_bearer_and_price() {
    let bearers = [
        DepegLossBearer::Cooperative,
        DepegLossBearer::Buyer,
        DepegLossBearer::Split(0),
        DepegLossBearer::Split(2_500),
        DepegLossBearer::Split(5_000),
        DepegLossBearer::Split(7_500),
        DepegLossBearer::Split(10_000),
    ];
    let prices = [
        80_000_000_000_000i128,
        95_000_000_000_000,
        99_000_000_000_000,
        101_000_000_000_000,
        105_000_000_000_000,
        125_000_000_000_000,
    ];
    for bearer in bearers {
        for price in prices {
            let p = standard(bearer);
            p.open_hold_and_expire();
            let escrow_before = p.w.token.balance(&p.w.contract.address);
            let coop_before = p.w.token.balance(&p.w.cooperative);
            let buyer_before = p.w.token.balance(&p.w.buyer);
            p.w.contract.settle();
            let coop_paid = p.w.token.balance(&p.w.cooperative) - coop_before;
            let buyer_paid = p.w.token.balance(&p.w.buyer) - buyer_before;
            assert_eq!(p.w.token.balance(&p.w.contract.address), 0);
            assert_eq!(
                coop_paid + buyer_paid,
                escrow_before,
                "conservation broke for {bearer:?} at {price}"
            );
        }
    }
}
