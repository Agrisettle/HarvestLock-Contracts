//! Receipt registry for warehouse lots and escrow capacity reservations.
//!
//! Operators publish depot/season capacity and issue opaque lot identifiers
//! with evidence hashes. Cooperatives pledge quantities from those lots to an
//! escrow only after that escrow has a matching capacity booking. The registry
//! accounts for aggregate reserved quantity, so concurrent live escrows can
//! never pledge more than the lot contains.
//!
//! Bookings and pledges are keyed by escrow address. After an escrow reaches a
//! terminal status, anyone may call `release_terminal` to return its unused
//! capacity and unconsumed lot quantity. A missing or unreadable escrow status
//! fails closed. This cleanup is intentionally permissionless: terminal escrow
//! paths do not need a callback into the registry (which would re-enter the
//! escrow while its status is being written).

#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype, Address,
    BytesN, Env, Vec,
};

/// Maximum number of distinct lots one escrow can pledge.
pub const MAX_PLEDGES_PER_ESCROW: u32 = 32;

/// Escrow statuses are restated to avoid linking the escrow WASM into this
/// contract. Variant order must match `harvestlock_escrow::Status`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Draft,
    Locked,
    Advance1Released,
    CheckpointPassed,
    Advance2Released,
    ReadyForDelivery,
    Delivered,
    Settled,
    Cancelled,
    Defaulted,
    Forfeited,
    Disputed,
    SettledBySplit,
}

impl Status {
    fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Settled
                | Self::Cancelled
                | Self::Defaulted
                | Self::Forfeited
                | Self::SettledBySplit
        )
    }
}

/// Persistent storage keys.
#[contracttype]
#[derive(Clone)]
pub enum RegistryKey {
    Lot(BytesN<32>),
    Capacity(Address, Address, u32),
    Booking(Address),
    Pledge(BytesN<32>, Address),
    EscrowLots(Address),
    EscrowPledged(Address),
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum ReceiptError {
    InvalidQuantity = 1,
    LotAlreadyExists = 2,
    LotNotFound = 3,
    NotLotOperator = 4,
    SplitWouldExceedUnpledged = 5,
    CapacityNotFound = 6,
    CapacityExceeded = 7,
    BookingAlreadyExists = 8,
    BookingNotFound = 9,
    BookingDoesNotMatchLot = 10,
    PledgeAlreadyExists = 11,
    LotQuantityExceeded = 12,
    TooManyPledges = 13,
    PledgeNotFound = 14,
    DeliveryExceedsPledge = 15,
    EscrowNotReadyForDelivery = 16,
    EscrowStillLive = 17,
    EscrowTerminal = 18,
    EscrowUnreachable = 19,
    NotEscrowCooperative = 20,
    NotEscrowWarehouseOperator = 21,
    ArithmeticOverflow = 22,
}

/// Lot inventory and its current outstanding reservation.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lot {
    pub operator: Address,
    pub depot: Address,
    pub season: u32,
    /// Quantity not yet consumed by terminal deliveries.
    pub quantity: u64,
    /// Quantity currently reserved by pledges, including terminal pledges not
    /// yet reclaimed by `release_terminal`.
    pub pledged: u64,
    pub evidence_hash: BytesN<32>,
}

/// Published storage capacity and outstanding bookings.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepotCapacity {
    pub capacity: u64,
    pub booked: u64,
}

/// A capacity reservation for one escrow.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapacityBooking {
    pub operator: Address,
    pub depot: Address,
    pub season: u32,
    pub quantity: u64,
}

/// One escrow's pledge against a lot.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotPledge {
    pub quantity: u64,
    pub delivered: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapacityPublished {
    #[topic]
    pub operator: Address,
    #[topic]
    pub depot: Address,
    pub season: u32,
    pub capacity: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapacityBooked {
    #[topic]
    pub escrow: Address,
    pub operator: Address,
    pub depot: Address,
    pub season: u32,
    pub quantity: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotIssued {
    #[topic]
    pub lot_id: BytesN<32>,
    pub operator: Address,
    pub depot: Address,
    pub season: u32,
    pub quantity: u64,
    pub evidence_hash: BytesN<32>,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotSplit {
    #[topic]
    pub parent_lot: BytesN<32>,
    #[topic]
    pub child_lot: BytesN<32>,
    pub quantity: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotPledged {
    #[topic]
    pub escrow: Address,
    #[topic]
    pub lot_id: BytesN<32>,
    pub cooperative: Address,
    pub quantity: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotDeliveryRecorded {
    #[topic]
    pub escrow: Address,
    #[topic]
    pub lot_id: BytesN<32>,
    pub quantity: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowResourcesReleased {
    #[topic]
    pub escrow: Address,
    pub capacity_released: u64,
    pub lots_released: u32,
}

/// The escrow read required for fail-closed pledge and terminal checks.
#[allow(dead_code)]
#[contractclient(name = "EscrowStatusClient")]
trait EscrowStatus {
    fn get_status(env: Env) -> Status;
    fn get_cooperative(env: Env) -> Address;
    fn get_warehouse_operator(env: Env) -> Address;
}

#[contract]
pub struct ReceiptRegistryContract;

#[contractimpl]
impl ReceiptRegistryContract {
    /// Publish or update one depot's capacity for a season.
    ///
    /// Capacity cannot be lowered below already-booked space. Auth: operator.
    pub fn publish_capacity(
        env: Env,
        operator: Address,
        depot: Address,
        season: u32,
        capacity: u64,
    ) -> Result<(), ReceiptError> {
        operator.require_auth();
        if capacity == 0 {
            return Err(ReceiptError::InvalidQuantity);
        }
        let key = RegistryKey::Capacity(operator.clone(), depot.clone(), season);
        let booked = env
            .storage()
            .persistent()
            .get::<_, DepotCapacity>(&key)
            .map_or(0, |current| current.booked);
        if capacity < booked {
            return Err(ReceiptError::CapacityExceeded);
        }
        env.storage()
            .persistent()
            .set(&key, &DepotCapacity { capacity, booked });
        Self::bump(&env, &key);
        CapacityPublished {
            operator,
            depot,
            season,
            capacity,
        }
        .publish(&env);
        Ok(())
    }

    /// Book capacity for an escrow. There can be at most one booking per
    /// escrow, and its status must still be live.
    ///
    /// Auth: operator.
    pub fn book_capacity(
        env: Env,
        operator: Address,
        escrow: Address,
        depot: Address,
        season: u32,
        quantity: u64,
    ) -> Result<(), ReceiptError> {
        operator.require_auth();
        Self::require_positive(quantity)?;
        if Self::status(&env, &escrow)?.is_terminal() {
            return Err(ReceiptError::EscrowTerminal);
        }
        if Self::warehouse_operator(&env, &escrow)? != operator {
            return Err(ReceiptError::NotEscrowWarehouseOperator);
        }
        let booking_key = RegistryKey::Booking(escrow.clone());
        if env.storage().persistent().has(&booking_key) {
            return Err(ReceiptError::BookingAlreadyExists);
        }
        let capacity_key = RegistryKey::Capacity(operator.clone(), depot.clone(), season);
        let mut capacity = env
            .storage()
            .persistent()
            .get::<_, DepotCapacity>(&capacity_key)
            .ok_or(ReceiptError::CapacityNotFound)?;
        let booked = capacity
            .booked
            .checked_add(quantity)
            .ok_or(ReceiptError::ArithmeticOverflow)?;
        if booked > capacity.capacity {
            return Err(ReceiptError::CapacityExceeded);
        }
        capacity.booked = booked;
        env.storage().persistent().set(&capacity_key, &capacity);
        Self::bump(&env, &capacity_key);
        let booking = CapacityBooking {
            operator: operator.clone(),
            depot: depot.clone(),
            season,
            quantity,
        };
        env.storage().persistent().set(&booking_key, &booking);
        Self::bump(&env, &booking_key);
        CapacityBooked {
            escrow,
            operator,
            depot,
            season,
            quantity,
        }
        .publish(&env);
        Ok(())
    }

    /// Intake a lot into the registry with an opaque receipt evidence hash.
    ///
    /// Auth: operator.
    pub fn issue_lot(
        env: Env,
        operator: Address,
        lot_id: BytesN<32>,
        depot: Address,
        season: u32,
        quantity: u64,
        evidence_hash: BytesN<32>,
    ) -> Result<(), ReceiptError> {
        operator.require_auth();
        Self::require_positive(quantity)?;
        let key = RegistryKey::Lot(lot_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(ReceiptError::LotAlreadyExists);
        }
        let lot = Lot {
            operator: operator.clone(),
            depot: depot.clone(),
            season,
            quantity,
            pledged: 0,
            evidence_hash: evidence_hash.clone(),
        };
        env.storage().persistent().set(&key, &lot);
        Self::bump(&env, &key);
        LotIssued {
            lot_id,
            operator,
            depot,
            season,
            quantity,
            evidence_hash,
        }
        .publish(&env);
        Ok(())
    }

    /// Split unpledged inventory into a new lot while preserving its depot,
    /// season, and evidence provenance.
    ///
    /// Auth: operator.
    pub fn split_lot(
        env: Env,
        operator: Address,
        parent_lot: BytesN<32>,
        child_lot: BytesN<32>,
        quantity: u64,
    ) -> Result<(), ReceiptError> {
        operator.require_auth();
        Self::require_positive(quantity)?;
        let parent_key = RegistryKey::Lot(parent_lot.clone());
        let mut parent = env
            .storage()
            .persistent()
            .get::<_, Lot>(&parent_key)
            .ok_or(ReceiptError::LotNotFound)?;
        if parent.operator != operator {
            return Err(ReceiptError::NotLotOperator);
        }
        let child_key = RegistryKey::Lot(child_lot.clone());
        if env.storage().persistent().has(&child_key) {
            return Err(ReceiptError::LotAlreadyExists);
        }
        let unpledged = parent
            .quantity
            .checked_sub(parent.pledged)
            .ok_or(ReceiptError::ArithmeticOverflow)?;
        if quantity > unpledged {
            return Err(ReceiptError::SplitWouldExceedUnpledged);
        }
        parent.quantity = parent
            .quantity
            .checked_sub(quantity)
            .ok_or(ReceiptError::ArithmeticOverflow)?;
        let child = Lot {
            quantity,
            pledged: 0,
            ..parent.clone()
        };
        env.storage().persistent().set(&parent_key, &parent);
        env.storage().persistent().set(&child_key, &child);
        Self::bump(&env, &parent_key);
        Self::bump(&env, &child_key);
        LotSplit {
            parent_lot,
            child_lot,
            quantity,
        }
        .publish(&env);
        Ok(())
    }

    /// Pledge lot quantity to an escrow with a matching depot/season booking.
    ///
    /// Auth: cooperative.
    pub fn pledge_lot(
        env: Env,
        cooperative: Address,
        escrow: Address,
        lot_id: BytesN<32>,
        quantity: u64,
    ) -> Result<(), ReceiptError> {
        cooperative.require_auth();
        Self::require_positive(quantity)?;
        if Self::status(&env, &escrow)?.is_terminal() {
            return Err(ReceiptError::EscrowTerminal);
        }
        if Self::cooperative(&env, &escrow)? != cooperative {
            return Err(ReceiptError::NotEscrowCooperative);
        }
        let booking_key = RegistryKey::Booking(escrow.clone());
        let booking = env
            .storage()
            .persistent()
            .get::<_, CapacityBooking>(&booking_key)
            .ok_or(ReceiptError::BookingNotFound)?;
        let lot_key = RegistryKey::Lot(lot_id.clone());
        let mut lot = env
            .storage()
            .persistent()
            .get::<_, Lot>(&lot_key)
            .ok_or(ReceiptError::LotNotFound)?;
        if lot.operator != booking.operator
            || lot.depot != booking.depot
            || lot.season != booking.season
        {
            return Err(ReceiptError::BookingDoesNotMatchLot);
        }
        let pledge_key = RegistryKey::Pledge(lot_id.clone(), escrow.clone());
        if env.storage().persistent().has(&pledge_key) {
            return Err(ReceiptError::PledgeAlreadyExists);
        }
        let mut lots = env
            .storage()
            .persistent()
            .get::<_, Vec<BytesN<32>>>(&RegistryKey::EscrowLots(escrow.clone()))
            .unwrap_or_else(|| Vec::new(&env));
        if lots.len() >= MAX_PLEDGES_PER_ESCROW {
            return Err(ReceiptError::TooManyPledges);
        }
        let escrow_total_key = RegistryKey::EscrowPledged(escrow.clone());
        let escrow_total = env
            .storage()
            .persistent()
            .get::<_, u64>(&escrow_total_key)
            .unwrap_or(0);
        let next_escrow_total = escrow_total
            .checked_add(quantity)
            .ok_or(ReceiptError::ArithmeticOverflow)?;
        if next_escrow_total > booking.quantity {
            return Err(ReceiptError::CapacityExceeded);
        }
        let next_lot_pledged = lot
            .pledged
            .checked_add(quantity)
            .ok_or(ReceiptError::ArithmeticOverflow)?;
        if next_lot_pledged > lot.quantity {
            return Err(ReceiptError::LotQuantityExceeded);
        }
        lot.pledged = next_lot_pledged;
        lots.push_back(lot_id.clone());
        env.storage().persistent().set(&lot_key, &lot);
        env.storage().persistent().set(
            &pledge_key,
            &LotPledge {
                quantity,
                delivered: 0,
            },
        );
        env.storage()
            .persistent()
            .set(&RegistryKey::EscrowLots(escrow.clone()), &lots);
        env.storage()
            .persistent()
            .set(&escrow_total_key, &next_escrow_total);
        Self::bump(&env, &lot_key);
        Self::bump(&env, &pledge_key);
        Self::bump(&env, &RegistryKey::EscrowLots(escrow.clone()));
        Self::bump(&env, &escrow_total_key);
        LotPledged {
            escrow,
            lot_id,
            cooperative,
            quantity,
        }
        .publish(&env);
        Ok(())
    }

    /// Record warehouse delivery against a live pledge.
    ///
    /// Auth: the operator that issued the lot.
    pub fn record_delivery(
        env: Env,
        operator: Address,
        escrow: Address,
        lot_id: BytesN<32>,
        quantity: u64,
    ) -> Result<(), ReceiptError> {
        operator.require_auth();
        Self::require_positive(quantity)?;
        if Self::status(&env, &escrow)? != Status::ReadyForDelivery {
            return Err(ReceiptError::EscrowNotReadyForDelivery);
        }
        if Self::warehouse_operator(&env, &escrow)? != operator {
            return Err(ReceiptError::NotEscrowWarehouseOperator);
        }
        let lot_key = RegistryKey::Lot(lot_id.clone());
        let lot = env
            .storage()
            .persistent()
            .get::<_, Lot>(&lot_key)
            .ok_or(ReceiptError::LotNotFound)?;
        if lot.operator != operator {
            return Err(ReceiptError::NotLotOperator);
        }
        let pledge_key = RegistryKey::Pledge(lot_id.clone(), escrow.clone());
        let mut pledge = env
            .storage()
            .persistent()
            .get::<_, LotPledge>(&pledge_key)
            .ok_or(ReceiptError::PledgeNotFound)?;
        let delivered = pledge
            .delivered
            .checked_add(quantity)
            .ok_or(ReceiptError::ArithmeticOverflow)?;
        if delivered > pledge.quantity {
            return Err(ReceiptError::DeliveryExceedsPledge);
        }
        pledge.delivered = delivered;
        env.storage().persistent().set(&pledge_key, &pledge);
        Self::bump(&env, &pledge_key);
        LotDeliveryRecorded {
            escrow,
            lot_id,
            quantity,
        }
        .publish(&env);
        Ok(())
    }

    /// Release all capacity and lot reservations for an escrow after a
    /// terminal status. Permissionless; a failed status lookup fails closed.
    pub fn release_terminal(env: Env, escrow: Address) -> Result<u32, ReceiptError> {
        if !Self::status(&env, &escrow)?.is_terminal() {
            return Err(ReceiptError::EscrowStillLive);
        }
        let booking_key = RegistryKey::Booking(escrow.clone());
        let capacity_released = if let Some(booking) = env
            .storage()
            .persistent()
            .get::<_, CapacityBooking>(&booking_key)
        {
            let capacity_key = RegistryKey::Capacity(
                booking.operator.clone(),
                booking.depot.clone(),
                booking.season,
            );
            let mut capacity = env
                .storage()
                .persistent()
                .get::<_, DepotCapacity>(&capacity_key)
                .ok_or(ReceiptError::CapacityNotFound)?;
            capacity.booked = capacity
                .booked
                .checked_sub(booking.quantity)
                .ok_or(ReceiptError::ArithmeticOverflow)?;
            env.storage().persistent().set(&capacity_key, &capacity);
            Self::bump(&env, &capacity_key);
            env.storage().persistent().remove(&booking_key);
            booking.quantity
        } else {
            0
        };
        let lots_key = RegistryKey::EscrowLots(escrow.clone());
        let lots = env
            .storage()
            .persistent()
            .get::<_, Vec<BytesN<32>>>(&lots_key)
            .unwrap_or_else(|| Vec::new(&env));
        let mut released = 0u32;
        for lot_id in lots.iter() {
            let pledge_key = RegistryKey::Pledge(lot_id.clone(), escrow.clone());
            if let Some(pledge) = env.storage().persistent().get::<_, LotPledge>(&pledge_key) {
                let lot_key = RegistryKey::Lot(lot_id);
                let mut lot = env
                    .storage()
                    .persistent()
                    .get::<_, Lot>(&lot_key)
                    .ok_or(ReceiptError::LotNotFound)?;
                lot.pledged = lot
                    .pledged
                    .checked_sub(pledge.quantity)
                    .ok_or(ReceiptError::ArithmeticOverflow)?;
                lot.quantity = lot
                    .quantity
                    .checked_sub(pledge.delivered)
                    .ok_or(ReceiptError::ArithmeticOverflow)?;
                env.storage().persistent().set(&lot_key, &lot);
                env.storage().persistent().remove(&pledge_key);
                Self::bump(&env, &lot_key);
                released += 1;
            }
        }
        env.storage().persistent().remove(&lots_key);
        env.storage()
            .persistent()
            .remove(&RegistryKey::EscrowPledged(escrow.clone()));
        EscrowResourcesReleased {
            escrow,
            capacity_released,
            lots_released: released,
        }
        .publish(&env);
        Ok(released)
    }

    /// Current lot inventory, if the lot exists.
    pub fn get_lot(env: Env, lot_id: BytesN<32>) -> Option<Lot> {
        env.storage().persistent().get(&RegistryKey::Lot(lot_id))
    }

    /// Capacity published for a depot and season.
    pub fn get_capacity(
        env: Env,
        operator: Address,
        depot: Address,
        season: u32,
    ) -> Option<DepotCapacity> {
        env.storage()
            .persistent()
            .get(&RegistryKey::Capacity(operator, depot, season))
    }

    /// Booking attached to an escrow, if any.
    pub fn get_booking(env: Env, escrow: Address) -> Option<CapacityBooking> {
        env.storage()
            .persistent()
            .get(&RegistryKey::Booking(escrow))
    }

    /// Whether this escrow has enough capacity and pledged stock for its
    /// contracted quantity and season. Used by escrow `lock`.
    pub fn has_capacity_booking(env: Env, escrow: Address, quantity: u64, season: u32) -> bool {
        let booking = env
            .storage()
            .persistent()
            .get::<_, CapacityBooking>(&RegistryKey::Booking(escrow.clone()));
        let pledged = env
            .storage()
            .persistent()
            .get::<_, u64>(&RegistryKey::EscrowPledged(escrow))
            .unwrap_or(0);
        booking.is_some_and(|booking| booking.quantity >= quantity && booking.season == season)
            && pledged >= quantity
    }

    /// Pledge recorded for one escrow and lot.
    pub fn get_pledge(env: Env, lot_id: BytesN<32>, escrow: Address) -> Option<LotPledge> {
        env.storage()
            .persistent()
            .get(&RegistryKey::Pledge(lot_id, escrow))
    }

    fn require_positive(quantity: u64) -> Result<(), ReceiptError> {
        if quantity == 0 {
            Err(ReceiptError::InvalidQuantity)
        } else {
            Ok(())
        }
    }

    fn status(env: &Env, escrow: &Address) -> Result<Status, ReceiptError> {
        match EscrowStatusClient::new(env, escrow).try_get_status() {
            Ok(Ok(status)) => Ok(status),
            Ok(Err(_)) | Err(_) => Err(ReceiptError::EscrowUnreachable),
        }
    }

    fn cooperative(env: &Env, escrow: &Address) -> Result<Address, ReceiptError> {
        match EscrowStatusClient::new(env, escrow).try_get_cooperative() {
            Ok(Ok(cooperative)) => Ok(cooperative),
            Ok(Err(_)) | Err(_) => Err(ReceiptError::EscrowUnreachable),
        }
    }

    fn warehouse_operator(env: &Env, escrow: &Address) -> Result<Address, ReceiptError> {
        match EscrowStatusClient::new(env, escrow).try_get_warehouse_operator() {
            Ok(Ok(operator)) => Ok(operator),
            Ok(Err(_)) | Err(_) => Err(ReceiptError::EscrowUnreachable),
        }
    }

    fn bump(env: &Env, key: &RegistryKey) {
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(key, max_ttl / 2, max_ttl);
    }
}

#[cfg(test)]
mod test;
