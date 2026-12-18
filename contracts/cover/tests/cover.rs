//! #435 — parametric drought cover, end to end against the real escrow and a
//! mock index oracle: no breach, breach, stale index, and everything that
//! must not move the escrow's own funds.

use harvestlock_cover::{
    CoverContract, CoverContractClient, CoverState, CoverTerms, Error, PayoutStep,
};
use harvestlock_escrow::testutils::{world_in, World, WINDOW};
use harvestlock_escrow::{Error as EscrowError, Status};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, MockAuth, MockAuthInvoke};
use soroban_sdk::{vec, Address, Env, IntoVal, Symbol, Vec};

mod index_oracle {
    use harvestlock_cover::IndexReading;
    use soroban_sdk::{contract, contractimpl, Env, Symbol};

    /// Answers for exactly the regions and seasons it was given.
    #[contract]
    pub struct MockIndexOracle;

    #[contractimpl]
    impl MockIndexOracle {
        pub fn publish(env: Env, region: Symbol, season: u32, value: i128, timestamp: u64) {
            env.storage()
                .instance()
                .set(&(region, season), &IndexReading { value, timestamp });
        }

        pub fn index(env: Env, region: Symbol, season: u32) -> Option<IndexReading> {
            env.storage().instance().get(&(region, season))
        }
    }
}
use index_oracle::{MockIndexOracle, MockIndexOracleClient};

const SEASON: u32 = 2027;
const SEASON_END: u64 = 100 * 24 * 60 * 60;
const MAX_AGE: u64 = 7 * 24 * 60 * 60;
const CLAIM_DEADLINE: u64 = SEASON_END + 60 * 24 * 60 * 60;
const COVERAGE: i128 = 400_000;
const PREMIUM: i128 = 20_000;
const DEPOSIT: i128 = 300_000;

struct Scene {
    s: World,
    cover: CoverContractClient<'static>,
    oracle: MockIndexOracleClient<'static>,
    provider: Address,
}

fn region(env: &Env) -> Symbol {
    Symbol::new(env, "KANO")
}

/// Below 300 mm pays 40%, below 200 mm pays everything.
fn terms(s: &World, provider: &Address, oracle: &Address) -> CoverTerms {
    let env = &s.env;
    CoverTerms {
        escrow: s.contract.address.clone(),
        provider: provider.clone(),
        token: s.token.address.clone(),
        coverage: COVERAGE,
        premium: PREMIUM,
        index_oracle: oracle.clone(),
        region: region(env),
        season: SEASON,
        season_end: SEASON_END,
        max_index_age_secs: MAX_AGE,
        claim_deadline: CLAIM_DEADLINE,
        payout_schedule: vec![
            env,
            PayoutStep {
                index_at_or_below: 300,
                payout_bps: 4_000,
            },
            PayoutStep {
                index_at_or_below: 200,
                payout_bps: 10_000,
            },
        ],
        buyer_share_bps: 7_500,
    }
}

/// An escrow in `Draft` with a deployed, unfunded cover.
fn scene() -> Scene {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    let [buyer, cooperative, warehouse, provider] =
        core::array::from_fn(|_| Address::generate(&env));
    let s = world_in(&env, buyer, cooperative, warehouse, 1_500, 1_500, WINDOW);
    s.token_admin.mint(&s.buyer, &PREMIUM);
    s.token_admin.mint(&provider, &COVERAGE);
    let oracle = MockIndexOracleClient::new(&env, &env.register(MockIndexOracle, ()));
    let id = env.register(CoverContract, (terms(&s, &provider, &oracle.address),));
    let cover = CoverContractClient::new(&env, &id);
    Scene {
        s,
        cover,
        oracle,
        provider,
    }
}

/// The same, with the cover funded, attached and activated by `lock`.
fn active() -> Scene {
    let x = scene();
    x.cover.fund();
    x.s.contract.set_cover(&Some(x.cover.address.clone()));
    x.s.contract.lock();
    x
}

impl Scene {
    fn publish(&self, value: i128, timestamp: u64) {
        self.oracle
            .publish(&region(&self.s.env), &SEASON, &value, &timestamp);
    }

    fn balance(&self, who: &Address) -> i128 {
        self.s.token.balance(who)
    }

    /// Claims at `now` and returns what the buyer and cooperative received.
    fn claim(&self) -> (i128, i128) {
        let before = (
            self.balance(&self.s.buyer),
            self.balance(&self.s.cooperative),
        );
        self.cover.claim_cover();
        (
            self.balance(&self.s.buyer) - before.0,
            self.balance(&self.s.cooperative) - before.1,
        )
    }
}

// ---------- funding at lock ----------

#[test]
fn lock_takes_the_premium_for_the_cover_and_the_deposit_for_the_escrow() {
    let x = active();
    assert_eq!(x.balance(&x.cover.address), COVERAGE + PREMIUM);
    assert_eq!(x.balance(&x.s.contract.address), DEPOSIT);
    assert_eq!(
        x.balance(&x.s.buyer),
        x.s.total_amount + PREMIUM - DEPOSIT - PREMIUM
    );
    assert_eq!(x.cover.state(), CoverState::Active);
    assert_eq!(x.s.contract.get_cover(), Some(x.cover.address.clone()));
}

#[test]
fn a_deal_cannot_lock_behind_a_cover_nobody_funded() {
    let x = scene();
    x.s.contract.set_cover(&Some(x.cover.address.clone()));
    assert_eq!(
        x.s.contract.try_lock(),
        Err(Ok(EscrowError::CoverNotActivated))
    );
    assert_eq!(x.s.contract.get_status(), Status::Draft);
    assert_eq!(x.balance(&x.s.contract.address), 0, "no deposit was kept");
    // Both parties can drop the cover and go ahead without it.
    x.s.contract.set_cover(&None);
    x.s.contract.lock();
    assert_eq!(x.balance(&x.s.buyer), x.s.total_amount + PREMIUM - DEPOSIT);
}

#[test]
fn an_escrow_without_cover_locks_exactly_as_before() {
    let x = scene();
    assert_eq!(x.s.contract.get_cover(), None);
    x.s.contract.lock();
    assert_eq!(x.balance(&x.s.contract.address), DEPOSIT);
    assert_eq!(x.cover.state(), CoverState::Unfunded);
}

#[test]
fn cover_is_agreed_by_both_parties_before_the_lock() {
    let x = scene();
    let args = (Some(x.cover.address.clone()),).into_val(&x.s.env);
    let invoke = MockAuthInvoke {
        contract: &x.s.contract.address,
        fn_name: "set_cover",
        args,
        sub_invokes: &[],
    };
    for signer in [&x.s.buyer, &x.s.cooperative] {
        x.s.env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &invoke,
        }]);
        assert!(x
            .s
            .contract
            .try_set_cover(&Some(x.cover.address.clone()))
            .is_err());
    }
    x.s.env.mock_all_auths();
    x.s.contract.lock();
    assert_eq!(
        x.s.contract.try_set_cover(&Some(x.cover.address.clone())),
        Err(Ok(EscrowError::InvalidState))
    );
}

#[test]
fn only_the_escrow_can_activate_a_cover() {
    let x = scene();
    x.cover.fund();
    x.s.env.mock_auths(&[]);
    assert!(x.cover.try_activate(&x.s.buyer).is_err());
    assert_eq!(x.cover.state(), CoverState::Funded);
}

/// Once the season is over the index is known, and cover bought then would be
/// a bet on a published result.
#[test]
fn cover_cannot_start_after_the_season_ends() {
    let x = scene();
    x.cover.fund();
    x.s.contract.set_cover(&Some(x.cover.address.clone()));
    x.s.set_time(SEASON_END);
    assert_eq!(
        x.s.contract.try_lock(),
        Err(Ok(EscrowError::CoverNotActivated))
    );
    x.s.set_time(SEASON_END - 1);
    x.s.contract.lock();
    assert_eq!(x.cover.state(), CoverState::Active);
}

// ---------- the three cases the issue names ----------

#[test]
fn no_breach_pays_nothing() {
    let x = active();
    x.s.set_time(SEASON_END);
    x.publish(301, SEASON_END);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::NoBreach)));
    assert_eq!(x.balance(&x.cover.address), COVERAGE + PREMIUM);
}

#[test]
fn a_breach_pays_the_agreed_step_split_between_buyer_and_cooperative() {
    for (index, bps) in [(300, 4_000), (201, 4_000), (200, 10_000), (0, 10_000)] {
        let x = active();
        x.s.set_time(SEASON_END);
        x.publish(index, SEASON_END);
        let payout = COVERAGE * bps / 10_000;
        assert_eq!(x.claim(), (payout * 3 / 4, payout / 4), "index {index}");
        // Escrowed principal is not part of the cover.
        assert_eq!(x.balance(&x.s.contract.address), DEPOSIT);
        assert_eq!(x.s.contract.get_status(), Status::Locked);
        // What was not paid out, and the premium, are the provider's.
        x.cover.withdraw();
        assert_eq!(x.balance(&x.provider), COVERAGE + PREMIUM - payout);
        assert_eq!(x.balance(&x.cover.address), 0);
    }
}

#[test]
fn a_stale_index_is_refused_until_the_oracle_publishes_again() {
    let x = active();
    x.publish(0, SEASON_END);
    x.s.set_time(SEASON_END + MAX_AGE);
    // The last second a reading of this age is still accepted.
    let fresh = active();
    fresh.publish(0, SEASON_END);
    fresh.s.set_time(SEASON_END + MAX_AGE);
    assert_eq!(fresh.claim().0, COVERAGE * 3 / 4);

    x.s.set_time(SEASON_END + MAX_AGE + 1);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::StaleIndex)));
    assert_eq!(x.balance(&x.cover.address), COVERAGE + PREMIUM);
    x.publish(0, SEASON_END + MAX_AGE + 1);
    assert_eq!(x.claim().0, COVERAGE * 3 / 4);
}

// ---------- readings that are not an answer yet ----------

/// Cumulative rainfall is below any threshold in week one, so a reading taken
/// before the season ends proves nothing.
#[test]
fn a_mid_season_reading_is_not_a_breach() {
    let x = active();
    x.s.set_time(SEASON_END - 1);
    x.publish(0, SEASON_END - 1);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::SeasonNotOver)));
    // Still the same old reading a moment later.
    x.s.set_time(SEASON_END + 1);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::SeasonNotOver)));
}

#[test]
fn an_oracle_without_an_answer_is_an_error_not_a_payout() {
    let x = active();
    x.s.set_time(SEASON_END);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::IndexUnavailable)));
    // A breach elsewhere, or in another season, is not this cover's breach.
    let env = &x.s.env;
    x.oracle
        .publish(&Symbol::new(env, "KADUNA"), &SEASON, &0, &SEASON_END);
    x.oracle
        .publish(&region(env), &(SEASON - 1), &0, &SEASON_END);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::IndexUnavailable)));
    // Nor is a reading from the future.
    x.publish(0, SEASON_END + 1);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::IndexUnavailable)));
}

#[test]
fn an_oracle_that_is_not_a_contract_is_an_error() {
    let x = scene();
    let t = terms(&x.s, &x.provider, &Address::generate(&x.s.env));
    let cover = CoverContractClient::new(&x.s.env, &x.s.env.register(CoverContract, (t,)));
    cover.fund();
    x.s.contract.set_cover(&Some(cover.address.clone()));
    x.s.contract.lock();
    x.s.set_time(SEASON_END);
    assert_eq!(cover.try_claim_cover(), Err(Ok(Error::IndexUnavailable)));
}

// ---------- limits ----------

#[test]
fn a_cover_pays_once() {
    let x = active();
    x.s.set_time(SEASON_END);
    x.publish(250, SEASON_END);
    x.claim();
    x.publish(0, SEASON_END);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::InvalidState)));
}

#[test]
fn a_cover_that_was_never_activated_never_pays() {
    let x = scene();
    x.s.set_time(SEASON_END);
    x.publish(0, SEASON_END);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::InvalidState)));
    x.cover.fund();
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::InvalidState)));
}

#[test]
fn anyone_can_submit_the_claim() {
    let x = active();
    x.s.set_time(SEASON_END);
    x.publish(0, SEASON_END);
    x.s.env.mock_auths(&[]);
    assert_eq!(x.claim(), (COVERAGE * 3 / 4, COVERAGE / 4));
}

#[test]
fn the_claim_pays_whoever_holds_the_buyer_position_now() {
    let x = active();
    let next = Address::generate(&x.s.env);
    x.s.contract.reassign_buyer(&next);
    x.s.set_time(SEASON_END);
    x.publish(0, SEASON_END);
    assert_eq!(x.claim(), (0, COVERAGE / 4));
    assert_eq!(x.balance(&next), COVERAGE * 3 / 4);
}

#[test]
fn a_forfeited_deal_is_still_covered_and_a_cancelled_one_is_not() {
    let x = active();
    x.s.set_time(SEASON_END);
    x.publish(0, SEASON_END);
    x.s.contract.cancel();
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::DealCancelled)));
    x.cover.withdraw();
    assert_eq!(x.balance(&x.provider), COVERAGE + PREMIUM);

    // Total crop failure is the case the cover exists for.
    let x = active();
    let after_delivery = x.s.contract.get_commitment().delivery_deadline + 1;
    x.s.set_time(after_delivery);
    x.publish(0, after_delivery);
    x.s.contract.reclaim_on_nondelivery();
    assert_eq!(x.claim(), (COVERAGE * 3 / 4, COVERAGE / 4));
}

#[test]
fn the_provider_is_locked_in_until_the_claim_deadline_passes() {
    let x = active();
    assert_eq!(x.cover.try_withdraw(), Err(Ok(Error::CoverStillActive)));
    x.s.set_time(CLAIM_DEADLINE);
    x.publish(0, CLAIM_DEADLINE);
    assert_eq!(x.cover.try_withdraw(), Err(Ok(Error::CoverStillActive)));
    x.s.set_time(CLAIM_DEADLINE + 1);
    assert_eq!(x.cover.try_claim_cover(), Err(Ok(Error::ClaimWindowPassed)));
    x.cover.withdraw();
    assert_eq!(x.balance(&x.provider), COVERAGE + PREMIUM);
    assert_eq!(x.cover.try_withdraw(), Err(Ok(Error::InvalidState)));
}

#[test]
fn a_provider_can_back_out_until_the_lock() {
    let x = scene();
    x.cover.fund();
    assert_eq!(x.cover.try_fund(), Err(Ok(Error::InvalidState)));
    x.cover.withdraw();
    assert_eq!(x.balance(&x.provider), COVERAGE);
    x.s.contract.set_cover(&Some(x.cover.address.clone()));
    assert_eq!(
        x.s.contract.try_lock(),
        Err(Ok(EscrowError::CoverNotActivated))
    );
}

#[test]
fn only_the_provider_can_withdraw_before_the_lock() {
    let x = scene();
    x.cover.fund();
    x.s.env.mock_auths(&[]);
    assert!(x.cover.try_withdraw().is_err());
}

// ---------- terms ----------

fn rejects(change: impl Fn(&Env, &mut CoverTerms)) -> bool {
    let x = scene();
    let mut t = terms(&x.s, &x.provider, &x.oracle.address);
    change(&x.s.env, &mut t);
    let env = x.s.env.clone();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        env.register(CoverContract, (t,));
    }))
    .is_err()
}

#[test]
fn terms_that_could_not_pay_as_agreed_are_refused_at_deploy() {
    let step = |index_at_or_below, payout_bps| PayoutStep {
        index_at_or_below,
        payout_bps,
    };
    assert!(!rejects(|_, _| {}));
    assert!(rejects(|_, t| t.coverage = 0));
    assert!(rejects(|_, t| t.coverage = i128::MAX));
    assert!(rejects(|_, t| t.premium = -1));
    assert!(rejects(|_, t| t.premium = i128::MAX));
    assert!(rejects(|_, t| t.buyer_share_bps = 10_001));
    assert!(rejects(|_, t| t.max_index_age_secs = 0));
    assert!(rejects(|_, t| t.claim_deadline = t.season_end));
    assert!(rejects(|env, t| t.payout_schedule = Vec::new(env)));
    assert!(rejects(|env, t| t.payout_schedule = vec![env, step(300, 0)]));
    assert!(rejects(
        |env, t| t.payout_schedule = vec![env, step(300, 10_001)]
    ));
    // A drier season must never pay less, and no step may be unreachable.
    assert!(rejects(|env, t| {
        t.payout_schedule = vec![env, step(300, 5_000), step(200, 4_000)]
    }));
    assert!(rejects(|env, t| {
        t.payout_schedule = vec![env, step(200, 4_000), step(300, 5_000)]
    }));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever the index and the order of calls, the cover's funds only ever
    /// go to its three parties, the payout never exceeds the coverage, and
    /// the escrow's principal is returned as if there were no cover.
    #[test]
    fn cover_funds_are_conserved_and_never_mix_with_principal(
        index in -10i128..400,
        coverage in 1i128..=COVERAGE,
        premium in 0i128..=PREMIUM,
        share in 0u32..=10_000,
        claim_first in any::<bool>(),
    ) {
        let x = scene();
        let mut t = terms(&x.s, &x.provider, &x.oracle.address);
        t.coverage = coverage;
        t.premium = premium;
        t.buyer_share_bps = share;
        let env = &x.s.env;
        let cover = CoverContractClient::new(env, &env.register(CoverContract, (t,)));
        cover.fund();
        x.s.contract.set_cover(&Some(cover.address.clone()));
        x.s.contract.lock();

        let end = x.s.contract.get_commitment().delivery_deadline + 1;
        x.s.set_time(end);
        x.publish(index, end);
        let buyer_before = x.balance(&x.s.buyer);
        if claim_first {
            let _ = cover.try_claim_cover();
            x.s.contract.reclaim_on_nondelivery();
        } else {
            x.s.contract.reclaim_on_nondelivery();
            let _ = cover.try_claim_cover();
        }
        let to_buyer = x.balance(&x.s.buyer) - buyer_before - DEPOSIT;
        let to_cooperative = x.balance(&x.s.cooperative);
        let payout = to_buyer + to_cooperative;

        let bps = if index <= 200 { 10_000 } else if index <= 300 { 4_000 } else { 0 };
        prop_assert_eq!(payout, coverage * bps / 10_000);
        prop_assert!(payout <= coverage);
        prop_assert_eq!(to_buyer, payout * i128::from(share) / 10_000);
        prop_assert_eq!(x.balance(&x.s.contract.address), 0);

        x.s.set_time(CLAIM_DEADLINE + 1);
        cover.withdraw();
        prop_assert_eq!(x.balance(&cover.address), 0);
        prop_assert_eq!(x.balance(&x.provider), COVERAGE + premium - payout);
    }
}
