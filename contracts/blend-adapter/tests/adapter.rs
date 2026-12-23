//! The adapter against a stand-in for a Blend V2 pool that keeps Blend's real
//! rounding (bTokens minted down, burned up, value down) and its refusal to
//! let utilisation reach 100 %, plus the escrow driven end to end through it.
//! The live-pool counterpart is `scripts/blend-e2e.sh`.

use harvestlock_blend_adapter::blend::{Positions, Request, Reserve, ReserveConfig, ReserveData};
use harvestlock_blend_adapter::{BlendAdapter, BlendAdapterClient, Error, RATE_SCALE};
use harvestlock_escrow::testutils::{world_in_with_terms, Terms, World, CONTRACTED_QUANTITY};
use harvestlock_escrow::{LossBearer, Status, YieldConfig, YieldRecipient};
use soroban_sdk::testutils::{Address as _, EnvTestConfig, MockAuth, MockAuthInvoke};
use soroban_sdk::{contract, contractimpl, contracttype, token, Address, Env, IntoVal, Map, Vec};

const INDEX: u32 = 3;
/// 1.1 underlying per bToken: not a divisor of anything, so rounding shows.
const START_RATE: i128 = 1_100_000_000_000;

#[contracttype]
enum K {
    Asset,
    BRate,
    BSupply,
    Debt,
    Frozen,
    Held(Address),
}

#[contract]
struct FakeBlend;

fn num(e: &Env, k: K) -> i128 {
    e.storage().instance().get(&k).unwrap_or(0)
}

#[contractimpl]
impl FakeBlend {
    pub fn __constructor(e: Env, asset: Address) {
        e.storage().instance().set(&K::Asset, &asset);
        e.storage().instance().set(&K::BRate, &START_RATE);
    }

    pub fn get_reserve(e: Env, asset: Address) -> Reserve {
        let known: Address = e.storage().instance().get(&K::Asset).unwrap();
        assert!(known == asset, "no such reserve");
        Reserve {
            asset,
            config: ReserveConfig {
                c_factor: 0,
                decimals: 7,
                enabled: true,
                index: INDEX,
                l_factor: 0,
                max_util: 9_500_000,
                r_base: 0,
                r_one: 0,
                r_three: 0,
                r_two: 0,
                reactivity: 0,
                supply_cap: i128::MAX,
                util: 0,
            },
            data: ReserveData {
                b_rate: num(&e, K::BRate),
                b_supply: num(&e, K::BSupply),
                backstop_credit: 0,
                d_rate: RATE_SCALE,
                d_supply: num(&e, K::Debt),
                ir_mod: 0,
                last_time: 0,
            },
            scalar: 10_000_000,
        }
    }

    pub fn get_positions(e: Env, address: Address) -> Positions {
        let mut supply = Map::new(&e);
        let held = num(&e, K::Held(address));
        if held > 0 {
            supply.set(INDEX, held);
        }
        Positions {
            collateral: Map::new(&e),
            liabilities: Map::new(&e),
            supply,
        }
    }

    pub fn submit(
        e: Env,
        from: Address,
        spender: Address,
        to: Address,
        requests: Vec<Request>,
    ) -> Positions {
        spender.require_auth();
        if from != spender {
            from.require_auth();
        }
        let frozen: bool = e.storage().instance().get(&K::Frozen).unwrap_or(false);
        let me = e.current_contract_address();
        let rate = num(&e, K::BRate);
        let mut held = num(&e, K::Held(from.clone()));
        let mut total = num(&e, K::BSupply);
        for r in requests.iter() {
            let token = token::Client::new(&e, &r.address);
            match r.request_type {
                0 => {
                    assert!(!frozen, "supply disabled");
                    let minted = r.amount * RATE_SCALE / rate;
                    held += minted;
                    total += minted;
                    token.transfer(&spender, &me, &r.amount);
                }
                1 => {
                    let mut burned = (r.amount * RATE_SCALE + rate - 1) / rate;
                    let mut out = r.amount;
                    if burned > held {
                        burned = held;
                        out = held * rate / RATE_SCALE;
                    }
                    held -= burned;
                    total -= burned;
                    let debt = num(&e, K::Debt);
                    let left = total * rate / RATE_SCALE;
                    let util = if debt == 0 {
                        0
                    } else if debt >= left {
                        10_000_000
                    } else {
                        (debt * 10_000_000 + left - 1) / left
                    };
                    assert!(util < 10_000_000, "InvalidUtilRate");
                    token.transfer(&me, &to, &out);
                }
                _ => panic!("unsupported request"),
            }
        }
        e.storage().instance().set(&K::Held(from.clone()), &held);
        e.storage().instance().set(&K::BSupply, &total);
        Self::get_positions(e, from)
    }

    // ---- test hooks ----

    pub fn set_rate(e: Env, rate: i128) {
        e.storage().instance().set(&K::BRate, &rate);
    }

    /// Lends `amount` out: the tokens leave and utilisation rises.
    pub fn borrow(e: Env, to: Address, amount: i128) {
        let asset: Address = e.storage().instance().get(&K::Asset).unwrap();
        token::Client::new(&e, &asset).transfer(&e.current_contract_address(), &to, &amount);
        e.storage()
            .instance()
            .set(&K::Debt, &(num(&e, K::Debt) + amount));
    }

    pub fn set_frozen(e: Env, frozen: bool) {
        e.storage().instance().set(&K::Frozen, &frozen);
    }
}

struct S {
    w: World,
    blend: FakeBlendClient<'static>,
    adapter: BlendAdapterClient<'static>,
}

fn setup() -> S {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    let party = || Address::generate(&env);
    let w = world_in_with_terms(&env, party(), party(), party(), Terms::default());
    let blend_id = w.env.register(FakeBlend, (w.token.address.clone(),));
    let adapter_id = w
        .env
        .register(BlendAdapter, (blend_id.clone(), w.token.address.clone()));
    S {
        blend: FakeBlendClient::new(&w.env, &blend_id),
        adapter: BlendAdapterClient::new(&w.env, &adapter_id),
        w,
    }
}

impl S {
    fn user(&self, amount: i128) -> Address {
        let u = Address::generate(&self.w.env);
        self.w.token_admin.mint(&u, &amount);
        u
    }

    /// Raises `b_rate` by `bps` and mints the interest into the pool.
    fn accrue(&self, bps: i128) {
        let r = self.blend.get_reserve(&self.w.token.address).data;
        let rate = r.b_rate * (10_000 + bps) / 10_000;
        let interest = r.b_supply * (rate - r.b_rate) / RATE_SCALE + 1;
        self.w.token_admin.mint(&self.blend.address, &interest);
        self.blend.set_rate(&rate);
    }
}

#[test]
fn supply_and_withdraw_round_trip_with_interest() {
    let s = setup();
    let u = s.user(1_000_000);
    assert_eq!(s.adapter.balance(&u), 0);
    s.adapter.supply(&u, &1_000_000);
    assert_eq!(s.w.token.balance(&u), 0);
    assert_eq!(s.w.token.balance(&s.adapter.address), 0);
    // Blend rounds bTokens down, so a fresh position is worth a hair less.
    assert_eq!(s.adapter.shares_of(&u), 909_090);
    assert_eq!(s.adapter.balance(&u), 999_999);

    s.accrue(1_000);
    let value = s.adapter.balance(&u);
    assert_eq!(value, 909_090 * 1_210 / 1_000);
    s.adapter.withdraw(&u, &u, &(value * 2));
    assert_eq!(s.w.token.balance(&u), value);
    assert_eq!(s.adapter.balance(&u), 0);
    assert_eq!(s.adapter.shares_of(&u), 0);
    assert_eq!(
        s.adapter.target(),
        (s.blend.address.clone(), s.w.token.address.clone())
    );
}

#[test]
fn depositors_share_the_position_but_not_each_others_money() {
    let s = setup();
    let (a, b) = (s.user(500_000), s.user(700_003));
    s.adapter.supply(&a, &500_000);
    s.accrue(777);
    s.adapter.supply(&b, &700_003);
    let (va, vb) = (s.adapter.balance(&a), s.adapter.balance(&b));
    assert!(va > 538_000 && (700_000..=700_003).contains(&vb));

    // Asking for more than its own position only ever empties its own.
    s.adapter.withdraw(&a, &a, &i128::from(u64::MAX));
    assert_eq!(s.w.token.balance(&a), va);
    assert_eq!(s.adapter.balance(&b), vb);
    s.adapter.withdraw(&b, &b, &vb);
    assert_eq!(s.w.token.balance(&b), vb);
    assert_eq!(s.adapter.shares_of(&b), 0);
}

#[test]
fn withdrawals_stop_at_the_pools_free_liquidity() {
    let s = setup();
    let u = s.user(1_000_000);
    let borrower = Address::generate(&s.w.env);
    s.adapter.supply(&u, &1_000_000);
    s.blend.borrow(&borrower, &600_000);

    s.adapter.withdraw(&u, &u, &900_000);
    let got = s.w.token.balance(&u);
    assert!((399_980..400_000).contains(&got), "got {got}");
    assert!(s.adapter.balance(&u) >= 600_000);

    // Nothing left to lend out: a call that moves nothing, not a trap.
    s.adapter.withdraw(&u, &u, &900_000);
    assert_eq!(s.w.token.balance(&u), got);
}

#[test]
fn bad_amounts_and_dust_are_refused() {
    let s = setup();
    let u = s.user(10);
    for amount in [0, -1] {
        assert_eq!(
            s.adapter.try_supply(&u, &amount),
            Err(Ok(Error::InvalidAmount))
        );
        assert_eq!(
            s.adapter.try_withdraw(&u, &u, &amount),
            Err(Ok(Error::InvalidAmount))
        );
    }
    // 1 unit buys 0.9 of a bToken, i.e. none.
    assert_eq!(s.adapter.try_supply(&u, &1), Err(Ok(Error::AmountTooSmall)));
    assert_eq!(s.w.token.balance(&u), 10, "the refused supply rolled back");
}

#[test]
fn only_the_depositor_can_move_its_position() {
    let s = setup();
    let u = s.user(1_000);
    let thief = Address::generate(&s.w.env);
    s.adapter.supply(&u, &1_000);
    s.w.env.mock_auths(&[MockAuth {
        address: &thief,
        invoke: &MockAuthInvoke {
            contract: &s.adapter.address,
            fn_name: "withdraw",
            args: (&u, &thief, 500_i128).into_val(&s.w.env),
            sub_invokes: &[],
        },
    }]);
    assert!(s.adapter.try_withdraw(&u, &thief, &500).is_err());
    assert!(s.adapter.try_supply(&u, &500).is_err());
    assert_eq!(s.w.token.balance(&thief), 0);
}

#[test]
#[should_panic(expected = "no such reserve")]
fn the_constructor_refuses_an_asset_the_pool_does_not_list() {
    let s = setup();
    let other = Address::generate(&s.w.env);
    s.w.env
        .register(BlendAdapter, (s.blend.address.clone(), other));
}

// ---------------------------------------------------------------------------
// The escrow through the adapter
// ---------------------------------------------------------------------------

fn yielding(s: &S) {
    s.w.contract.configure_yield(&YieldConfig {
        pool: s.adapter.address.clone(),
        max_utilisation_bps: 10_000,
        recipient: YieldRecipient::Buyer,
        loss_bearer: LossBearer::Buyer,
    });
}

fn claim_both_tranches(s: &S) {
    let c = &s.w.contract;
    c.release_advance_1();
    c.claim_advance_1();
    c.mark_checkpoint();
    c.release_advance_2();
    c.claim_advance_2();
}

fn deliver_and_settle(s: &S) {
    let c = &s.w.contract;
    c.ready_for_delivery();
    c.fund_remainder();
    c.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    c.settle();
}

#[test]
fn escrow_lifecycle_earns_yield_for_the_buyer() {
    let s = setup();
    yielding(&s);
    s.w.contract.lock(); // real auth tree: the escrow authorizes one transfer
    assert_eq!(s.w.contract.get_yield_state().principal_supplied, 150_000);
    s.accrue(500);
    claim_both_tranches(&s);
    deliver_and_settle(&s);

    assert_eq!(s.w.status(), Status::Settled);
    assert_eq!(s.w.token.balance(&s.w.cooperative), s.w.total_amount);
    let earned = s.w.token.balance(&s.w.buyer);
    assert!((7_495..=7_500).contains(&earned), "earned {earned}");
    assert_eq!(s.w.token.balance(&s.w.contract.address), 0);
    let ys = s.w.contract.get_yield_state();
    assert_eq!(ys.yield_distributed, earned);
    assert_eq!(ys.loss_realized, 0);
    assert!(ys.pending.is_empty());
}

/// What the plain mock hides: before any interest accrues, Blend's rounding
/// leaves the position a unit short, so the payout is a unit short and the
/// unit is queued. Interest then covers it.
#[test]
fn rounding_dust_is_queued_and_paid_once_interest_accrues() {
    let s = setup();
    yielding(&s);
    s.w.contract.lock();
    claim_both_tranches(&s);
    let pending = s.w.contract.get_yield_state().pending;
    let owed: i128 = pending.iter().map(|p| p.amount).sum();
    assert!((1..=2).contains(&owed), "owed {owed}");
    assert_eq!(s.w.token.balance(&s.w.cooperative), 300_000 - owed);
    deliver_and_settle(&s);
    assert_eq!(s.w.status(), Status::Settled);
    assert_eq!(s.w.token.balance(&s.w.contract.address), 0);
}

#[test]
fn a_blend_pool_that_refuses_supplies_does_not_block_lock() {
    let s = setup();
    yielding(&s);
    s.blend.set_frozen(&true);
    s.w.contract.lock();
    assert_eq!(s.w.status(), Status::Locked);
    assert_eq!(s.w.contract.get_yield_state().principal_supplied, 0);
    claim_both_tranches(&s);
    assert_eq!(s.w.token.balance(&s.w.cooperative), 300_000);
}
