//! Two oracle sources with a divergence bound (#419) and the time-weighted
//! rate (#420).
//!
//! `tests/oracle_fault_injection.rs` covers what one broken oracle does to a
//! single-source commitment. This suite injects faults into one or both of two
//! sources, and into the *history* a TWAP reads, and checks the rate the
//! escrow computes by hand-worked numbers. The cost of both features against
//! the real Reflector binary is measured in `tests/reflector_oracle_costs.rs`.

#[path = "common/mod.rs"]
mod common;

use common::World;
use harvestlock_escrow::testutils::{commitment_terms, test_meta, Terms};
use harvestlock_escrow::{
    Error, EscrowContract, EscrowContractClient, OracleConfig, OracleRate, Status,
};
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Ledger as _};
use soroban_sdk::{token, Address, Env, IntoVal, Map, Symbol, TryFromVal, Val, Vec};

const NOW: u64 = 1_000_000;
const MAX_AGE: u64 = 3_600;
const DENOMINATED: i128 = 1_000_000;
/// 1.75 at 14 decimals.
const PRICE: i128 = 175_000_000_000_000;
const BOUND_BPS: u32 = 200;

// ---------- the scripted oracle ----------

mod scripted_oracle {
    use soroban_sdk::{
        contract, contractimpl, contracttype, symbol_short, Address, Env, IntoVal, Symbol, Val, Vec,
    };

    #[contracttype]
    #[derive(Clone, PartialEq)]
    pub enum Asset {
        Stellar(Address),
        Other(Symbol),
    }

    #[contracttype]
    #[derive(Clone)]
    pub struct PriceData {
        pub price: i128,
        pub timestamp: u64,
    }

    #[contract]
    pub struct ScriptedOracle;

    #[contractimpl]
    impl ScriptedOracle {
        /// Replaces the history. Returned verbatim, so a test can also script
        /// an order no honest oracle would produce.
        pub fn set_history(env: Env, quotes: Vec<PriceData>) {
            env.storage()
                .instance()
                .set(&symbol_short!("hist"), &quotes);
        }

        pub fn set_decimals(env: Env, decimals: u32) {
            env.storage()
                .instance()
                .set(&symbol_short!("dec"), &decimals);
        }

        /// Quotes only `asset`, like an oracle that names the pair its own way.
        pub fn set_only_asset(env: Env, asset: Asset) {
            env.storage().instance().set(&symbol_short!("only"), &asset);
        }

        /// `price`: both price calls crash. `dec`: only `decimals` does.
        /// `all`: every call does. `junk`: `prices` answers with a vector of
        /// the wrong element type.
        pub fn set_fault(env: Env, fault: Symbol) {
            env.storage()
                .instance()
                .set(&symbol_short!("fault"), &fault);
        }

        pub fn lastprice(env: Env, asset: Asset) -> Option<PriceData> {
            crash_if(&env, symbol_short!("price"));
            let only: Option<Asset> = env.storage().instance().get(&symbol_short!("only"));
            if only.is_some_and(|only| only != asset) {
                return None;
            }
            history(&env)?.first()
        }

        pub fn prices(env: Env, _asset: Asset, records: u32) -> Option<Vec<Val>> {
            crash_if(&env, symbol_short!("price"));
            let mut out = Vec::new(&env);
            if fault(&env) == Some(symbol_short!("junk")) {
                out.push_back(7u32.into_val(&env));
                return Some(out);
            }
            for quote in history(&env)?.iter().take(records as usize) {
                out.push_back(quote.into_val(&env));
            }
            Some(out)
        }

        pub fn decimals(env: Env) -> u32 {
            crash_if(&env, symbol_short!("dec"));
            env.storage()
                .instance()
                .get(&symbol_short!("dec"))
                .unwrap_or(14)
        }
    }

    fn crash_if(env: &Env, kind: Symbol) {
        let set = fault(env);
        if set == Some(kind) || set == Some(symbol_short!("all")) {
            panic!("simulated crash");
        }
    }

    fn fault(env: &Env) -> Option<Symbol> {
        env.storage().instance().get(&symbol_short!("fault"))
    }

    fn history(env: &Env) -> Option<Vec<PriceData>> {
        env.storage().instance().get(&symbol_short!("hist"))
    }
}

// ---------- harness ----------

struct Feed {
    id: Address,
    client: scripted_oracle::ScriptedOracleClient<'static>,
}

impl Feed {
    fn new(env: &Env) -> Self {
        let id = env.register(scripted_oracle::ScriptedOracle, ());
        let client = scripted_oracle::ScriptedOracleClient::new(env, &id);
        Feed { id, client }
    }

    /// `(price, age)` pairs relative to the current ledger time, newest first.
    fn publish(&self, quotes: &[(i128, u64)]) {
        let env = &self.client.env;
        let now = env.ledger().timestamp();
        let mut history = Vec::new(env);
        for (price, age) in quotes {
            history.push_back(scripted_oracle::PriceData {
                price: *price,
                timestamp: now - age,
            });
        }
        self.client.set_history(&history);
    }

    fn fault(&self, kind: &str) {
        self.client.set_fault(&Symbol::new(&self.client.env, kind));
    }
}

fn fresh_env() -> Env {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    env
}

fn single(env: &Env, primary: &Address) -> OracleConfig {
    OracleConfig {
        oracle_contract: primary.clone(),
        price_asset: Some(Symbol::new(env, "NGN")),
        stellar_asset: None,
        max_age_secs: MAX_AGE,
        denominated_amount: DENOMINATED,
        secondary_oracle: None,
        secondary_price_asset: None,
        secondary_stellar_asset: None,
        max_divergence_bps: None,
        twap_records: None,
        twap_window_secs: None,
        fx_floor: None,
        fx_cap: None,
    }
}

fn dual(env: &Env, primary: &Address, second: &Address) -> OracleConfig {
    OracleConfig {
        secondary_oracle: Some(second.clone()),
        max_divergence_bps: Some(BOUND_BPS),
        ..single(env, primary)
    }
}

/// A deployed but uninitialized commitment.
fn deploy(env: &Env) -> World {
    let sac = env.register_stellar_asset_contract_v2(Address::generate(env));
    let token_admin = token::StellarAssetClient::new(env, &sac.address());
    let buyer = Address::generate(env);
    token_admin.mint(&buyer, &(common::TOTAL_AMOUNT * 5));
    World {
        env: env.clone(),
        contract: EscrowContractClient::new(env, &env.register(EscrowContract, ())),
        token: token::Client::new(env, &sac.address()),
        token_admin,
        buyer,
        cooperative: Address::generate(env),
        warehouse: Address::generate(env),
        total_amount: common::TOTAL_AMOUNT,
        issuer: Some(sac.issuer()),
    }
}

fn try_initialize(w: &World, config: &OracleConfig) -> Result<(), Error> {
    match w.contract.try_initialize(
        &w.buyer,
        &w.cooperative,
        &w.warehouse,
        &w.token.address,
        &commitment_terms(&w.env, &Terms::default()),
        &test_meta(&w.env),
        &Some(config.clone()),
        &None,
    ) {
        Ok(_) => Ok(()),
        Err(e) => Err(e.expect("a contract error, not a host abort")),
    }
}

fn escrow(env: &Env, config: &OracleConfig) -> World {
    let w = deploy(env);
    try_initialize(&w, config).unwrap();
    w
}

fn rate(w: &World) -> Result<OracleRate, Error> {
    match w.contract.try_oracle_rate() {
        Ok(rate) => Ok(rate.unwrap()),
        Err(e) => Err(e.expect("a contract error, not a host abort")),
    }
}

fn price(w: &World) -> Result<i128, Error> {
    rate(w).map(|r| r.price)
}

/// Two feeds, both quoting `PRICE` now, and a commitment reading both.
fn dual_world() -> (World, Feed, Feed) {
    let env = fresh_env();
    let (a, b) = (Feed::new(&env), Feed::new(&env));
    a.publish(&[(PRICE, 0)]);
    b.publish(&[(PRICE, 0)]);
    let w = escrow(&env, &dual(&env, &a.id, &b.id));
    (w, a, b)
}

/// One feed and a commitment averaging it.
fn twap_world(records: u32, window_secs: u64, max_age_secs: u64) -> (World, Feed) {
    let env = fresh_env();
    let feed = Feed::new(&env);
    let config = OracleConfig {
        max_age_secs,
        twap_records: Some(records),
        twap_window_secs: Some(window_secs),
        ..single(&env, &feed.id)
    };
    (escrow(&env, &config), feed)
}

// ---------- #419: both sources fresh ----------

#[test]
fn both_fresh_and_agreeing_settles_at_the_midpoint() {
    let (w, a, b) = dual_world();
    // 1.74 and 1.76: 115 bps apart, inside the 200 bps bound.
    a.publish(&[(174_000_000_000_000, 10)]);
    b.publish(&[(176_000_000_000_000, 40)]);
    assert_eq!(
        rate(&w),
        Ok(OracleRate {
            price: PRICE,
            timestamp: NOW - 40, // the older of the two
        })
    );

    w.drive_to_delivered();
    w.contract.resolve_fx_shortfall();
    let c = w.contract.get_commitment();
    assert_eq!(c.fx_recorded_price, PRICE);
    assert_eq!(c.fx_adjusted_total, 1_750_000);
    assert_eq!(c.fx_shortfall_amount, 750_000);
    w.contract.fund_fx_shortfall();
    w.contract.settle();
    assert_eq!(w.token.balance(&w.cooperative), 1_750_000);
}

#[test]
fn divergent_sources_hold_the_commitment_until_they_converge() {
    let (w, _a, b) = dual_world();
    b.publish(&[(PRICE * 11 / 10, 0)]);
    assert_eq!(rate(&w), Err(Error::OraclePricesDiverged));

    // Delivery is not blocked, and records no rate.
    w.drive_to_delivered();
    assert_eq!(w.contract.get_commitment().fx_recorded_price, 0);
    assert_eq!(
        w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OraclePricesDiverged))
    );
    assert_eq!(w.contract.try_settle(), Err(Ok(Error::FxNotResolved)));
    let c = w.contract.get_commitment();
    assert!(!c.fx_resolved && c.fx_adjusted_total == 0);
    assert_eq!(w.status(), Status::Delivered);

    // The wait is visible, and ends by itself once the feeds agree.
    w.contract.refresh_fx_quote_status();
    assert!(w.contract.get_commitment().fx_quote_stale);
    b.publish(&[(PRICE, 0)]);
    w.contract.refresh_fx_quote_status();
    assert!(!w.contract.get_commitment().fx_quote_stale);
    w.contract.resolve_fx_shortfall();
    assert_eq!(w.contract.get_commitment().fx_adjusted_total, 1_750_000);
}

/// 200 bps of the lower price is accepted, one unit more is not, whichever
/// source is the low one.
#[test]
fn divergence_bound_is_inclusive_and_symmetric() {
    let (w, a, b) = dual_world();
    let high = PRICE + PRICE / 50;
    for (low_feed, high_feed) in [(&a, &b), (&b, &a)] {
        low_feed.publish(&[(PRICE, 0)]);
        high_feed.publish(&[(high, 0)]);
        assert_eq!(price(&w), Ok(PRICE + PRICE / 100));
        high_feed.publish(&[(high + 1, 0)]);
        assert_eq!(price(&w), Err(Error::OraclePricesDiverged));
    }
}

#[test]
fn each_source_is_normalised_from_its_own_decimals() {
    let (w, a, b) = dual_world();
    a.client.set_decimals(&7);
    a.publish(&[(17_500_000, 0)]);
    b.client.set_decimals(&18);
    b.publish(&[(1_750_000_000_000_000_000, 0)]);
    // Same 1.75 from both, reported at 14 decimals.
    assert_eq!(price(&w), Ok(PRICE));

    w.drive_to_delivered();
    w.contract.resolve_fx_shortfall();
    assert_eq!(w.contract.get_commitment().fx_adjusted_total, 1_750_000);
}

#[test]
fn the_second_source_can_name_the_asset_its_own_way() {
    use scripted_oracle::Asset;
    let env = fresh_env();
    let (a, b) = (Feed::new(&env), Feed::new(&env));
    a.publish(&[(PRICE, 0)]);
    b.publish(&[(PRICE + PRICE / 100, 0)]);
    let (both, only_primary) = (Ok(PRICE + PRICE / 200), Ok(PRICE));

    let mut config = dual(&env, &a.id, &b.id);
    let token = Address::generate(&env);
    b.client.set_only_asset(&Asset::Stellar(token.clone()));
    assert_eq!(price(&escrow(&env, &config)), only_primary);
    config.secondary_stellar_asset = Some(token);
    assert_eq!(price(&escrow(&env, &config)), both);

    config.secondary_stellar_asset = None;
    config.secondary_price_asset = Some(Symbol::new(&env, "NGNUSD"));
    assert_eq!(price(&escrow(&env, &config)), only_primary);
    b.client
        .set_only_asset(&Asset::Other(Symbol::new(&env, "NGNUSD")));
    assert_eq!(price(&escrow(&env, &config)), both);
}

// ---------- #419: one source unusable ----------

#[test]
fn one_stale_source_leaves_the_other_to_answer() {
    let (w, a, b) = dual_world();
    for (stale, fresh) in [(&a, &b), (&b, &a)] {
        // Wildly different, so using it would show up as divergence.
        stale.publish(&[(PRICE * 2, MAX_AGE + 1)]);
        fresh.publish(&[(PRICE, 5)]);
        assert_eq!(
            rate(&w),
            Ok(OracleRate {
                price: PRICE,
                timestamp: NOW - 5
            })
        );
    }
}

#[test]
fn one_source_down_still_settles() {
    for primary_is_down in [true, false] {
        let env = fresh_env();
        let up = Feed::new(&env);
        up.publish(&[(PRICE, 0)]);
        let down = Address::generate(&env); // no contract there
        let config = if primary_is_down {
            dual(&env, &down, &up.id)
        } else {
            dual(&env, &up.id, &down)
        };
        let w = escrow(&env, &config);
        w.drive_to_delivered();
        w.contract.resolve_fx_shortfall();
        assert_eq!(w.contract.get_commitment().fx_adjusted_total, 1_750_000);
    }
}

/// The delivery rate was recorded while both were up; the primary then dies.
/// Resolution must not need the primary's `decimals()` to use that record.
#[test]
fn a_primary_that_dies_after_delivery_does_not_block_resolution() {
    let (w, a, _b) = dual_world();
    w.drive_to_delivered();
    assert_eq!(w.contract.get_commitment().fx_recorded_price, PRICE);
    a.fault("all");
    w.contract.resolve_fx_shortfall();
    assert_eq!(w.contract.get_commitment().fx_adjusted_total, 1_750_000);
}

/// Every other way one source can be unusable also leaves the healthy one to
/// answer, including a scale or price that cannot be normalised.
#[test]
fn any_unusable_source_is_set_aside() {
    type Break = fn(&Feed);
    let faults: [(&str, Break); 8] = [
        ("crashing price", |f| f.fault("price")),
        ("crashing decimals", |f| f.fault("dec")),
        ("no quote", |f| f.publish(&[])),
        ("zero price", |f| f.publish(&[(0, 0)])),
        ("negative price", |f| f.publish(&[(-PRICE, 0)])),
        ("absurd decimals", |f| f.client.set_decimals(&200)),
        ("overflowing rescale", |f| {
            f.client.set_decimals(&0);
            f.publish(&[(i128::MAX / 2, 0)]);
        }),
        ("rescales to zero", |f| {
            f.client.set_decimals(&30);
            f.publish(&[(1, 0)]);
        }),
    ];
    for (name, break_feed) in faults {
        for broken in [0, 1] {
            let (w, a, b) = dual_world();
            break_feed([&a, &b][broken]);
            assert_eq!(price(&w), Ok(PRICE), "{name}, source {broken}");
        }
    }
}

#[test]
fn neither_source_usable_reports_staleness_first_then_the_primary() {
    let (w, a, b) = dual_world();
    a.publish(&[(PRICE, MAX_AGE + 1)]);
    b.fault("price");
    assert_eq!(price(&w), Err(Error::OracleStale));

    let (w, a, b) = dual_world();
    a.fault("price");
    b.publish(&[(PRICE, MAX_AGE + 1)]);
    assert_eq!(price(&w), Err(Error::OracleStale));

    let (w, a, b) = dual_world();
    a.fault("price");
    b.publish(&[]);
    assert_eq!(price(&w), Err(Error::OracleUnavailable));
    w.drive_to_delivered();
    assert_eq!(
        w.contract.try_refresh_fx_quote_status(),
        Err(Ok(Error::OracleUnavailable))
    );
}

#[test]
fn prices_too_large_to_compare_are_refused_not_trapped() {
    let (w, a, b) = dual_world();
    // Gap * 10_000 overflows.
    b.publish(&[(i128::MAX / 2, 0)]);
    assert_eq!(price(&w), Err(Error::OracleConversionOutOfRange));
    // Equal, so only lower price * bound overflows.
    a.publish(&[(i128::MAX / 2, 0)]);
    assert_eq!(price(&w), Err(Error::OracleConversionOutOfRange));
}

// ---------- #420: the average ----------

#[test]
fn twap_weights_each_price_by_how_long_it_held() {
    let (w, feed) = twap_world(5, 1_000, MAX_AGE);
    // 400 s at 100, 300 s at 200, 300 s at 400.
    feed.publish(&[(100, 400), (200, 700), (400, 1_000)]);
    assert_eq!(
        rate(&w),
        Ok(OracleRate {
            price: (400 * 100 + 300 * 200 + 300 * 400) / 1_000,
            timestamp: NOW - 400,
        })
    );
}

/// The case the issue is about: a spike in the round right before settlement.
#[test]
fn an_outlier_moves_the_rate_only_by_its_share_of_the_window() {
    let (w, feed) = twap_world(12, 3_600, MAX_AGE);
    let mut rounds = std::vec![(PRICE * 2, 300)];
    rounds.extend((2..=12).map(|i| (PRICE, i * 300)));
    feed.publish(&rounds);
    // Double the price for 1 of 12 rounds: +1/12, where `lastprice` says +100%.
    assert_eq!(price(&w), Ok(PRICE + PRICE / 12));

    // A spike printed in this very second has held for no time at all.
    rounds = std::vec![(PRICE * 100, 0)];
    rounds.extend((1..=11).map(|i| (PRICE, i * 300)));
    feed.publish(&rounds);
    assert_eq!(price(&w), Ok(PRICE));
}

#[test]
fn twap_clips_the_record_straddling_the_window_and_ignores_older_ones() {
    let (w, feed) = twap_world(5, 1_000, MAX_AGE);
    // 200 was already in force when the window opened: it counts for the
    // window's first 500 s, not for its full 1_000. 9_999 was not.
    feed.publish(&[(100, 500), (200, 1_500), (9_999, 1_600)]);
    assert_eq!(price(&w), Ok(150));
    // Neither does a bad record back there matter.
    for opened in [1_000, 1_500] {
        feed.publish(&[(100, 500), (200, opened), (-1, 1_600)]);
        assert_eq!(price(&w), Ok(150));
    }
}

/// Staleness per record: a price counts for at most `max_age_secs`, so the
/// print before a gap does not get the whole gap's weight.
#[test]
fn a_gap_is_left_out_instead_of_stretching_the_record_before_it() {
    let (w, feed) = twap_world(5, 2_000, 300);
    // 100 for 200 s; 700 for 300 s of the 1_300 s gap that follows it; then
    // 100 for 300 s and for 200 s.
    feed.publish(&[(100, 200), (700, 1_500), (100, 1_800), (100, 2_000)]);
    assert_eq!(
        price(&w),
        Ok((200 * 100 + 300 * 700 + 300 * 100 + 200 * 100) / 1_000)
    );
}

/// A price that lapsed before the window opened contributes nothing.
#[test]
fn a_record_that_expired_before_the_window_does_not_count() {
    let (w, feed) = twap_world(5, 1_000, 600);
    feed.publish(&[(100, 600), (9_999, 1_700)]);
    assert_eq!(price(&w), Ok(100));
}

#[test]
fn twap_needs_half_its_window_covered() {
    let (w, feed) = twap_world(5, 1_001, 500);
    // Half of 1_001, rounded up, is 501.
    feed.publish(&[(100, 1), (100, 501)]);
    assert_eq!(price(&w), Ok(100));
    feed.publish(&[(100, 500)]);
    assert_eq!(price(&w), Err(Error::OracleHistoryTooThin));
    // One brand-new print is no average at all.
    feed.publish(&[(100, 0)]);
    assert_eq!(price(&w), Err(Error::OracleHistoryTooThin));

    // Like a stale quote: settlement waits, and says so.
    w.drive_to_delivered();
    assert_eq!(
        w.contract.try_resolve_fx_shortfall(),
        Err(Ok(Error::OracleHistoryTooThin))
    );
    w.contract.refresh_fx_quote_status();
    assert!(w.contract.get_commitment().fx_quote_stale);
}

#[test]
fn a_stale_newest_record_is_refused_however_good_the_history() {
    let (w, feed) = twap_world(5, 3_000, 1_000);
    let history = |newest| [(100, newest), (100, 1_500), (100, 2_000), (100, 3_000)];
    feed.publish(&history(1_000));
    assert_eq!(price(&w), Ok(100));
    feed.publish(&history(1_001));
    assert_eq!(price(&w), Err(Error::OracleStale));
}

#[test]
fn only_the_configured_number_of_records_is_averaged() {
    let (w, feed) = twap_world(2, 1_000, MAX_AGE);
    feed.publish(&[(100, 300), (200, 600), (9_999, 1_000)]);
    assert_eq!(price(&w), Ok(150));
}

#[test]
fn malformed_histories_are_refused() {
    let (w, feed) = twap_world(5, 1_000, MAX_AGE);
    for (name, history) in [
        ("oldest first", [(100, 900), (100, 100)]),
        ("same timestamp twice", [(100, 600), (100, 600)]),
        ("zero price", [(100, 100), (0, 900)]),
        ("negative price", [(100, 100), (-100, 900)]),
        ("bad newest price", [(0, 100), (100, 900)]),
    ] {
        feed.publish(&history);
        assert_eq!(price(&w), Err(Error::OraclePriceInvalid), "{name}");
    }

    feed.publish(&[(i128::MAX / 2, 1_000)]);
    assert_eq!(price(&w), Err(Error::OracleConversionOutOfRange), "product");
    feed.publish(&[(i128::MAX / 600, 500), (i128::MAX / 600, 1_000)]);
    assert_eq!(price(&w), Err(Error::OracleConversionOutOfRange), "sum");

    feed.publish(&[]);
    assert_eq!(price(&w), Err(Error::OraclePriceUnavailable));

    feed.publish(&[(100, 0), (100, 900)]);
    w.env.ledger().set_timestamp(NOW - 1);
    assert_eq!(price(&w), Err(Error::OracleTimestampInFuture));
    w.env.ledger().set_timestamp(NOW);

    feed.fault("junk");
    assert_eq!(price(&w), Err(Error::OracleUnavailable), "undecodable");
    feed.fault("price");
    assert_eq!(price(&w), Err(Error::OracleUnavailable), "crash");
}

#[test]
fn an_asset_never_quoted_is_price_unavailable() {
    let (w, _feed) = twap_world(5, 1_000, MAX_AGE);
    assert_eq!(price(&w), Err(Error::OraclePriceUnavailable));
}

#[test]
fn settlement_uses_the_average_recorded_at_delivery() {
    let (w, feed) = twap_world(5, 1_000, MAX_AGE);
    feed.publish(&[(PRICE * 2, 100), (PRICE, 1_000)]);
    w.drive_to_delivered();
    feed.publish(&[(1, 0)]);
    w.contract.resolve_fx_shortfall();
    let c = w.contract.get_commitment();
    assert_eq!(c.fx_recorded_price, PRICE * 11 / 10);
    assert_eq!(c.fx_adjusted_total, 1_925_000);
}

/// Both features together: each source is averaged first, so a last-second
/// spike in one does not make the two diverge.
#[test]
fn each_of_two_sources_is_averaged_before_they_are_compared() {
    let env = fresh_env();
    let (a, b) = (Feed::new(&env), Feed::new(&env));
    let mut config = dual(&env, &a.id, &b.id);
    a.publish(&[(PRICE * 2, 10), (PRICE, 1_000)]); // averages to +1%
    b.publish(&[(PRICE, 500), (PRICE, 1_000)]);
    assert_eq!(
        price(&escrow(&env, &config)),
        Err(Error::OraclePricesDiverged)
    );
    config.twap_records = Some(5);
    config.twap_window_secs = Some(1_000);
    assert_eq!(price(&escrow(&env, &config)), Ok(PRICE + PRICE / 200));
}

// ---------- configuration ----------

#[test]
fn second_source_and_twap_terms_are_validated() {
    let env = fresh_env();
    let (a, b) = (Address::generate(&env), Address::generate(&env));
    let second = |edit: fn(&mut OracleConfig)| {
        let mut config = dual(&env, &a, &b);
        edit(&mut config);
        config
    };
    let twap = |records, window_secs| OracleConfig {
        twap_records: Some(records),
        twap_window_secs: Some(window_secs),
        ..single(&env, &a)
    };

    for config in [
        dual(&env, &a, &a), // one contract is one point of failure
        second(|c| c.max_divergence_bps = Some(0)),
        second(|c| c.max_divergence_bps = Some(10_001)),
        second(|c| c.max_divergence_bps = None),
        second(|c| c.secondary_oracle = None),
        second(|c| {
            c.secondary_price_asset = c.price_asset.clone();
            c.secondary_stellar_asset = Some(c.oracle_contract.clone());
        }),
        // Second-source terms without a second source.
        OracleConfig {
            secondary_price_asset: Some(Symbol::new(&env, "NGN")),
            ..single(&env, &a)
        },
        OracleConfig {
            secondary_stellar_asset: Some(b.clone()),
            ..single(&env, &a)
        },
        OracleConfig {
            twap_window_secs: None,
            ..twap(5, 600)
        },
        OracleConfig {
            twap_records: None,
            ..twap(5, 600)
        },
        twap(1, 600),
        twap(13, 600),
        twap(2, 0),
        // Two records of at most an hour each can never cover half of this.
        twap(2, 4 * MAX_AGE + 1),
    ] {
        assert_eq!(
            try_initialize(&deploy(&env), &config),
            Err(Error::InvalidOracleConfig),
            "{config:?}"
        );
    }
    for config in [
        second(|c| c.max_divergence_bps = Some(1)),
        second(|c| c.max_divergence_bps = Some(10_000)),
        second(|c| c.secondary_price_asset = c.price_asset.clone()),
        second(|c| c.secondary_stellar_asset = Some(c.oracle_contract.clone())),
        twap(2, 1),
        twap(12, 600),
        twap(2, 4 * MAX_AGE),
    ] {
        assert_eq!(try_initialize(&deploy(&env), &config), Ok(()), "{config:?}");
    }
}

/// A recorded rate survives a replacement only if it would be computed the
/// same way: adding a second source changes its scale, a TWAP its meaning. A
/// collar (#421) only bounds the conversion, so it leaves the rate alone.
#[test]
fn replacing_the_second_source_or_twap_discards_the_delivery_rate() {
    for change in ["none", "collar", "secondary", "twap"] {
        let env = fresh_env();
        let (a, b) = (Feed::new(&env), Feed::new(&env));
        a.publish(&[(PRICE, 0)]);
        let mut config = single(&env, &a.id);
        let w = escrow(&env, &config);
        w.drive_to_delivered();
        match change {
            "collar" => config.fx_cap = Some(PRICE / 2),
            "secondary" => config = dual(&env, &a.id, &b.id),
            "twap" => {
                config.twap_records = Some(5);
                config.twap_window_secs = Some(1_000);
            }
            _ => {}
        }
        w.contract.replace_oracle_config(&config);
        assert_eq!(w.contract.get_oracle_config(), Some(config));
        let kept = w.contract.get_commitment().fx_recorded_price;
        let same_rate = matches!(change, "none" | "collar");
        assert_eq!(kept, if same_rate { PRICE } else { 0 }, "{change}");
    }
}

/// With two sources the collar (#421) is at 14 decimals, like the rate it
/// bounds, even when the primary quotes at another scale.
#[test]
fn the_collar_bounds_the_normalised_rate_of_two_sources() {
    for (floor, cap, expected) in [
        (None, None, 1_750_000),
        (None, Some(PRICE / 2), 875_000),
        (Some(PRICE * 2), None, 3_500_000),
    ] {
        let env = fresh_env();
        let (a, b) = (Feed::new(&env), Feed::new(&env));
        a.client.set_decimals(&7);
        a.publish(&[(PRICE / 10_000_000, 0)]);
        b.publish(&[(PRICE, 0)]);
        let w = escrow(
            &env,
            &OracleConfig {
                fx_floor: floor,
                fx_cap: cap,
                ..dual(&env, &a.id, &b.id)
            },
        );
        w.drive_to_delivered();
        w.contract.resolve_fx_shortfall();
        assert_eq!(w.contract.get_commitment().fx_adjusted_total, expected);
    }
}

/// Maps encoded before this change lack these keys and must keep decoding.
#[test]
fn a_config_without_the_new_keys_decodes_as_single_source_last_price() {
    let env = fresh_env();
    let config = single(&env, &Address::generate(&env));
    let val: Val = config.clone().into_val(&env);
    let mut map = Map::<Symbol, Val>::try_from_val(&env, &val).unwrap();
    for key in [
        "secondary_oracle",
        "secondary_price_asset",
        "secondary_stellar_asset",
        "max_divergence_bps",
        "twap_records",
        "twap_window_secs",
    ] {
        assert!(map.remove(Symbol::new(&env, key)).is_some(), "{key}");
    }
    assert_eq!(
        OracleConfig::try_from_val(&env, &map.to_val()).unwrap(),
        config
    );
}
