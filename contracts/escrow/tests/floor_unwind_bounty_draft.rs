//! Integration tests for #451 (floor price guarantee), #452 (mutual cancel
//! with unwind schedule), #453 (caller bounties on permissionless expiry), and
//! #454 (draft expiry).

use harvestlock_escrow::testutils::mock_oracle::{MockOracle, MockOracleClient};
use harvestlock_escrow::testutils::test_meta;
use harvestlock_escrow::{
    CommitmentTerms, Error, EscrowContract, EscrowContractClient, OracleConfig, Status,
    UnwindTerms, MAX_CALLER_BOUNTY_BPS,
};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{symbol_short, token, Address, Env, Symbol, Vec};

const TOTAL_AMOUNT: i128 = 1_000_000;
const CONTRACTED_QTY: u32 = 1_000;
const WINDOW: u64 = 86_400;
const REMAINDER_WINDOW: u64 = 172_800;
const DELIVERY_WINDOW: u64 = 2_592_000;
const GRADES: [u32; 3] = [10_000, 8_000, 5_000];

struct Fix {
    env: Env,
    contract: EscrowContractClient<'static>,
    token: token::Client<'static>,
    buyer: Address,
    coop: Address,
    keeper: Address,
}

fn setup(
    total_amount: i128,
    floor_price_per_unit: i128,
    caller_bounty_bps: u32,
    draft_expiry_secs: u64,
    oracle_config: Option<OracleConfig>,
) -> Fix {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);
    let buyer = Address::generate(&env);
    let coop = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let keeper = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token_addr = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();
    token::StellarAssetClient::new(&env, &token_addr).mint(&buyer, &(total_amount * 3));
    let id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &id);
    let terms = CommitmentTerms {
        total_amount,
        advance1_bps: 1_500,
        advance2_bps: 1_500,
        claim_window_secs: WINDOW,
        remainder_window_secs: REMAINDER_WINDOW,
        delivery_window_secs: DELIVERY_WINDOW,
        contracted_quantity: CONTRACTED_QTY,
        grade_price_bps: Vec::from_array(&env, GRADES),
        floor_price_per_unit,
        caller_bounty_bps,
        draft_expiry_secs,
        payout_rung: harvestlock_escrow::PayoutRung::Transparent,
        coop_margin_bps: 0,
        wallet_rebind_cooldown_secs: 0,
        departed_member_policy: harvestlock_escrow::DepartedMemberPolicy::ToCooperative,
        member_claim_window_secs: 0,
        kyb_attestor: None,
        attestation_window_secs: 0,
        depeg_loss_bearer: harvestlock_escrow::DepegLossBearer::Cooperative,
        break_clause: Default::default(),
    };
    contract.initialize(
        &buyer,
        &coop,
        &warehouse,
        &token_addr,
        &terms,
        &test_meta(&env),
        &oracle_config,
        &None,
    );
    Fix {
        token: token::Client::new(&env, &token_addr),
        env,
        contract,
        buyer,
        coop,
        keeper,
    }
}

fn advance(f: &Fix, secs: u64) {
    let now = f.env.ledger().timestamp();
    f.env.ledger().set_timestamp(now + secs);
}

#[test]
fn initialize_validates_floor_price_and_caller_bounty_boundaries() {
    let env = Env::default();
    env.mock_all_auths();
    let buyer = Address::generate(&env);
    let coop = Address::generate(&env);
    let wh = Address::generate(&env);
    let tok = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();

    let make_terms = |floor: i128, bounty: u32| CommitmentTerms {
        total_amount: TOTAL_AMOUNT,
        advance1_bps: 1_500,
        advance2_bps: 1_500,
        claim_window_secs: WINDOW,
        remainder_window_secs: REMAINDER_WINDOW,
        delivery_window_secs: DELIVERY_WINDOW,
        contracted_quantity: CONTRACTED_QTY,
        grade_price_bps: Vec::from_array(&env, GRADES),
        floor_price_per_unit: floor,
        caller_bounty_bps: bounty,
        draft_expiry_secs: 0,
        payout_rung: harvestlock_escrow::PayoutRung::Transparent,
        coop_margin_bps: 0,
        wallet_rebind_cooldown_secs: 0,
        departed_member_policy: harvestlock_escrow::DepartedMemberPolicy::ToCooperative,
        member_claim_window_secs: 0,
        kyb_attestor: None,
        attestation_window_secs: 0,
        depeg_loss_bearer: harvestlock_escrow::DepegLossBearer::Cooperative,
        break_clause: Default::default(),
    };

    // Negative floor rejected.
    let c1 = EscrowContractClient::new(&env, &env.register(EscrowContract, ()));
    assert_eq!(
        c1.try_initialize(
            &buyer,
            &coop,
            &wh,
            &tok,
            &make_terms(-1, 0),
            &test_meta(&env),
            &None,
            &None
        ),
        Err(Ok(Error::InvalidFloorPrice))
    );
    // Floor strictly above total_amount rejected.
    let c2 = EscrowContractClient::new(&env, &env.register(EscrowContract, ()));
    assert_eq!(
        c2.try_initialize(
            &buyer,
            &coop,
            &wh,
            &tok,
            &make_terms(TOTAL_AMOUNT + 1, 0),
            &test_meta(&env),
            &None,
            &None
        ),
        Err(Ok(Error::InvalidFloorPrice))
    );
    // Floor == total_amount accepted, bounty == MAX_CALLER_BOUNTY_BPS accepted.
    let c3 = EscrowContractClient::new(&env, &env.register(EscrowContract, ()));
    assert!(c3
        .try_initialize(
            &buyer,
            &coop,
            &wh,
            &tok,
            &make_terms(TOTAL_AMOUNT, MAX_CALLER_BOUNTY_BPS),
            &test_meta(&env),
            &None,
            &None
        )
        .is_ok());
    // Bounty strictly above MAX_CALLER_BOUNTY_BPS rejected.
    let c4 = EscrowContractClient::new(&env, &env.register(EscrowContract, ()));
    assert_eq!(
        c4.try_initialize(
            &buyer,
            &coop,
            &wh,
            &tok,
            &make_terms(0, MAX_CALLER_BOUNTY_BPS + 1),
            &test_meta(&env),
            &None,
            &None
        ),
        Err(Ok(Error::InvalidCallerBounty))
    );
}

#[test]
fn draft_expiry_boundaries_and_view() {
    let f = setup(TOTAL_AMOUNT, 0, 0, 500, None);
    let view = f.contract.get_commitment_view();
    assert_eq!(view.terms.draft_expiry_secs, 500);
    assert_eq!(f.contract.get_commitment().draft_deadline, 1_500);

    // At exact deadline: cannot expire_draft, CAN still lock.
    f.env.ledger().set_timestamp(1_500);
    assert_eq!(
        f.contract.try_expire_draft(),
        Err(Ok(Error::DraftNotExpired))
    );
    let actions_at = f.contract.available_actions();
    assert!(actions_at
        .iter()
        .any(|a| a.function == symbol_short!("lock")));
    assert!(!actions_at
        .iter()
        .any(|a| a.function == Symbol::new(&f.env, "expire_draft")));

    // Strictly past deadline: lock rejected with DraftExpired, expire_draft succeeds.
    f.env.ledger().set_timestamp(1_501);
    assert_eq!(f.contract.try_lock(), Err(Ok(Error::DraftExpired)));
    let actions_past = f.contract.available_actions();
    assert!(actions_past
        .iter()
        .any(|a| a.function == Symbol::new(&f.env, "expire_draft")));
    f.contract.expire_draft();
    assert_eq!(f.contract.get_status(), Status::Cancelled);

    // Zero draft_expiry_secs rejects expire_draft with DraftExpiryNotSet.
    let f2 = setup(TOTAL_AMOUNT, 0, 0, 0, None);
    advance(&f2, 10_000);
    assert_eq!(
        f2.contract.try_expire_draft(),
        Err(Ok(Error::DraftExpiryNotSet))
    );
    f2.contract.lock();
    assert_eq!(f2.contract.get_status(), Status::Locked);
}

#[test]
fn cancel_with_unwind_variants_validation_and_get_unwind_terms() {
    // 1. RepaidByDate validation (ts <= now rejected, ts > now accepted).
    let f = setup(TOTAL_AMOUNT, 0, 0, 0, None);
    assert_eq!(f.contract.get_unwind_terms(), None);
    f.contract.lock();
    f.contract.release_advance_1();
    f.contract.claim_advance_1();

    let now = f.env.ledger().timestamp();
    assert_eq!(
        f.contract
            .try_cancel_with_unwind(&UnwindTerms::RepaidByDate(now)),
        Err(Ok(Error::InvalidUnwindTerms))
    );
    assert_eq!(
        f.contract
            .try_cancel_with_unwind(&UnwindTerms::OffsetAgainstSuccessor(
                f.contract.address.clone()
            )),
        Err(Ok(Error::InvalidUnwindTerms))
    );

    let buyer_before = f.token.balance(&f.buyer);
    let terms = UnwindTerms::RepaidByDate(now + 10_000);
    f.contract.cancel_with_unwind(&terms);
    assert_eq!(f.contract.get_status(), Status::Cancelled);
    assert_eq!(f.contract.get_unwind_terms(), Some(terms));
    assert_eq!(f.token.balance(&f.buyer) - buyer_before, 150_000);
    assert_eq!(f.token.balance(&f.contract.address), 0);

    // 2. OffsetAgainstSuccessor with distinct contract address in Draft (zero balance).
    let f2 = setup(TOTAL_AMOUNT, 0, 0, 0, None);
    let succ = Address::generate(&f2.env);
    f2.contract
        .cancel_with_unwind(&UnwindTerms::OffsetAgainstSuccessor(succ.clone()));
    assert_eq!(
        f2.contract.get_unwind_terms(),
        Some(UnwindTerms::OffsetAgainstSuccessor(succ))
    );
}

#[test]
fn caller_bounty_remainder_and_delivery_expiry_conservation() {
    // Use non-multiple of 10_000 (1_000_345) so both (balance / 10_000) and (balance % 10_000) terms matter.
    let f = setup(1_000_345, 0, 75, 0, None);
    f.contract.lock();
    f.contract.release_advance_1();
    f.contract.mark_checkpoint();
    f.contract.release_advance_2();
    f.contract.ready_for_delivery();
    advance(&f, REMAINDER_WINDOW + 1);

    // Self-contract rejected as bounty recipient.
    assert_eq!(
        f.contract
            .try_expire_remainder_with_bounty(&f.contract.address),
        Err(Ok(Error::InvalidBountyRecipient))
    );

    let escrowed = f.token.balance(&f.contract.address);
    let expected_bounty = (escrowed / 10_000) * 75 + (escrowed % 10_000) * 75 / 10_000;
    assert!(expected_bounty > 0);
    f.contract.expire_remainder_with_bounty(&f.keeper);
    assert_eq!(f.contract.get_status(), Status::Defaulted);
    assert_eq!(f.token.balance(&f.keeper), expected_bounty);
    assert_eq!(f.token.balance(&f.coop), escrowed - expected_bounty);
    assert_eq!(f.token.balance(&f.contract.address), 0);

    // Delivery grace expiry with bounty.
    let f2 = setup(1_000_345, 0, 50, 0, None);
    f2.contract.lock();
    advance(&f2, DELIVERY_WINDOW + REMAINDER_WINDOW + 1);
    let esc2 = f2.token.balance(&f2.contract.address);
    let b2 = (esc2 / 10_000) * 50 + (esc2 % 10_000) * 50 / 10_000;
    let buyer_before = f2.token.balance(&f2.buyer);
    f2.contract.expire_delivery_with_bounty(&f2.keeper);
    assert_eq!(f2.contract.get_status(), Status::Forfeited);
    assert_eq!(f2.token.balance(&f2.keeper), b2);
    assert_eq!(f2.token.balance(&f2.buyer) - buyer_before, esc2 - b2);
}

#[test]
fn floor_price_topup_on_confirm_claim_reclaim_and_fx() {
    // 1. Floor top-up opened on confirm_delivery (grade 2 = 50% -> 500k, floor = 900*1000 = 900k).
    // Buyer reclaimed adv1 (150k), coop claimed adv2 (150k), remainder 700k funded -> escrow = 700k.
    // Floor owed = 900k - 150k = 750k -> top-up = 50k.
    let f = setup(TOTAL_AMOUNT, 900, 50, 0, None);
    f.contract.lock();
    f.contract.release_advance_1();
    advance(&f, WINDOW + 1);
    f.contract.reclaim_advance_1();
    f.contract.mark_checkpoint();
    f.contract.release_advance_2();
    f.contract.claim_advance_2();
    f.contract.ready_for_delivery();
    f.contract.fund_remainder();
    f.contract.confirm_delivery(&CONTRACTED_QTY, &2);

    let c = f.contract.get_commitment();
    assert_eq!(c.floor_topup_amount, 50_000);
    assert!(!c.floor_topup_funded);
    // Cannot settle while floor top-up is unfunded.
    assert_eq!(f.contract.try_settle(), Err(Ok(Error::FloorTopupUnfunded)));
    // Available actions advertise fund_floor_topup.
    assert!(f
        .contract
        .available_actions()
        .iter()
        .any(|a| a.function == Symbol::new(&f.env, "fund_floor_topup")));

    // Fund at exact deadline (inclusive), then settle.
    f.env.ledger().set_timestamp(c.floor_topup_deadline);
    f.contract.fund_floor_topup();
    assert!(f.contract.get_commitment().floor_topup_funded);
    f.contract.settle();
    assert_eq!(f.contract.get_status(), Status::Settled);
    assert_eq!(f.token.balance(&f.coop), 900_000);

    // 2. Floor top-up opened lazily when last tranche is reclaimed AFTER confirm_delivery.
    let f2 = setup(TOTAL_AMOUNT, 900, 50, 0, None);
    f2.contract.lock();
    f2.contract.release_advance_1();
    f2.contract.mark_checkpoint();
    f2.contract.release_advance_2();
    f2.contract.claim_advance_2();
    f2.contract.ready_for_delivery();
    f2.contract.fund_remainder();
    // Confirm delivery while adv1 is still open -> floor top-up deferred until tranches resolve.
    f2.contract.confirm_delivery(&CONTRACTED_QTY, &2);
    assert_eq!(f2.contract.get_commitment().floor_topup_amount, 0);
    advance(&f2, WINDOW + 1);
    f2.contract.reclaim_advance_1();
    assert_eq!(f2.contract.get_commitment().floor_topup_amount, 50_000);
    // Expire floor top-up past deadline with bounty.
    let dl = f2.contract.get_commitment().floor_topup_deadline;
    f2.env.ledger().set_timestamp(dl + 1);
    assert_eq!(
        f2.contract.try_fund_floor_topup(),
        Err(Ok(Error::FloorTopupWindowPassed))
    );
    f2.contract
        .expire_floor_topup_window(&Some(f2.keeper.clone()));
    assert_eq!(f2.contract.get_status(), Status::Defaulted);
    assert!(f2.token.balance(&f2.keeper) > 0);

    // 3. Floor top-up opened lazily when last tranche is claimed AFTER confirm_delivery.
    let f3 = setup(TOTAL_AMOUNT, 900, 0, 0, None);
    f3.contract.lock();
    f3.contract.release_advance_1();
    advance(&f3, WINDOW + 1);
    f3.contract.reclaim_advance_1();
    f3.contract.mark_checkpoint();
    f3.contract.release_advance_2();
    f3.contract.ready_for_delivery();
    f3.contract.fund_remainder();
    f3.contract.confirm_delivery(&CONTRACTED_QTY, &2);
    assert_eq!(f3.contract.get_commitment().floor_topup_amount, 0);
    f3.contract.claim_advance_2();
    assert_eq!(f3.contract.get_commitment().floor_topup_amount, 50_000);

    // 4. Oracle FX deal with floor price & expire_fx_shortfall_with_bounty.
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);
    let oracle_id = env.register(MockOracle, ());
    let oracle = MockOracleClient::new(&env, &oracle_id);
    // Rate 0.50 (5_000_000 in 7 decimals) -> FX converted = 500_000, floor = 900_000.
    oracle.set_price(&5_000_000, &1_000);
    let buyer = Address::generate(&env);
    let coop = Address::generate(&env);
    let wh = Address::generate(&env);
    let keeper = Address::generate(&env);
    let tok_addr = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    token::StellarAssetClient::new(&env, &tok_addr).mint(&buyer, &(TOTAL_AMOUNT * 3));
    let cid = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &cid);
    let terms = CommitmentTerms {
        total_amount: TOTAL_AMOUNT,
        advance1_bps: 1_500,
        advance2_bps: 1_500,
        claim_window_secs: WINDOW,
        remainder_window_secs: REMAINDER_WINDOW,
        delivery_window_secs: DELIVERY_WINDOW,
        contracted_quantity: CONTRACTED_QTY,
        grade_price_bps: Vec::from_array(&env, GRADES),
        floor_price_per_unit: 900,
        caller_bounty_bps: 50,
        draft_expiry_secs: 0,
        payout_rung: harvestlock_escrow::PayoutRung::Transparent,
        coop_margin_bps: 0,
        wallet_rebind_cooldown_secs: 0,
        departed_member_policy: harvestlock_escrow::DepartedMemberPolicy::ToCooperative,
        member_claim_window_secs: 0,
        kyb_attestor: None,
        attestation_window_secs: 0,
        depeg_loss_bearer: harvestlock_escrow::DepegLossBearer::Cooperative,
        break_clause: Default::default(),
    };
    let oc = OracleConfig {
        oracle_contract: oracle_id,
        price_asset: Some(symbol_short!("USD")),
        stellar_asset: None,
        max_age_secs: 3_600,
        denominated_amount: TOTAL_AMOUNT,
        secondary_oracle: None,
        secondary_price_asset: None,
        secondary_stellar_asset: None,
        max_divergence_bps: None,
        twap_records: None,
        twap_window_secs: None,
        fx_floor: None,
        fx_cap: None,
    };
    contract.initialize(
        &buyer,
        &coop,
        &wh,
        &tok_addr,
        &terms,
        &test_meta(&env),
        &Some(oc),
        &None,
    );
    contract.lock();
    contract.release_advance_1();
    env.ledger().set_timestamp(1_000 + WINDOW + 1);
    contract.reclaim_advance_1();
    contract.mark_checkpoint();
    contract.release_advance_2();
    contract.claim_advance_2();
    contract.ready_for_delivery();
    contract.fund_remainder();
    contract.confirm_delivery(&CONTRACTED_QTY, &0);
    oracle.set_price(&5_000_000, &env.ledger().timestamp());
    contract.resolve_fx_shortfall();
    let fx_c = contract.get_commitment();
    assert_eq!(fx_c.fx_adjusted_total, 900_000);
    assert_eq!(fx_c.fx_shortfall_amount, 50_000);
    env.ledger().set_timestamp(fx_c.fx_shortfall_deadline + 1);
    contract.expire_fx_shortfall_with_bounty(&keeper);
    assert_eq!(contract.get_status(), Status::Defaulted);
    assert!(token::Client::new(&env, &tok_addr).balance(&keeper) > 0);
}
