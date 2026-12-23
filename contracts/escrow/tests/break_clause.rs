//! #497 — agreed break clause: unilateral early exit with a pre-agreed penalty.
//!
//! The break is allowed while the commitment status is at or before the
//! clause's `cutoff_status` (inclusive) and before delivery. Both parties'
//! paths are tested at and after the cutoff, plus conservation of funds.

use harvestlock_escrow::testutils::test_meta;
use harvestlock_escrow::{
    BreakClause, CommitmentTerms, Error, EscrowContract, EscrowContractClient, Status,
};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{token, Address, Env, Vec};

const TOTAL_AMOUNT: i128 = 1_000_000;
const WINDOW: u64 = 86_400;
const DELIVERY_WINDOW: u64 = 2_592_000;
const GRADES: [u32; 3] = [10_000, 8_000, 5_000];

struct Fix {
    env: Env,
    contract: EscrowContractClient<'static>,
    token: token::Client<'static>,
    buyer: Address,
    coop: Address,
    initial_buyer: i128,
    initial_coop: i128,
}

fn setup(clause: BreakClause) -> Fix {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);
    let buyer = Address::generate(&env);
    let coop = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(token_admin);
    let token_address = sac.address();
    let token = token::Client::new(&env, &token_address);
    let token_admin_client = token::StellarAssetClient::new(&env, &token_address);
    let initial_buyer = TOTAL_AMOUNT * 3;
    let initial_coop = TOTAL_AMOUNT;
    token_admin_client.mint(&buyer, &initial_buyer);
    token_admin_client.mint(&coop, &initial_coop);

    let id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &id);
    contract.initialize(
        &buyer,
        &coop,
        &warehouse,
        &token_address,
        &CommitmentTerms {
            total_amount: TOTAL_AMOUNT,
            advance1_bps: 1_500,
            advance2_bps: 1_500,
            claim_window_secs: WINDOW,
            remainder_window_secs: WINDOW,
            delivery_window_secs: DELIVERY_WINDOW,
            contracted_quantity: 1_000,
            grade_price_bps: Vec::from_array(&env, GRADES),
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
            break_clause: clause,
        },
        &test_meta(&env),
        &None,
        &None,
    );
    Fix {
        env,
        contract,
        token,
        buyer,
        coop,
        initial_buyer,
        initial_coop,
    }
}

fn clause(cutoff: Status, buyer_bps: u32, coop_bps: u32) -> BreakClause {
    BreakClause {
        enabled: true,
        cutoff_status: cutoff,
        penalty_bps_buyer: buyer_bps,
        penalty_bps_cooperative: coop_bps,
    }
}

#[test]
fn buyer_can_break_at_cutoff_and_conservation_holds() {
    let f = setup(clause(Status::Advance1Released, 1_000, 2_000));
    f.contract.lock();
    f.contract.release_advance_1();
    assert_eq!(f.contract.get_status(), Status::Advance1Released);
    let escrow_before = f.token.balance(&f.contract.address);
    assert_eq!(escrow_before, 300_000);

    f.contract.exercise_break(&f.buyer);

    // Penalty is 10% of total_amount = 100,000 from the buyer's escrow share.
    let penalty = 100_000;
    assert_eq!(f.contract.get_status(), Status::Cancelled);
    assert_eq!(f.token.balance(&f.contract.address), 0);
    assert_eq!(f.token.balance(&f.coop), f.initial_coop + penalty);
    assert_eq!(
        f.token.balance(&f.buyer),
        f.initial_buyer - escrow_before + (escrow_before - penalty)
    );
    // Conservation: no tokens created or destroyed.
    assert_eq!(
        f.token.balance(&f.buyer) + f.token.balance(&f.coop) + f.token.balance(&f.contract.address),
        f.initial_buyer + f.initial_coop
    );
}

#[test]
fn buyer_cannot_break_after_cutoff() {
    let f = setup(clause(Status::Locked, 1_000, 2_000));
    f.contract.lock();
    f.contract.release_advance_1();
    assert_eq!(
        f.contract.try_exercise_break(&f.buyer),
        Err(Ok(Error::BreakCutoffPassed))
    );
}

#[test]
fn cooperative_can_break_at_cutoff_and_pays_penalty() {
    let f = setup(clause(Status::Locked, 1_000, 2_000));
    f.contract.lock();
    let escrow_before = f.token.balance(&f.contract.address);
    assert_eq!(escrow_before, 300_000);

    f.contract.exercise_break(&f.coop);

    // Cooperative brings in its own 20% penalty (200,000); buyer receives
    // the full escrow plus that penalty.
    let penalty = 200_000;
    assert_eq!(f.contract.get_status(), Status::Cancelled);
    assert_eq!(f.token.balance(&f.contract.address), 0);
    assert_eq!(f.token.balance(&f.coop), f.initial_coop - penalty);
    assert_eq!(
        f.token.balance(&f.buyer),
        f.initial_buyer - escrow_before + escrow_before + penalty
    );
    assert_eq!(
        f.token.balance(&f.buyer) + f.token.balance(&f.coop) + f.token.balance(&f.contract.address),
        f.initial_buyer + f.initial_coop
    );
}

#[test]
fn cooperative_cannot_break_after_cutoff() {
    let f = setup(clause(Status::Locked, 1_000, 2_000));
    f.contract.lock();
    f.contract.release_advance_1();
    assert_eq!(
        f.contract.try_exercise_break(&f.coop),
        Err(Ok(Error::BreakCutoffPassed))
    );
}

#[test]
fn break_requires_a_clause_and_a_party() {
    let f = setup(BreakClause::default());
    f.contract.lock();
    assert_eq!(
        f.contract.try_exercise_break(&f.buyer),
        Err(Ok(Error::NoBreakClause))
    );

    let f = setup(clause(Status::ReadyForDelivery, 1_000, 2_000));
    f.contract.lock();
    let stranger = Address::generate(&f.env);
    assert_eq!(
        f.contract.try_exercise_break(&stranger),
        Err(Ok(Error::NotAParty))
    );
}

#[test]
fn initialize_rejects_invalid_break_clause() {
    let env = Env::default();
    env.mock_all_auths();
    let buyer = Address::generate(&env);
    let coop = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token_address = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();
    let base = || CommitmentTerms {
        total_amount: TOTAL_AMOUNT,
        advance1_bps: 1_500,
        advance2_bps: 1_500,
        claim_window_secs: WINDOW,
        remainder_window_secs: WINDOW,
        delivery_window_secs: DELIVERY_WINDOW,
        contracted_quantity: 1_000,
        grade_price_bps: Vec::from_array(&env, GRADES),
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
        break_clause: BreakClause::default(),
    };

    // Penalty over 10_000 bps.
    let mut terms = base();
    terms.break_clause = clause(Status::Locked, 10_001, 0);
    let id = env.register(EscrowContract, ());
    let c = EscrowContractClient::new(&env, &id);
    assert_eq!(
        c.try_initialize(
            &buyer,
            &coop,
            &warehouse,
            &token_address,
            &terms,
            &test_meta(&env),
            &None,
            &None
        ),
        Err(Ok(Error::InvalidBreakClause))
    );

    // Cutoff after delivery is not an early-exit cutoff.
    let mut terms = base();
    terms.break_clause = clause(Status::Delivered, 1_000, 1_000);
    let id = env.register(EscrowContract, ());
    let c = EscrowContractClient::new(&env, &id);
    assert_eq!(
        c.try_initialize(
            &buyer,
            &coop,
            &warehouse,
            &token_address,
            &terms,
            &test_meta(&env),
            &None,
            &None
        ),
        Err(Ok(Error::InvalidBreakClause))
    );
}
