//! The versioned state snapshot a commitment is migrated with (#468).
//!
//! [`CommitmentSnapshot`] is an **import format**, deliberately separate from
//! the live [`Commitment`] struct and from the [`crate::CommitmentView`] read
//! model. [`CommitmentStateV1`] is frozen: a field added to [`Commitment`]
//! must not be added here. Both conversions below destructure every field, so
//! such an addition fails to compile until someone decides whether it needs a
//! new snapshot version or a default for version 1.

use soroban_sdk::{contracttype, Address, Env, Vec};

use crate::{
    AllocationMember, ArbiterConfig, ArbitrationPhase, ArbitrationState, Commitment,
    DisputeEvidence, Error, EscrowContract, OracleConfig, Status, LOCKED_THROUGH_DELIVERED,
    MAX_ALLOCATION_MEMBERS, MAX_DENOMINATED_AMOUNT, MAX_DISPUTE_EVIDENCE, MAX_DISPUTE_FLAGS,
    MAX_GRADE_ENTRIES, MAX_TOTAL_AMOUNT,
};

/// The snapshot format this build writes and accepts.
pub const SNAPSHOT_VERSION: u32 = 1;

/// Version 1 of the migrated commitment state. Field meanings are those of the
/// [`Commitment`] field with the same name.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct CommitmentStateV1 {
    pub buyer: Address,
    pub cooperative: Address,
    pub warehouse_operator: Address,
    pub token: Address,
    pub total_amount: i128,
    pub advance1_bps: u32,
    pub advance2_bps: u32,
    pub claim_window_secs: u64,
    pub remainder_window_secs: u64,
    pub status: Status,
    pub created_at: u64,
    pub delivery_deadline: u64,
    pub advance1_deadline: u64,
    pub advance1_claimed: bool,
    pub advance1_expired: bool,
    pub advance2_deadline: u64,
    pub advance2_claimed: bool,
    pub advance2_expired: bool,
    pub remainder_deadline: u64,
    pub remainder_funded: bool,
    pub contracted_quantity: u32,
    pub grade_price_bps: Vec<u32>,
    pub delivered_quantity: u32,
    pub grade_index: u32,
    pub settlement_bps: u32,
    pub fx_resolved: bool,
    pub fx_adjusted_total: i128,
    pub fx_recorded_price: i128,
    pub fx_recorded_timestamp: u64,
    pub fx_shortfall_amount: i128,
    pub fx_shortfall_funded: bool,
    pub fx_shortfall_deadline: u64,
    pub fx_quote_stale: bool,
    pub dispute_pre_status: Status,
    pub dispute_deadline: u64,
    pub dispute_count: u32,
}

/// The oracle configuration carried by a snapshot. An enum rather than an
/// `Option`, which `contracttype` cannot encode inside a struct here.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotOracle {
    /// A plain deal.
    Absent,
    /// The deal converts through this oracle.
    Configured(OracleConfig),
}

/// The arbitration terms carried by a snapshot.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotArbiter {
    /// `configure_arbitration` never ran.
    Absent,
    /// The terms it fixed.
    Configured(ArbiterConfig),
}

impl From<Option<OracleConfig>> for SnapshotOracle {
    fn from(value: Option<OracleConfig>) -> Self {
        value.map_or(Self::Absent, Self::Configured)
    }
}

impl From<SnapshotOracle> for Option<OracleConfig> {
    fn from(value: SnapshotOracle) -> Self {
        match value {
            SnapshotOracle::Absent => None,
            SnapshotOracle::Configured(config) => Some(config),
        }
    }
}

impl From<Option<ArbiterConfig>> for SnapshotArbiter {
    fn from(value: Option<ArbiterConfig>) -> Self {
        value.map_or(Self::Absent, Self::Configured)
    }
}

impl From<SnapshotArbiter> for Option<ArbiterConfig> {
    fn from(value: SnapshotArbiter) -> Self {
        match value {
            SnapshotArbiter::Absent => None,
            SnapshotArbiter::Configured(config) => Some(config),
        }
    }
}

/// Everything a fresh instance needs to carry on a live commitment.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentSnapshot {
    /// Format version; only [`SNAPSHOT_VERSION`] is accepted.
    pub version: u32,
    /// The lifecycle record.
    pub commitment: CommitmentStateV1,
    /// The oracle configuration, if the deal has one.
    pub oracle_config: SnapshotOracle,
    /// The allocation ledger; empty means `set_allocation` never ran.
    pub allocation: Vec<AllocationMember>,
    /// Anchored dispute evidence digests, oldest first.
    pub evidence: Vec<DisputeEvidence>,
    /// The arbitration terms, if `configure_arbitration` ran.
    pub arbiter_config: SnapshotArbiter,
    /// Arbitration accounting; its funds are part of `escrow_balance`.
    pub arbitration: ArbitrationState,
    /// The token balance the source instance held, which the importing
    /// instance must hold before it accepts the snapshot.
    pub escrow_balance: i128,
}

macro_rules! convert_state {
    ($from:ident => $to:ident) => {
        impl From<$from> for $to {
            fn from(source: $from) -> Self {
                // No `..`: a new field on either side must fail to compile.
                let $from {
                    buyer,
                    cooperative,
                    warehouse_operator,
                    token,
                    total_amount,
                    advance1_bps,
                    advance2_bps,
                    claim_window_secs,
                    remainder_window_secs,
                    status,
                    created_at,
                    delivery_deadline,
                    advance1_deadline,
                    advance1_claimed,
                    advance1_expired,
                    advance2_deadline,
                    advance2_claimed,
                    advance2_expired,
                    remainder_deadline,
                    remainder_funded,
                    contracted_quantity,
                    grade_price_bps,
                    delivered_quantity,
                    grade_index,
                    settlement_bps,
                    fx_resolved,
                    fx_adjusted_total,
                    fx_recorded_price,
                    fx_recorded_timestamp,
                    fx_shortfall_amount,
                    fx_shortfall_funded,
                    fx_shortfall_deadline,
                    fx_quote_stale,
                    dispute_pre_status,
                    dispute_deadline,
                    dispute_count,
                } = source;
                $to {
                    buyer,
                    cooperative,
                    warehouse_operator,
                    token,
                    total_amount,
                    advance1_bps,
                    advance2_bps,
                    claim_window_secs,
                    remainder_window_secs,
                    status,
                    created_at,
                    delivery_deadline,
                    advance1_deadline,
                    advance1_claimed,
                    advance1_expired,
                    advance2_deadline,
                    advance2_claimed,
                    advance2_expired,
                    remainder_deadline,
                    remainder_funded,
                    contracted_quantity,
                    grade_price_bps,
                    delivered_quantity,
                    grade_index,
                    settlement_bps,
                    fx_resolved,
                    fx_adjusted_total,
                    fx_recorded_price,
                    fx_recorded_timestamp,
                    fx_shortfall_amount,
                    fx_shortfall_funded,
                    fx_shortfall_deadline,
                    fx_quote_stale,
                    dispute_pre_status,
                    dispute_deadline,
                    dispute_count,
                }
            }
        }
    };
}

convert_state!(Commitment => CommitmentStateV1);
convert_state!(CommitmentStateV1 => Commitment);

/// The parameter rules `initialize` and snapshot import share. The order of
/// the checks decides which error wins, so it is part of the interface.
#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_terms(
    total_amount: i128,
    advance1_bps: u32,
    advance2_bps: u32,
    claim_window_secs: u64,
    remainder_window_secs: u64,
    delivery_window_secs: u64,
    contracted_quantity: u32,
    grade_price_bps: &Vec<u32>,
    oracle_config: &Option<OracleConfig>,
) -> Result<(), Error> {
    if total_amount <= 0 {
        return Err(Error::ZeroAmount);
    }
    // Upper bound first, before any bps-dependent arithmetic: see
    // `MAX_TOTAL_AMOUNT` and `Error::AmountTooLarge` (#249).
    if total_amount > MAX_TOTAL_AMOUNT {
        return Err(Error::AmountTooLarge);
    }
    if advance1_bps.saturating_add(advance2_bps) > 10_000 {
        return Err(Error::InvalidBps);
    }
    if claim_window_secs == 0 || remainder_window_secs == 0 || delivery_window_secs == 0 {
        return Err(Error::InvalidWindow);
    }
    if contracted_quantity == 0 {
        return Err(Error::InvalidQuantity);
    }
    if grade_price_bps.is_empty() || grade_price_bps.iter().any(|bps| bps > 10_000) {
        return Err(Error::InvalidGradeSchedule);
    }
    if grade_price_bps.len() > MAX_GRADE_ENTRIES {
        return Err(Error::GradeScheduleTooLong);
    }
    if let Some(oc) = oracle_config {
        if oc.max_age_secs == 0 {
            return Err(Error::InvalidOracleConfig);
        }
        // #247: `denominated_amount` is what decides the cooperative's
        // payout on an oracle deal (`resolve_fx_shortfall` reprices it),
        // so it gets the same "must be positive" bar `total_amount` gets
        // above. Zero or negative would make `fx_adjusted_total <= 0`,
        // clamp `owed_from_remainder` to 0, and let `settle` refund the
        // whole escrow to the buyer after a full delivery. The upper
        // bound rejects any value for which `bps_amount(_, 10_000)` —
        // the largest multiplier `resolve_fx_shortfall` can apply, since
        // `settlement_bps <= 10_000` — would overflow `i128` and trap at
        // settlement instead of being refused here.
        if oc.denominated_amount <= 0 || oc.denominated_amount > MAX_DENOMINATED_AMOUNT {
            return Err(Error::InvalidOracleConfig);
        }
    }
    Ok(())
}

fn require(condition: bool, error: Error) -> Result<(), Error> {
    if condition {
        Ok(())
    } else {
        Err(error)
    }
}

/// Status consistency: which statuses exist, and which windows each implies.
fn validate_status(c: &Commitment) -> Result<(), Error> {
    let disputed = c.status == Status::Disputed;
    require(
        disputed == (c.dispute_deadline != 0),
        Error::InvalidSnapshotStatus,
    )?;
    if disputed {
        require(
            LOCKED_THROUGH_DELIVERED.contains(&c.dispute_pre_status),
            Error::InvalidSnapshotStatus,
        )?;
    } else {
        require(
            c.dispute_pre_status == Status::Draft,
            Error::InvalidSnapshotStatus,
        )?;
    }
    require(
        c.dispute_count <= MAX_DISPUTE_FLAGS,
        Error::InvalidSnapshotStatus,
    )
}

/// Deadlines: a window exists exactly when the status says it has opened.
/// `Cancelled`, `Forfeited` and `SettledBySplit` are reachable from several
/// statuses, so they constrain none of the windows.
fn validate_deadlines(c: &Commitment, status: Status) -> Result<(), Error> {
    use Status::*;
    let (first, second, remainder) = match status {
        Draft | Locked => (Some(false), Some(false), Some(false)),
        Advance1Released | CheckpointPassed => (Some(true), Some(false), Some(false)),
        Advance2Released => (Some(true), Some(true), Some(false)),
        ReadyForDelivery | Delivered | Settled | Defaulted => (Some(true), Some(true), Some(true)),
        Cancelled | Forfeited | SettledBySplit => (None, None, None),
        // Never importable: `Migrated` is a tombstone, and `Disputed` is
        // resolved to its pre-dispute status by the caller.
        Migrated | Disputed => return Err(Error::InvalidSnapshotStatus),
    };
    for (opened, deadline) in [
        (first, c.advance1_deadline),
        (second, c.advance2_deadline),
        (remainder, c.remainder_deadline),
    ] {
        if let Some(opened) = opened {
            require(opened == (deadline != 0), Error::InvalidSnapshotDeadline)?;
        }
    }
    require(
        (c.fx_shortfall_amount > 0) == (c.fx_shortfall_deadline != 0),
        Error::InvalidSnapshotDeadline,
    )
}

fn validate_flags(env: &Env, c: &Commitment, status: Status) -> Result<(), Error> {
    for (deadline, claimed, expired) in [
        (c.advance1_deadline, c.advance1_claimed, c.advance1_expired),
        (c.advance2_deadline, c.advance2_claimed, c.advance2_expired),
    ] {
        require(!(claimed && expired), Error::InvalidSnapshotFlags)?;
        require(
            deadline != 0 || !(claimed || expired),
            Error::InvalidSnapshotFlags,
        )?;
    }
    require(
        !c.remainder_funded || c.remainder_deadline != 0,
        Error::InvalidSnapshotFlags,
    )?;
    // A zero remainder opens already funded (#275).
    require(
        c.remainder_deadline == 0
            || c.remainder_funded
            || EscrowContract::remainder_amount(c) != 0,
        Error::InvalidSnapshotFlags,
    )?;
    let delivered = matches!(status, Status::Delivered | Status::Settled);
    // A split can end a dispute raised after delivery, and an unfunded FX
    // top-up defaults a delivered deal; both keep the delivery results.
    let may_have_results =
        delivered || matches!(status, Status::SettledBySplit | Status::Defaulted);
    require(
        !delivered || c.remainder_funded,
        Error::InvalidSnapshotFlags,
    )?;
    // Delivery and FX results exist only once delivery was attested.
    let has_results = c.delivered_quantity != 0
        || c.grade_index != 0
        || c.settlement_bps != 0
        || c.fx_resolved
        || c.fx_quote_stale
        || c.fx_shortfall_funded
        || c.fx_shortfall_amount != 0;
    require(
        may_have_results || !has_results,
        Error::InvalidSnapshotFlags,
    )?;
    require(
        c.fx_resolved || (c.fx_shortfall_amount == 0 && !c.fx_shortfall_funded),
        Error::InvalidSnapshotFlags,
    )?;
    require(
        c.settlement_bps <= 10_000
            && c.grade_index < c.grade_price_bps.len()
            && c.fx_adjusted_total >= 0
            && c.fx_shortfall_amount >= 0
            && c.fx_recorded_price >= 0
            && c.created_at <= env.ledger().timestamp(),
        Error::InvalidSnapshotFlags,
    )
}

/// The checks on the lifecycle record alone. Test builds also run this on
/// every state write, so it cannot drift into rejecting a reachable state.
pub(crate) fn validate_commitment(
    env: &Env,
    c: &Commitment,
    oracle_config: &Option<OracleConfig>,
) -> Result<(), Error> {
    validate_terms(
        c.total_amount,
        c.advance1_bps,
        c.advance2_bps,
        c.claim_window_secs,
        c.remainder_window_secs,
        c.delivery_deadline.saturating_sub(c.created_at),
        c.contracted_quantity,
        &c.grade_price_bps,
        oracle_config,
    )?;
    validate_status(c)?;
    let status = if c.status == Status::Disputed {
        c.dispute_pre_status
    } else {
        c.status
    };
    validate_deadlines(c, status)?;
    validate_flags(env, c, status)
}

/// Rejects a snapshot that does not describe a state this contract could be in.
pub(crate) fn validate(env: &Env, snapshot: &CommitmentSnapshot) -> Result<(), Error> {
    require(
        snapshot.version == SNAPSHOT_VERSION,
        Error::UnsupportedSnapshotVersion,
    )?;
    let commitment = Commitment::from(snapshot.commitment.clone());
    validate_commitment(env, &commitment, &snapshot.oracle_config.clone().into())?;

    require(
        snapshot.allocation.len() <= MAX_ALLOCATION_MEMBERS,
        Error::AllocationTooLarge,
    )?;
    let total_bps = snapshot
        .allocation
        .iter()
        .fold(0u32, |sum, m| sum.saturating_add(m.share_bps));
    require(total_bps <= 10_000, Error::InvalidAllocation)?;
    require(
        snapshot.evidence.len() <= MAX_DISPUTE_EVIDENCE,
        Error::EvidenceCapReached,
    )?;
    validate_arbitration(snapshot)
}

/// The arbitration terms obey `configure_arbitration`'s ranges, and funds are
/// recorded only for a phase that holds them.
fn validate_arbitration(snapshot: &CommitmentSnapshot) -> Result<(), Error> {
    if let SnapshotArbiter::Configured(config) = &snapshot.arbiter_config {
        let amounts = 0..=MAX_TOTAL_AMOUNT;
        require(
            amounts.contains(&config.fee_amount)
                && amounts.contains(&config.bond_amount)
                && config.buyer_fee_bps <= 10_000
                && config.ruling_window_secs != 0,
            Error::InvalidArbiterConfig,
        )?;
    }
    let arb = &snapshot.arbitration;
    let accepted = arb.phase == ArbitrationPhase::Accepted;
    require(
        arb.phase == ArbitrationPhase::None
            || (snapshot.arbiter_config != SnapshotArbiter::Absent
                && snapshot.commitment.status == Status::Disputed),
        Error::InvalidSnapshotFlags,
    )?;
    require(
        accepted == (arb.ruling_deadline != 0),
        Error::InvalidSnapshotDeadline,
    )?;
    require(
        arb.buyer_fee_paid >= 0
            && arb.cooperative_fee_paid >= 0
            && arb.bond_held >= 0
            && (accepted || arb.bond_held == 0)
            && (arb.phase != ArbitrationPhase::None
                || (arb.total_held() == 0
                    && !arb.buyer_fee_funded
                    && !arb.cooperative_fee_funded)),
        Error::InvalidSnapshotFlags,
    )?;
    // Also rules out a negative balance.
    let held = arb
        .buyer_fee_paid
        .checked_add(arb.cooperative_fee_paid)
        .and_then(|fees| fees.checked_add(arb.bond_held));
    require(
        held.is_some_and(|held| held <= snapshot.escrow_balance),
        Error::InvalidSnapshotFlags,
    )
}
