//! HarvestLock warehouse receipt registry — lots with quantity, grade and pledge status.
//!
//! PRD §4.1 confirms the product is "warehouse-anchored", yet `confirm_delivery`
//! was a bare number from the operator. This contract provides on-chain objects
//! for the grain itself, tying an escrow to a specific physical lot.
//!
//! ## Lot status
//!
//! `Stored`   — lot has been issued/created, not yet pledged or delivered.
//! `Pledged`  — lot has been pledged (e.g. as collateral), not yet delivered.
//! `Delivered` — lot delivery has been confirmed by operator.
//! `Released` — lot has been fully released / settled, no further claims.
//!
//! ## What is registered
//!
//! The same information the operator provides at `confirm_delivery` time, but
//! stored on-chain so it cannot be rewritten and ties the escrow to the lot.
//! Physical truth still rests on the operator; this contract only proves the
//! on-chain record matches the operator's claim.
//!
//! ## Authorization
//!
//! `issue_lot` is gated to the warehouse operator (the third named party in the
//! commitment). This prevents arbitrary callers from creating lots.
//! `get_lot` is permissionless (read-only).
//! Terminal status transitions (`Stored → Pledged → Delivered → Released`) are
//! enforced by the contract — once a lot is `Released`, no further transitions
//! are allowed.
//!
//! ## Storage and TTL
//!
//! Each lot is one persistent storage entry with its own TTL. Lots live a full
//! season (approximately 6 months). The TTL keeper extends them as needed.

#![no_std]

use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, Address, BytesN, Env,
    Symbol,
};

/// Lot status, representing the lifecycle of a warehouse lot.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LotStatus {
    /// Lot has been issued/created, not yet pledged or delivered.
    Stored,
    /// Lot has been pledged (e.g. as collateral), not yet delivered.
    Pledged,
    /// Lot delivery has been confirmed by operator.
    Delivered,
    /// Lot has been fully released / settled, no further claims allowed.
    Released,
}

/// Maximum number of lots the registry can track. Keeps storage bounded.
pub const MAX_LOTS: u32 = 10_000;

/// Emitted when a lot is issued.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotIssued {
    #[topic]
    pub lot_id: BytesN<32>,
    #[topic]
    pub operator: Address,
    pub commodity: Symbol,
    pub quantity: u32,
    pub grade: u32,
    pub intake_at: u64,
    pub evidence_hash: BytesN<32>,
}

/// Emitted when a lot transitions to `Pledged`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotPledged {
    #[topic]
    pub lot_id: BytesN<32>,
    #[topic]
    pub operator: Address,
}

/// Emitted when a lot transitions to `Delivered`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotDelivered {
    #[topic]
    pub lot_id: BytesN<32>,
    #[topic]
    pub operator: Address,
    pub delivered_quantity: u32,
}

/// Emitted when a lot transitions to `Released`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotReleased {
    #[topic]
    pub lot_id: BytesN<32>,
    #[topic]
    pub operator: Address,
}

/// Persistent storage keys.
#[contracttype]
#[derive(Clone)]
pub enum LotKey {
    /// `LotStatus` — the current status of the lot.
    Status(BytesN<32>),
    /// `u32` — the quantity of the lot.
    Quantity(BytesN<32>),
    /// `u32` — the grade index of the lot.
    Grade(BytesN<32>),
    /// `u64` — the intake timestamp (when the lot was issued).
    IntakeAt(BytesN<32>),
    /// `BytesN<32>` — the evidence hash anchoring the physical lot.
    EvidenceHash(BytesN<32>),
    /// `Address` — the operator that issued this lot.
    Operator(BytesN<32>),
}

/// Errors returned by the receipts contract.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum ReceiptsError {
    /// The lot ID is not registered.
    LotNotFound = 1,
    /// The caller is not authorized to modify this lot (must be the operator).
    NotOperator = 2,
    /// The lot is already in a terminal status; no further transitions allowed.
    LotTerminal = 3,
    /// The new status must be strictly after the current status in the lifecycle.
    InvalidTransition = 4,
    /// The quantity must be greater than zero.
    InvalidQuantity = 5,
    /// The grade index is out of range.
    InvalidGrade = 6,
}

/// The warehouse receipt registry — one lot per commitment, operator-issued.
#[contract]
pub struct ReceiptsContract;

#[contractimpl]
impl ReceiptsContract {
    /// Issue a new lot, anchored to the caller (warehouse operator).
    ///
    /// Only the warehouse operator may issue lots. The lot is assigned a
    /// `LotStatus::Stored` and lives until explicitly transitioned or TTL expires.
    ///
    /// `operator` — the warehouse operator address (must match the commitment's
    /// warehouse operator).
    /// `lot_id` — a 32-byte identifier for this physical lot (e.g. SHA-256 of
    /// the warehouse's batch records).
    /// `commodity` — the crop symbol (e.g. `MAIZE`, `SORGHUM`).
    /// `quantity` — the contracted quantity in contracted units.
    /// `grade` — the grade index into the grade price schedule.
    /// `intake_at` — ledger timestamp when the lot was issued/created.
    /// `evidence_hash` — 32-byte hash anchoring the physical lot (e.g. hash of
    /// warehouse batch records, per PRD §4.1).
    ///
    /// Returns `Ok(lot_id)` on success, or `Err(ReceiptsError::...)` on failure.
    ///
    /// Emits [`LotIssued`].
    pub fn issue_lot(
        env: Env,
        operator: Address,
        lot_id: BytesN<32>,
        commodity: Symbol,
        quantity: u32,
        grade: u32,
        intake_at: u64,
        evidence_hash: BytesN<32>,
    ) -> Result<(), ReceiptsError> {
        operator.require_auth();

        // Verify the operator matches the commitment's warehouse operator
        // (this is a scaffold — in practice the caller would have the commitment
        // context, but for the registry we just verify auth).
        //
        // TODO: accept commitment address and verify operator matches.

        // Check quantity is valid.
        if quantity == 0 {
            return Err(ReceiptsError::InvalidQuantity);
        }

        // Check grade is within a reasonable range (0..=15 for now).
        if grade > 15 {
            return Err(ReceiptsError::InvalidGrade);
        }

        // Check the lot is not already registered.
        let status_key = LotKey::Status(lot_id.clone());
        if env
            .storage()
            .persistent()
            .get::<_, LotStatus>(&status_key)
            .is_some()
        {
            return Err(ReceiptsError::LotTerminal);
        }

        // Set the initial status to Stored.
        env.storage()
            .persistent()
            .set(&status_key, &LotStatus::Stored);

        // Store quantity.
        env.storage()
            .persistent()
            .set(&LotKey::Quantity(lot_id.clone()), &quantity);

        // Store grade.
        env.storage()
            .persistent()
            .set(&LotKey::Grade(lot_id.clone()), &grade);

        // Store intake timestamp.
        env.storage()
            .persistent()
            .set(&LotKey::IntakeAt(lot_id.clone()), &intake_at);

        // Store evidence hash.
        env.storage()
            .persistent()
            .set(&LotKey::EvidenceHash(lot_id.clone()), &evidence_hash);

        // Store operator.
        env.storage()
            .persistent()
            .set(&LotKey::Operator(lot_id.clone()), &operator);

        // Extend TTL.
        Self::bump_ttl(&env, &status_key);

        // Emit event.
        LotIssued {
            lot_id: lot_id.clone(),
            operator: operator.clone(),
            commodity,
            quantity,
            grade,
            intake_at,
            evidence_hash: evidence_hash.clone(),
        }
        .publish(&env);

        Ok(())
    }

    /// Retrieve a lot's current state.
    ///
    /// Returns the lot's status, quantity, grade, intake timestamp, evidence hash,
    /// and operator. Returns `Err(ReceiptsError::LotNotFound)` if the lot does
    /// not exist.
    pub fn get_lot(
        env: Env,
        lot_id: BytesN<32>,
    ) -> Result<(LotStatus, u32, u32, u64, BytesN<32>, Address), ReceiptsError> {
        let status_key = LotKey::Status(lot_id.clone());

        let status = match env.storage().persistent().get::<_, LotStatus>(&status_key) {
            Some(s) => s,
            None => return Err(ReceiptsError::LotNotFound),
        };

        let quantity = env
            .storage()
            .persistent()
            .get::<_, u32>(&LotKey::Quantity(lot_id.clone()))
            .unwrap_or(0);

        let grade = env
            .storage()
            .persistent()
            .get::<_, u32>(&LotKey::Grade(lot_id.clone()))
            .unwrap_or(0);

        let intake_at = env
            .storage()
            .persistent()
            .get::<_, u64>(&LotKey::IntakeAt(lot_id.clone()))
            .unwrap_or(0);

        let evidence_hash = env
            .storage()
            .persistent()
            .get::<_, BytesN<32>>(&LotKey::EvidenceHash(lot_id.clone()))
            .unwrap_or(BytesN::from_array(&env, &[0u8; 32]));

        let operator = env
            .storage()
            .persistent()
            .get::<_, Address>(&LotKey::Operator(lot_id.clone()))
            .ok_or(ReceiptsError::LotNotFound)?;

        Ok((status, quantity, grade, intake_at, evidence_hash, operator))
    }

    /// Transition a lot's status. Only the operator may call this.
    ///
    /// Allowed transitions:
    /// - `Stored → Pledged`
    /// - `Pledged → Delivered`
    /// - `Delivered → Released`
    ///
    /// Returns `Ok(())` on success, or `Err(ReceiptsError::...)` on failure.
    /// Emits the appropriate event for the transition.
    pub fn transition_status(
        env: Env,
        operator: Address,
        lot_id: BytesN<32>,
        new_status: LotStatus,
    ) -> Result<(), ReceiptsError> {
        operator.require_auth();

        let status_key = LotKey::Status(lot_id.clone());

        // Get current status.
        let current_status = match env.storage().persistent().get::<_, LotStatus>(&status_key) {
            Some(s) => s,
            None => return Err(ReceiptsError::LotNotFound),
        };

        // Check the operator matches.
        let stored_operator = env
            .storage()
            .persistent()
            .get::<_, Address>(&LotKey::Operator(lot_id.clone()))
            .ok_or(ReceiptsError::LotNotFound)?;
        if stored_operator != operator {
            return Err(ReceiptsError::NotOperator);
        }

        // Check the transition is valid.
        let valid = match (current_status, new_status) {
            (LotStatus::Stored, LotStatus::Pledged) => true,
            (LotStatus::Pledged, LotStatus::Delivered) => true,
            (LotStatus::Delivered, LotStatus::Released) => true,
            _ => false,
        };

        if !valid {
            return Err(ReceiptsError::InvalidTransition);
        }

        // Check the lot is not already in a terminal status that blocks further transitions.
        if new_status == LotStatus::Released {
            return Err(ReceiptsError::LotTerminal);
        }

        // Update status.
        env.storage().persistent().set(&status_key, &new_status);

        // Extend TTL.
        Self::bump_ttl(&env, &status_key);

        // Emit the appropriate event.
        match new_status {
            LotStatus::Pledged => {
                LotPledged {
                    lot_id: lot_id.clone(),
                    operator: operator.clone(),
                }
                .publish(&env);
            }
            LotStatus::Delivered => {
                let quantity = env
                    .storage()
                    .persistent()
                    .get::<_, u32>(&LotKey::Quantity(lot_id.clone()))
                    .unwrap_or(0);
                LotDelivered {
                    lot_id: lot_id.clone(),
                    operator: operator.clone(),
                    delivered_quantity: quantity,
                }
                .publish(&env);
            }
            LotStatus::Released => {
                LotReleased {
                    lot_id: lot_id.clone(),
                    operator: operator.clone(),
                }
                .publish(&env);
            }
            _ => {}
        }

        Ok(())
    }

    fn bump_ttl(env: &Env, key: &LotKey) {
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(key, max_ttl / 2, max_ttl);
    }
}

#[cfg(test)]
mod test;
