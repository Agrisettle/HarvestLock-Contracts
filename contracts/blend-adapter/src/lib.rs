//! Blend V2 lending-pool adapter for HarvestLock's yield-bearing escrow (#438).
//!
//! The escrow only knows a three-call pool interface — `supply`, `withdraw`,
//! `balance` (`docs/yield-and-receivables.md` §2). This contract implements it
//! on one reserve of one Blend V2 pool, so Blend's ABI never reaches an escrow
//! WASM that cannot be upgraded.
//!
//! - The adapter holds the Blend position and tracks each depositor's share in
//!   bTokens, so one adapter can serve many escrows. A bToken is worth
//!   `b_rate / 10^12` of the underlying and `b_rate` grows with interest.
//! - It supplies with Blend's plain `Supply` request, never `SupplyCollateral`,
//!   and never borrows: the position cannot be liquidated.
//! - It has no admin, no fee and no upgrade path. Only the depositor can move
//!   its own position.
//!
//! Differences between a real pool and the test mock are recorded in
//! `docs/blend-testnet-integration.md`.

#![no_std]
#![warn(missing_docs)]

use soroban_sdk::auth::{ContractContext, InvokerContractAuthEntry, SubContractInvocation};
use soroban_sdk::{
    contract, contractclient, contracterror, contractimpl, contracttype, token, vec, Address, Env,
    IntoVal, Map, Symbol, Vec,
};

/// Fixed-point scale of Blend V2's `b_rate` and `d_rate`.
pub const RATE_SCALE: i128 = 1_000_000_000_000;

/// Blend's `RequestType::Supply`: supply without using it as collateral.
pub const REQUEST_SUPPLY: u32 = 0;
/// Blend's `RequestType::Withdraw`: the inverse of `REQUEST_SUPPLY`.
pub const REQUEST_WITHDRAW: u32 = 1;

// About 30 and 120 days at 5 s per ledger: a position must outlive a season.
const TTL_THRESHOLD: u32 = 518_400;
const TTL_EXTEND_TO: u32 = 2_073_600;

/// The parts of the Blend V2 pool ABI the adapter uses. Struct fields must
/// match the deployed pool exactly, names included.
pub mod blend {
    use super::{contractclient, contracttype, Address, Env, Map, Vec};

    /// One action inside a `submit` call.
    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Request {
        /// The reserve's underlying asset.
        pub address: Address,
        /// Amount in the underlying asset's units.
        pub amount: i128,
        /// Blend's `RequestType`.
        pub request_type: u32,
    }

    /// A user's positions, in bTokens/dTokens keyed by reserve index.
    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Positions {
        /// bTokens posted as collateral.
        pub collateral: Map<u32, i128>,
        /// dTokens owed.
        pub liabilities: Map<u32, i128>,
        /// bTokens supplied without being collateral.
        pub supply: Map<u32, i128>,
    }

    /// Static reserve parameters.
    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    #[allow(missing_docs)]
    pub struct ReserveConfig {
        pub c_factor: u32,
        pub decimals: u32,
        pub enabled: bool,
        pub index: u32,
        pub l_factor: u32,
        pub max_util: u32,
        pub r_base: u32,
        pub r_one: u32,
        pub r_three: u32,
        pub r_two: u32,
        pub reactivity: u32,
        pub supply_cap: i128,
        pub util: u32,
    }

    /// Reserve state, with interest accrued up to the current ledger.
    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    #[allow(missing_docs)]
    pub struct ReserveData {
        pub b_rate: i128,
        pub b_supply: i128,
        pub backstop_credit: i128,
        pub d_rate: i128,
        pub d_supply: i128,
        pub ir_mod: i128,
        pub last_time: u64,
    }

    /// One asset's reserve.
    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    #[allow(missing_docs)]
    pub struct Reserve {
        pub asset: Address,
        pub config: ReserveConfig,
        pub data: ReserveData,
        pub scalar: i128,
    }

    /// Client for the pool functions the adapter calls.
    #[contractclient(name = "BlendPoolClient")]
    #[allow(dead_code)]
    pub trait BlendPool {
        /// The reserve for `asset`.
        fn get_reserve(env: Env, asset: Address) -> Reserve;
        /// `address`'s positions.
        fn get_positions(env: Env, address: Address) -> Positions;
        /// Executes `requests` against `from`'s positions, pulling tokens from
        /// `spender` and paying tokens to `to`.
        fn submit(
            env: Env,
            from: Address,
            spender: Address,
            to: Address,
            requests: Vec<Request>,
        ) -> Positions;
    }
}

use blend::{BlendPoolClient, Request, Reserve};

/// Errors returned by the adapter. Discriminants are stable.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// `amount` was zero or negative.
    InvalidAmount = 1,
    /// The amount is too small to mint one bToken; supplying would donate it.
    AmountTooSmall = 2,
}

#[contracttype]
enum DataKey {
    /// The Blend V2 pool.
    Pool,
    /// The reserve's underlying asset.
    Asset,
    /// A depositor's bTokens.
    Shares(Address),
}

/// The adapter contract.
#[contract]
pub struct BlendAdapter;

#[contractimpl]
impl BlendAdapter {
    /// Binds the adapter to one `asset` reserve of the Blend V2 `pool`, for
    /// good. Fails if the pool has no such reserve.
    pub fn __constructor(env: Env, pool: Address, asset: Address) {
        BlendPoolClient::new(&env, &pool).get_reserve(&asset);
        let store = env.storage().instance();
        store.set(&DataKey::Pool, &pool);
        store.set(&DataKey::Asset, &asset);
    }

    /// Pulls `amount` of the asset from `from` and supplies it to Blend.
    ///
    /// **Auth**: `from`, covering `token.transfer(from, adapter, amount)`.
    /// Traps if Blend refuses the supply (frozen pool, supply cap).
    pub fn supply(env: Env, from: Address, amount: i128) -> Result<(), Error> {
        from.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        let (pool, asset) = Self::bump(&env);
        let me = env.current_contract_address();
        let index = Self::reserve(&env, &pool, &asset).config.index;
        token::Client::new(&env, &asset).transfer(&from, &me, &amount);

        let held = Self::position(&env, &pool, index);
        env.authorize_as_current_contract(vec![
            &env,
            InvokerContractAuthEntry::Contract(SubContractInvocation {
                context: ContractContext {
                    contract: asset.clone(),
                    fn_name: Symbol::new(&env, "transfer"),
                    args: (me.clone(), pool.clone(), amount).into_val(&env),
                },
                sub_invocations: Vec::new(&env),
            }),
        ]);
        let now_held = Self::submit(&env, &pool, &asset, &me, amount, REQUEST_SUPPLY, index);
        let minted = now_held - held;
        if minted <= 0 {
            return Err(Error::AmountTooSmall);
        }
        Self::set_shares(&env, &from, Self::shares(&env, &from) + minted);
        Ok(())
    }

    /// Sends up to `amount` of `from`'s position to `to`: less if the position
    /// or the pool's free liquidity is smaller, nothing if either is zero.
    ///
    /// **Auth**: `from`.
    pub fn withdraw(env: Env, from: Address, to: Address, amount: i128) -> Result<(), Error> {
        from.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        let (pool, asset) = Self::bump(&env);
        let reserve = Self::reserve(&env, &pool, &asset);
        let shares = Self::shares(&env, &from);
        let send = amount
            .min(Self::value(&reserve, shares))
            .min(Self::free_liquidity(&reserve));
        if send <= 0 {
            return Ok(());
        }
        let index = reserve.config.index;
        let held = Self::position(&env, &pool, index);
        let now_held = Self::submit(&env, &pool, &asset, &to, send, REQUEST_WITHDRAW, index);
        Self::set_shares(&env, &from, shares - (held - now_held));
        Ok(())
    }

    /// The current underlying value of `id`'s position, interest included.
    pub fn balance(env: Env, id: Address) -> i128 {
        let (pool, asset) = Self::bump(&env);
        let shares = Self::shares(&env, &id);
        if shares == 0 {
            return 0;
        }
        Self::value(&Self::reserve(&env, &pool, &asset), shares)
    }

    /// `id`'s position in bTokens.
    pub fn shares_of(env: Env, id: Address) -> i128 {
        Self::shares(&env, &id)
    }

    /// The Blend pool and asset this adapter is bound to.
    pub fn target(env: Env) -> (Address, Address) {
        Self::bump(&env)
    }
}

impl BlendAdapter {
    fn bump(env: &Env) -> (Address, Address) {
        let store = env.storage().instance();
        store.extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
        // Both are written by the constructor, so they are always present.
        (
            store.get(&DataKey::Pool).unwrap(),
            store.get(&DataKey::Asset).unwrap(),
        )
    }

    fn reserve(env: &Env, pool: &Address, asset: &Address) -> Reserve {
        BlendPoolClient::new(env, pool).get_reserve(asset)
    }

    /// The adapter's own bToken balance in Blend, all depositors together.
    fn position(env: &Env, pool: &Address, index: u32) -> i128 {
        BlendPoolClient::new(env, pool)
            .get_positions(&env.current_contract_address())
            .supply
            .get(index)
            .unwrap_or(0)
    }

    /// Sends one request to Blend for the adapter's own position and returns
    /// the adapter's bToken balance afterwards.
    fn submit(
        env: &Env,
        pool: &Address,
        asset: &Address,
        to: &Address,
        amount: i128,
        request_type: u32,
        index: u32,
    ) -> i128 {
        let me = env.current_contract_address();
        BlendPoolClient::new(env, pool)
            .submit(
                &me,
                &me,
                to,
                &vec![
                    env,
                    Request {
                        address: asset.clone(),
                        amount,
                        request_type,
                    },
                ],
            )
            .supply
            .get(index)
            .unwrap_or(0)
    }

    /// Underlying value of `shares`, rounded down like Blend does.
    fn value(reserve: &Reserve, shares: i128) -> i128 {
        shares * reserve.data.b_rate / RATE_SCALE
    }

    /// What can leave the reserve now. Blend refuses a withdrawal that takes
    /// utilisation (7 decimals, rounded up) to 100 %, and the refusal would
    /// return nothing at all, so the adapter asks for less instead.
    fn free_liquidity(reserve: &Reserve) -> i128 {
        let data = &reserve.data;
        let supplied = Self::value(reserve, data.b_supply);
        if data.d_supply == 0 {
            return supplied;
        }
        let owed = data.d_supply * data.d_rate / RATE_SCALE + 1;
        // Burned bTokens round up, costing at most one bToken's value.
        let rounding = data.b_rate / RATE_SCALE + 2;
        (supplied - owed - owed / 9_999_999 - 1 - rounding).max(0)
    }

    fn shares(env: &Env, id: &Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::Shares(id.clone()))
            .unwrap_or(0)
    }

    fn set_shares(env: &Env, id: &Address, shares: i128) {
        let key = DataKey::Shares(id.clone());
        let store = env.storage().persistent();
        if shares == 0 {
            store.remove(&key);
        } else {
            store.set(&key, &shares);
            store.extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND_TO);
        }
    }
}
