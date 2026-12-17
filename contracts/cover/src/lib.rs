//! HarvestLock parametric cover — a pre-funded pool for one escrow that pays
//! out when a regional index (rainfall, for example) ends the season at or
//! below an agreed threshold (#435).
//!
//! Parametric means the payout depends on the index alone. Nobody assesses
//! the farm, so a claim needs no judgement and no signature, and the cover
//! can pay when the farm did fine or stay silent when it failed. That basis
//! risk, the payout destinations and every limit are in
//! `docs/parametric-cover.md`.
//!
//! ## Life of a cover
//!
//! 1. Deployed with immutable [`CoverTerms`]; `Unfunded`.
//! 2. [`CoverContract::fund`] — the provider deposits the full coverage, so a
//!    payout never depends on anyone's solvency; `Funded`.
//! 3. The escrow's buyer and cooperative attach it with the escrow's
//!    `set_cover`, and `lock` calls [`CoverContract::activate`], which takes
//!    the premium from the buyer; `Active`. `lock` fails if this fails.
//! 4. [`CoverContract::claim_cover`] — anyone, after the season ends, once
//!    the oracle reports a breach; `Paid`.
//! 5. [`CoverContract::withdraw`] — the provider takes what is left;
//!    `Closed`.
//!
//! The pool is its own contract on purpose. Every terminal path of the escrow
//! pays out its *whole* token balance, so cover money held there would be
//! swept to whichever party that path favours.

#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    panic_with_error, token, Address, Env, Map, Symbol, TryFromVal, Val, Vec,
};

/// Largest accepted `coverage` and `premium`, so that a basis-point multiply
/// and their sum cannot overflow.
pub const MAX_AMOUNT: i128 = i128::MAX / 10_000;

/// Most steps a payout schedule may have. Bounds the work of a claim.
pub const MAX_PAYOUT_STEPS: u32 = 10;

const BPS: u32 = 10_000;

/// One step of the payout schedule.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PayoutStep {
    /// The step applies when the final index is at or below this value.
    pub index_at_or_below: i128,
    /// Share of `coverage` it pays, in basis points. 1-10_000.
    pub payout_bps: u32,
}

/// Everything the provider, buyer and cooperative agree to. Fixed at deploy.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverTerms {
    /// The escrow this cover belongs to, and the only caller of `activate`.
    pub escrow: Address,
    /// Funds the coverage, earns the premium, and gets back what is not paid.
    pub provider: Address,
    /// Token of the coverage, premium and payout.
    pub token: Address,
    /// The most this cover can pay.
    pub coverage: i128,
    /// Paid by the buyer when the escrow locks. Not refunded. May be 0, for a
    /// donor-funded cover.
    pub premium: i128,
    /// Contract answering [`IndexOracle::index`].
    pub index_oracle: Address,
    /// The region the index is for.
    pub region: Symbol,
    /// The season the index is for.
    pub season: u32,
    /// Ledger time at which the season is over. Readings taken earlier are
    /// not final and never pay.
    pub season_end: u64,
    /// Oldest reading a claim accepts, in seconds.
    pub max_index_age_secs: u64,
    /// Last second a claim is accepted. After it the provider can withdraw.
    pub claim_deadline: u64,
    /// Mildest step first: strictly falling index, strictly rising payout.
    /// The first step's index is the breach threshold.
    pub payout_schedule: Vec<PayoutStep>,
    /// Share of a payout that goes to the buyer, in basis points. The
    /// cooperative gets the rest.
    pub buyer_share_bps: u32,
}

/// An index value as the oracle reports it.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexReading {
    /// In the unit the payout schedule uses, for example millimetres of
    /// cumulative rainfall.
    pub value: i128,
    /// Ledger time the value was measured at.
    pub timestamp: u64,
}

/// What an index oracle must implement.
#[contractclient(name = "IndexOracleClient")]
pub trait IndexOracle {
    /// The latest reading for `region` and `season`, or `None`.
    fn index(env: Env, region: Symbol, season: u32) -> Option<IndexReading>;
}

/// The escrow entry point a claim reads. Decoded as a plain map so this
/// contract depends on three `Commitment` fields, not its whole layout. The
/// escrow crate is not linked — see the note in `contracts/factory`.
#[allow(dead_code)]
#[contractclient(name = "EscrowClient")]
trait Escrow {
    fn get_commitment(env: Env) -> Map<Symbol, Val>;
}

/// Where a cover is in its life. See the module docs.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverState {
    /// Deployed; no money held.
    Unfunded,
    /// Holds the coverage; not yet in force.
    Funded,
    /// In force.
    Active,
    /// Paid a claim; the rest waits for the provider.
    Paid,
    /// The provider has withdrawn.
    Closed,
}

#[contracttype]
enum DataKey {
    Terms,
    State,
}

/// Why a call was refused.
#[contracterror]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Error {
    /// The terms are out of range or could not pay as written.
    InvalidTerms = 1,
    /// The cover's state does not allow this call.
    InvalidState = 2,
    /// The season has ended, so the index may already be known.
    SeasonOver = 3,
    /// The season has not ended, or the reading predates its end.
    SeasonNotOver = 4,
    /// The oracle failed, has no reading, or dated it in the future.
    IndexUnavailable = 5,
    /// The reading is older than `max_index_age_secs`.
    StaleIndex = 6,
    /// The index is above the threshold.
    NoBreach = 7,
    /// `claim_deadline` has passed.
    ClaimWindowPassed = 8,
    /// The escrow was cancelled, which ends the cover.
    DealCancelled = 9,
    /// The provider cannot withdraw while a claim is still possible.
    CoverStillActive = 10,
}

/// The cover came into force.
#[contractevent]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverActivated {
    /// The insured escrow.
    #[topic]
    pub escrow: Address,
    /// The most the cover can pay.
    pub coverage: i128,
    /// What the buyer paid.
    pub premium: i128,
}

/// A claim paid out.
#[contractevent]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverPaid {
    /// The insured escrow.
    #[topic]
    pub escrow: Address,
    /// The index that triggered the payout.
    pub index: i128,
    /// Paid to the escrow's buyer of record.
    pub to_buyer: i128,
    /// Paid to the cooperative.
    pub to_cooperative: i128,
}

/// The cover contract.
#[contract]
pub struct CoverContract;

#[contractimpl]
impl CoverContract {
    /// Fixes the terms. Refuses (`InvalidTerms`) any that could not pay as
    /// written.
    ///
    /// No auth required — deploying moves nothing. Each party consents
    /// later: the provider in `fund`, the buyer and cooperative in the
    /// escrow's `set_cover`.
    pub fn __constructor(env: Env, terms: CoverTerms) {
        if !Self::terms_are_valid(&terms) {
            panic_with_error!(&env, Error::InvalidTerms);
        }
        env.storage().instance().set(&DataKey::Terms, &terms);
        Self::set_state(&env, CoverState::Unfunded);
    }

    /// The provider deposits the whole `coverage`.
    ///
    /// **Auth**: provider.
    pub fn fund(env: Env) -> Result<(), Error> {
        let terms = Self::terms(env.clone());
        Self::require_state(&env, CoverState::Unfunded)?;
        terms.provider.require_auth();
        Self::set_state(&env, CoverState::Funded);
        token::Client::new(&env, &terms.token).transfer(
            &terms.provider,
            env.current_contract_address(),
            &terms.coverage,
        );
        Ok(())
    }

    /// Puts the cover in force and takes the premium from `buyer`. Called by
    /// the escrow inside `lock`, so the buyer's signature on `lock` includes
    /// the premium transfer.
    ///
    /// **Auth**: the escrow contract.
    pub fn activate(env: Env, buyer: Address) -> Result<(), Error> {
        let terms = Self::terms(env.clone());
        terms.escrow.require_auth();
        Self::require_state(&env, CoverState::Funded)?;
        if env.ledger().timestamp() >= terms.season_end {
            return Err(Error::SeasonOver);
        }
        Self::set_state(&env, CoverState::Active);
        if terms.premium > 0 {
            token::Client::new(&env, &terms.token).transfer(
                &buyer,
                env.current_contract_address(),
                &terms.premium,
            );
        }
        CoverActivated {
            escrow: terms.escrow,
            coverage: terms.coverage,
            premium: terms.premium,
        }
        .publish(&env);
        Ok(())
    }

    /// Pays the claim if the index breached the threshold. Pays once.
    ///
    /// Permissionless — no auth required. The caller supplies nothing: the
    /// oracle decides whether it pays, the terms decide how much, and the
    /// escrow decides to whom.
    ///
    /// The buyer's share goes to the escrow's *current* buyer, so a transfer
    /// of the position carries the cover with it. It pays whatever the
    /// escrow's status, except `Cancelled`.
    pub fn claim_cover(env: Env) -> Result<(), Error> {
        let terms = Self::terms(env.clone());
        Self::require_state(&env, CoverState::Active)?;
        let now = env.ledger().timestamp();
        if now > terms.claim_deadline {
            return Err(Error::ClaimWindowPassed);
        }
        let deal = EscrowClient::new(&env, &terms.escrow).get_commitment();
        if Self::is_cancelled(&env, &deal) {
            return Err(Error::DealCancelled);
        }

        let index = Self::final_index(&env, &terms, now)?;
        // Steps run from mildest to most severe, so the last match applies.
        let payout_bps = terms
            .payout_schedule
            .iter()
            .filter(|step| index <= step.index_at_or_below)
            .last()
            .ok_or(Error::NoBreach)?
            .payout_bps;
        let payout = terms.coverage * i128::from(payout_bps) / i128::from(BPS);
        let to_buyer = payout * i128::from(terms.buyer_share_bps) / i128::from(BPS);
        let to_cooperative = payout - to_buyer;

        Self::set_state(&env, CoverState::Paid);
        let token = token::Client::new(&env, &terms.token);
        for (field, amount) in [("buyer", to_buyer), ("cooperative", to_cooperative)] {
            if amount > 0 {
                let to = deal.get(Symbol::new(&env, field)).unwrap();
                let to = Address::try_from_val(&env, &to).unwrap();
                token.transfer(&env.current_contract_address(), &to, &amount);
            }
        }
        CoverPaid {
            escrow: terms.escrow,
            index,
            to_buyer,
            to_cooperative,
        }
        .publish(&env);
        Ok(())
    }

    /// Returns everything left in the pool to the provider: before the cover
    /// is in force, after a claim, after `claim_deadline`, or once the escrow
    /// is cancelled. Not part of `claim_cover`, so a provider that cannot
    /// receive tokens cannot block a claim.
    ///
    /// **Auth**: provider.
    pub fn withdraw(env: Env) -> Result<(), Error> {
        let terms = Self::terms(env.clone());
        match Self::state(env.clone()) {
            CoverState::Unfunded | CoverState::Closed => return Err(Error::InvalidState),
            CoverState::Funded | CoverState::Paid => {}
            CoverState::Active => {
                let deal = EscrowClient::new(&env, &terms.escrow).get_commitment();
                if env.ledger().timestamp() <= terms.claim_deadline
                    && !Self::is_cancelled(&env, &deal)
                {
                    return Err(Error::CoverStillActive);
                }
            }
        }
        terms.provider.require_auth();
        Self::set_state(&env, CoverState::Closed);
        let token = token::Client::new(&env, &terms.token);
        let this = env.current_contract_address();
        let balance = token.balance(&this);
        if balance > 0 {
            token.transfer(&this, &terms.provider, &balance);
        }
        Ok(())
    }

    /// No auth required — the agreed terms.
    pub fn terms(env: Env) -> CoverTerms {
        let max_ttl = env.storage().max_ttl();
        env.storage().instance().extend_ttl(max_ttl / 2, max_ttl);
        env.storage().instance().get(&DataKey::Terms).unwrap()
    }

    /// No auth required — where the cover is in its life.
    pub fn state(env: Env) -> CoverState {
        env.storage().instance().get(&DataKey::State).unwrap()
    }

    fn set_state(env: &Env, state: CoverState) {
        env.storage().instance().set(&DataKey::State, &state);
    }

    fn require_state(env: &Env, state: CoverState) -> Result<(), Error> {
        if Self::state(env.clone()) == state {
            Ok(())
        } else {
            Err(Error::InvalidState)
        }
    }

    /// The season's final index, or why there is none to act on.
    fn final_index(env: &Env, terms: &CoverTerms, now: u64) -> Result<i128, Error> {
        let oracle = IndexOracleClient::new(env, &terms.index_oracle);
        let reading = match oracle.try_index(&terms.region, &terms.season) {
            Ok(Ok(Some(reading))) if reading.timestamp <= now => reading,
            _ => return Err(Error::IndexUnavailable),
        };
        // A season total only falls short once the season is over: every
        // cumulative index is under its threshold in the first week.
        if reading.timestamp < terms.season_end {
            return Err(Error::SeasonNotOver);
        }
        if now - reading.timestamp > terms.max_index_age_secs {
            return Err(Error::StaleIndex);
        }
        Ok(reading.value)
    }

    /// Whether the escrow's status is `Cancelled`. A unit variant is encoded
    /// as a one-element vector holding its name.
    fn is_cancelled(env: &Env, deal: &Map<Symbol, Val>) -> bool {
        let status = deal.get(Symbol::new(env, "status")).unwrap();
        let status = Vec::<Symbol>::try_from_val(env, &status).unwrap();
        status.first() == Some(Symbol::new(env, "Cancelled"))
    }

    fn terms_are_valid(terms: &CoverTerms) -> bool {
        let steps = &terms.payout_schedule;
        let rising = steps
            .iter()
            .zip(steps.iter().skip(1))
            .all(|(milder, worse)| {
                worse.index_at_or_below < milder.index_at_or_below
                    && worse.payout_bps > milder.payout_bps
            });
        (1..=MAX_AMOUNT).contains(&terms.coverage)
            && (0..=MAX_AMOUNT).contains(&terms.premium)
            && terms.buyer_share_bps <= BPS
            && terms.max_index_age_secs > 0
            && terms.claim_deadline > terms.season_end
            && (1..=MAX_PAYOUT_STEPS).contains(&steps.len())
            && steps.iter().all(|s| (1..=BPS).contains(&s.payout_bps))
            && rising
    }
}
