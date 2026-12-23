//! Golden fixtures shared with `packages/projection` (#487).
//!
//! Each scenario drives a real contract through part of its lifecycle,
//! records every event it publishes (decoded to plain JSON: symbols as
//! strings, enum variants as their name, `u64`/`i128` as decimal strings,
//! addresses as `G…`/`C…`) and the event-derivable part of
//! `get_commitment_view()` after the last call. The TypeScript projection
//! folds the events and must reproduce that part exactly.
//!
//! The fixtures are committed. This test regenerates them in memory and fails
//! if they differ from the files, so the Rust side and the TypeScript side can
//! never drift apart. To accept an intended change:
//!
//! ```text
//! BLESS_PROJECTION_FIXTURES=1 cargo test -p harvestlock-escrow --test projection_fixtures
//! ```

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::mock_oracle::{MockOracle, MockOracleClient};
use common::{test_meta, world, World};
use harvestlock_escrow::{CommitmentTerms, EscrowContract, EscrowContractClient, OracleConfig};
use serde_json::{json, Map, Value};
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::xdr::{ContractEvent, ContractEventBody, ScVal};
use soroban_sdk::{token, Address, Env, Symbol, TryFromVal, Val, Vec as SdkVec};
use std::fmt::Write as _;

const DIR: &str = "../../packages/projection/fixtures";

fn address(env: &Env, a: &soroban_sdk::xdr::ScAddress) -> String {
    let val = Val::try_from_val(env, &ScVal::Address(a.clone())).expect("address val");
    Address::try_from_val(env, &val)
        .expect("address")
        .to_string()
        .to_string()
}

fn to_json(env: &Env, v: &ScVal) -> Value {
    match v {
        ScVal::Void => Value::Null,
        ScVal::Bool(b) => json!(b),
        ScVal::U32(n) => json!(n),
        ScVal::I32(n) => json!(n),
        ScVal::U64(n) => json!(n.to_string()),
        ScVal::I64(n) => json!(n.to_string()),
        ScVal::U128(p) => json!((((p.hi as u128) << 64) | p.lo as u128).to_string()),
        ScVal::I128(p) => json!((((p.hi as i128) << 64) | p.lo as i128).to_string()),
        ScVal::Symbol(s) => json!(String::from_utf8_lossy(s.as_ref()).to_string()),
        ScVal::Address(a) => json!(address(env, a)),
        ScVal::Bytes(b) => {
            let mut hex = String::new();
            for byte in b.as_slice() {
                write!(hex, "{byte:02x}").unwrap();
            }
            json!(hex)
        }
        // A fieldless `contracttype` enum is a one-element vec holding the name.
        ScVal::Vec(Some(items)) if items.len() == 1 && matches!(items[0], ScVal::Symbol(_)) => {
            to_json(env, &items[0])
        }
        ScVal::Vec(Some(items)) => Value::Array(items.iter().map(|i| to_json(env, i)).collect()),
        ScVal::Vec(None) => Value::Array(vec![]),
        ScVal::Map(Some(map)) => {
            let mut out = Map::new();
            for e in map.iter() {
                let ScVal::Symbol(k) = &e.key else {
                    panic!("non-symbol map key in an event")
                };
                out.insert(
                    String::from_utf8_lossy(k.as_ref()).to_string(),
                    to_json(env, &e.val),
                );
            }
            Value::Object(out)
        }
        other => panic!("unsupported ScVal in an event: {other:?}"),
    }
}

struct Recorder {
    events: Vec<Value>,
}

impl Recorder {
    fn new() -> Self {
        Self { events: vec![] }
    }

    /// Append the events the last invocation published.
    fn collect(&mut self, w: &World) {
        let all = w.env.events().all().filter_by_contract(&w.contract.address);
        for e in all.events() {
            self.events.push(decode(&w.env, e));
        }
    }
}

fn decode(env: &Env, e: &ContractEvent) -> Value {
    let ContractEventBody::V0(body) = &e.body;
    let topics: Vec<Value> = body.topics.iter().map(|t| to_json(env, t)).collect();
    let name = topics[0].clone();
    json!({ "name": name, "topics": topics[1..].to_vec(), "data": to_json(env, &body.data) })
}

/// The event-derivable part of `get_commitment_view()`, in the view's own shape.
fn expected(w: &World) -> Value {
    let v = w.contract.get_commitment_view();
    json!({
        "schema_version": v.schema_version,
        "status": format!("{:?}", v.status),
        "parties": { "buyer": v.parties.buyer.to_string().to_string() },
        "tranches": {
            "advance1": { "claimed": v.tranches.advance1.claimed, "expired": v.tranches.advance1.expired },
            "advance2": { "claimed": v.tranches.advance2.claimed, "expired": v.tranches.advance2.expired },
        },
        "funding": { "remainder_funded": v.funding.remainder_funded },
        "delivery": {
            "delivered_quantity": v.delivery.delivered_quantity,
            "grade_index": v.delivery.grade_index,
            "settlement_bps": v.delivery.settlement_bps,
        },
        "fx": {
            "resolved": v.fx.resolved,
            "adjusted_total": v.fx.adjusted_total.to_string(),
            "shortfall_amount": v.fx.shortfall_amount.to_string(),
            "shortfall_funded": v.fx.shortfall_funded,
            "shortfall_deadline": v.fx.shortfall_deadline.to_string(),
        },
    })
}

fn scenario(name: &str, drive: impl FnOnce(&World, &mut Recorder)) -> (String, String) {
    scenario_in(name, world(3_000, 2_000), drive)
}

/// ₦1,000,000 at the 7-decimal convention, quoted by the mock oracle at 14.
const DENOMINATED: i128 = 10_000_000_000_000;

/// An oracle-configured commitment for 1,000 USDC (as in `fx_collar.rs`),
/// returned with the oracle that prices it.
fn fx_world() -> (World, MockOracleClient<'static>) {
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
            grade_price_bps: SdkVec::from_array(&env, common::GRADE_PRICE_BPS),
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
            fx_floor: None,
            fx_cap: None,
            secondary_oracle: None,
            secondary_price_asset: None,
            secondary_stellar_asset: None,
            max_divergence_bps: None,
            twap_records: None,
            twap_window_secs: None,
        }),
        &None,
    );
    let w = World {
        env: env.clone(),
        contract,
        token,
        token_admin: mint,
        buyer,
        cooperative,
        warehouse,
        total_amount,
        issuer: None,
    };
    (w, oracle)
}

fn scenario_in(
    name: &str,
    w: World,
    drive: impl FnOnce(&World, &mut Recorder),
) -> (String, String) {
    let genesis = json!({ "buyer": w.buyer.to_string().to_string() });
    let mut rec = Recorder::new();
    drive(&w, &mut rec);
    let doc = json!({
        "name": name,
        "genesis": genesis,
        "events": rec.events,
        "expected": expected(&w),
    });
    (
        format!("{name}.json"),
        serde_json::to_string_pretty(&doc).unwrap() + "\n",
    )
}

fn scenarios() -> Vec<(String, String)> {
    macro_rules! step {
        ($w:expr, $r:expr, $call:expr) => {{
            $call;
            $r.collect($w);
        }};
    }
    vec![
        scenario("draft", |_w, _r| {}),
        scenario("locked", |w, r| step!(w, r, w.contract.lock())),
        scenario("advance1_claimed", |w, r| {
            step!(w, r, w.contract.lock());
            step!(w, r, w.contract.release_advance_1());
            step!(w, r, w.contract.claim_advance_1());
        }),
        scenario("tranche1_expired", |w, r| {
            step!(w, r, w.contract.lock());
            step!(w, r, w.contract.release_advance_1());
            let d = w.contract.get_commitment().advance1_deadline;
            w.set_time(d + 1);
            step!(w, r, w.contract.reclaim_advance_1());
        }),
        scenario("both_tranches_expired", |w, r| {
            step!(w, r, w.contract.lock());
            step!(w, r, w.contract.release_advance_1());
            let d1 = w.contract.get_commitment().advance1_deadline;
            w.set_time(d1 + 1);
            step!(w, r, w.contract.reclaim_advance_1());
            step!(w, r, w.contract.mark_checkpoint());
            step!(w, r, w.contract.release_advance_2());
            let d2 = w.contract.get_commitment().advance2_deadline;
            w.set_time(d2 + 1);
            step!(w, r, w.contract.reclaim_advance_2());
        }),
        scenario("remainder_funded", |w, r| {
            for_each_step_to_remainder(w, r);
        }),
        scenario("delivered_full", |w, r| {
            for_each_step_to_remainder(w, r);
            step!(
                w,
                r,
                w.contract
                    .confirm_delivery(&common::CONTRACTED_QUANTITY, &0)
            );
        }),
        scenario("delivered_partial", |w, r| {
            for_each_step_to_remainder(w, r);
            step!(
                w,
                r,
                w.contract
                    .confirm_delivery(&(common::CONTRACTED_QUANTITY / 2), &0)
            );
        }),
        scenario("settled", |w, r| {
            for_each_step_to_remainder(w, r);
            step!(
                w,
                r,
                w.contract
                    .confirm_delivery(&common::CONTRACTED_QUANTITY, &0)
            );
            step!(w, r, w.contract.settle());
        }),
        scenario("cancelled", |w, r| {
            step!(w, r, w.contract.lock());
            step!(w, r, w.contract.cancel());
        }),
        // ₦1,000,000 at 0.000667 USD: worth less than the 1,000 USDC total, so
        // nothing is owed and the shortfall counts as funded.
        {
            let (w, oracle) = fx_world();
            oracle.set_price(&66_700_000_000, &w.env.ledger().timestamp());
            scenario_in("fx_resolved_no_shortfall", w, |w, r| {
                for_each_step_to_delivered(w, r);
                step!(w, r, w.contract.resolve_fx_shortfall());
            })
        },
        // At 0.015 USD the naira is worth more than the total: a shortfall,
        // unfunded and then funded.
        {
            let (w, oracle) = fx_world();
            oracle.set_price(&1_500_000_000_000, &w.env.ledger().timestamp());
            scenario_in("fx_shortfall_open", w, |w, r| {
                for_each_step_to_delivered(w, r);
                step!(w, r, w.contract.resolve_fx_shortfall());
            })
        },
        {
            let (w, oracle) = fx_world();
            oracle.set_price(&1_500_000_000_000, &w.env.ledger().timestamp());
            scenario_in("fx_shortfall_funded", w, |w, r| {
                for_each_step_to_delivered(w, r);
                step!(w, r, w.contract.resolve_fx_shortfall());
                step!(w, r, w.contract.fund_fx_shortfall());
            })
        },
        scenario("buyer_reassigned", |w, r| {
            let new_buyer = Address::generate(&w.env);
            step!(w, r, w.contract.reassign_buyer(&new_buyer));
        }),
    ]
}

fn for_each_step_to_delivered(w: &World, r: &mut Recorder) {
    for_each_step_to_remainder(w, r);
    w.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &0);
    r.collect(w);
}

fn for_each_step_to_remainder(w: &World, r: &mut Recorder) {
    macro_rules! step {
        ($call:expr) => {{
            $call;
            r.collect(w);
        }};
    }
    step!(w.contract.lock());
    step!(w.contract.release_advance_1());
    step!(w.contract.claim_advance_1());
    step!(w.contract.mark_checkpoint());
    step!(w.contract.release_advance_2());
    step!(w.contract.claim_advance_2());
    step!(w.contract.ready_for_delivery());
    step!(w.contract.fund_remainder());
}

#[test]
fn the_committed_fixtures_match_what_the_contract_publishes() {
    let bless = std::env::var("BLESS_PROJECTION_FIXTURES").ok().as_deref() == Some("1");
    let mut stale = vec![];
    for (file, text) in scenarios() {
        let path = format!("{DIR}/{file}");
        if bless {
            std::fs::write(&path, &text).unwrap();
        } else if std::fs::read_to_string(&path)
            .map(|t| t.replace("\r\n", "\n"))
            .ok()
            .as_deref()
            != Some(text.as_str())
        {
            stale.push(file);
        }
    }
    assert!(
        stale.is_empty(),
        "projection fixtures are out of date: {stale:?}\nregenerate with: BLESS_PROJECTION_FIXTURES=1 cargo test -p harvestlock-escrow --test projection_fixtures"
    );
}
