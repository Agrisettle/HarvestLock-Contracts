//! #467 (consented migration) and #468 (versioned snapshot format).
//!
//! Fixtures under `tests/fixtures/snapshot_v1/` pin the version 1 wire format.
//! They are what a later WASM must still decode. Regenerate them with
//! `BLESS=1 cargo test --test migration`, and only for a deliberate format
//! change, which needs a new `SNAPSHOT_VERSION`.

mod common;

use common::*;
use harvestlock_escrow::{
    AllocationMember, ArbiterConfig, ArbitrationPhase, CommitmentSnapshot, Error, EscrowContract,
    EscrowContractClient, OracleConfig, Status, SNAPSHOT_VERSION,
};
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::xdr::{FromXdr, ToXdr};
use soroban_sdk::{Address, Bytes, BytesN, Env, Executable, IntoVal, Symbol, Vec};

fn successor<'a>(env: &Env) -> EscrowContractClient<'a> {
    EscrowContractClient::new(env, &env.register(EscrowContract, ()))
}

fn wasm_hash(address: &Address) -> BytesN<32> {
    match address.executable() {
        Some(Executable::Wasm(hash)) => hash,
        other => panic!("not a WASM contract: {other:?}"),
    }
}

fn migrate<'a>(s: &World) -> EscrowContractClient<'a> {
    let next = successor(&s.env);
    s.contract
        .migrate_to(&next.address, &wasm_hash(&next.address));
    next
}

fn member(env: &Env, seed: u32, share_bps: u32) -> AllocationMember {
    let mut hash = [0u8; 32];
    hash[..4].copy_from_slice(&seed.to_be_bytes());
    AllocationMember {
        member_hash: BytesN::from_array(env, &hash),
        share_bps,
    }
}

type Drive = fn(&World);

fn draft(_: &World) {}
fn locked(s: &World) {
    s.contract.lock();
}
fn advance1(s: &World) {
    locked(s);
    s.contract.release_advance_1();
}
fn checkpoint(s: &World) {
    advance1(s);
    s.contract.claim_advance_1();
    s.contract.mark_checkpoint();
}
fn advance2(s: &World) {
    checkpoint(s);
    s.contract.release_advance_2();
}
fn ready(s: &World) {
    advance2(s);
    s.contract.claim_advance_2();
    s.contract.ready_for_delivery();
}
fn funded(s: &World) {
    ready(s);
    s.contract.fund_remainder();
}
fn delivered(s: &World) {
    funded(s);
    s.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
}
fn disputed(s: &World) {
    checkpoint(s);
    s.contract.flag_dispute(
        &s.cooperative,
        &Some(7),
        &Some(BytesN::from_array(&s.env, &[9; 32])),
    );
}
fn settled(s: &World) {
    delivered(s);
    s.contract.settle();
}
fn cancelled(s: &World) {
    locked(s);
    s.contract.cancel();
}
fn defaulted(s: &World) {
    ready(s);
    s.advance(REMAINDER_WINDOW + 1);
    s.contract.expire_remainder_window();
}
fn forfeited(s: &World) {
    locked(s);
    s.advance(DELIVERY_WINDOW + 1);
    s.contract.reclaim_on_nondelivery();
}
fn split(s: &World) {
    disputed(s);
    s.contract.resolve_dispute_split(&5_000);
}

const LIVE: &[(&str, Drive, Status)] = &[
    ("draft", draft, Status::Draft),
    ("locked", locked, Status::Locked),
    ("advance1_released", advance1, Status::Advance1Released),
    ("checkpoint_passed", checkpoint, Status::CheckpointPassed),
    ("advance2_released", advance2, Status::Advance2Released),
    ("ready_for_delivery", ready, Status::ReadyForDelivery),
    ("remainder_funded", funded, Status::ReadyForDelivery),
    ("delivered", delivered, Status::Delivered),
    ("disputed", disputed, Status::Disputed),
];

const ENDED: &[(&str, Drive, Status)] = &[
    ("settled", settled, Status::Settled),
    ("cancelled", cancelled, Status::Cancelled),
    ("defaulted", defaulted, Status::Defaulted),
    ("forfeited", forfeited, Status::Forfeited),
    ("settled_by_split", split, Status::SettledBySplit),
];

fn assert_inert(s: &World) {
    let c = &s.contract;
    assert_eq!(c.get_status(), Status::Migrated);
    assert_eq!(s.token.balance(&c.address), 0);
    assert!(c.available_actions().is_empty());
    let next = successor(&s.env);
    let hash = wasm_hash(&next.address);
    assert!(c.try_lock().is_err());
    assert!(c.try_release_advance_1().is_err());
    assert!(c.try_claim_advance_1().is_err());
    assert!(c.try_reclaim_advance_1().is_err());
    assert!(c.try_claim_advance_2().is_err());
    assert!(c.try_reclaim_advance_2().is_err());
    assert!(c.try_mark_checkpoint().is_err());
    assert!(c.try_fund_remainder().is_err());
    assert!(c.try_confirm_delivery(&1, &0).is_err());
    assert!(c.try_settle().is_err());
    assert!(c.try_cancel().is_err());
    assert!(c.try_reassign_buyer(&next.address).is_err());
    assert!(c.try_flag_dispute(&s.buyer, &None, &None).is_err());
    assert!(c.try_resolve_dispute().is_err());
    assert!(c.try_export_snapshot().is_err());
    assert_eq!(
        c.try_migrate_to(&next.address, &hash),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn every_live_status_migrates_conserving_funds_and_leaving_the_old_instance_inert() {
    for (name, drive, status) in LIVE {
        let s = world(1_500, 1_500);
        drive(&s);
        assert_eq!(s.status(), *status, "{name}");
        let before = s.contract.export_snapshot();
        let held = s.token.balance(&s.contract.address);
        let parties = [&s.buyer, &s.cooperative, &s.warehouse].map(|p| s.token.balance(p));

        let next = migrate(&s);
        // Events describe the last invocation only, so read them first.
        let events = s.env.events().all();

        assert_eq!(next.export_snapshot(), before, "{name}");
        assert_eq!(s.token.balance(&next.address), held, "{name}");
        assert_eq!(
            parties,
            [&s.buyer, &s.cooperative, &s.warehouse].map(|p| s.token.balance(p)),
            "{name}: a party's balance moved"
        );
        // Both sides announce the move: the old instance's status change and
        // `migrated_out`, and the successor's `migrated_in`.
        assert!(
            events
                .filter_by_contract(&s.contract.address)
                .events()
                .len()
                >= 2,
            "{name}: the old instance emitted no migration events"
        );
        assert!(
            !events.filter_by_contract(&next.address).events().is_empty(),
            "{name}: the successor emitted no migration event"
        );
        assert_inert(&s);
    }
}

#[test]
fn a_migrated_deal_settles_with_the_same_payouts_as_an_unmigrated_one() {
    let finish = |s: &World, c: &EscrowContractClient| {
        c.claim_advance_2();
        c.ready_for_delivery();
        c.fund_remainder();
        c.confirm_delivery(&CONTRACTED_QUANTITY, &1);
        c.settle();
        (
            s.token.balance(&s.buyer),
            s.token.balance(&s.cooperative),
            s.token.balance(&c.address),
        )
    };
    let stayed = world(1_500, 1_500);
    advance2(&stayed);
    let expected = finish(&stayed, &stayed.contract);

    let moved = world(1_500, 1_500);
    advance2(&moved);
    let next = migrate(&moved);
    assert_eq!(finish(&moved, &next), expected);
}

#[test]
fn a_dispute_carries_over_and_is_resolved_on_the_successor() {
    let s = world(1_500, 1_500);
    disputed(&s);
    let evidence = s.contract.get_dispute_evidence();
    let next = migrate(&s);
    assert_eq!(next.get_status(), Status::Disputed);
    assert_eq!(next.get_dispute_evidence(), evidence);
    next.resolve_dispute();
    assert_eq!(next.get_status(), Status::CheckpointPassed);
}

#[test]
fn allocation_and_oracle_config_carry_over() {
    let s = world(1_500, 1_500);
    let mut members = Vec::new(&s.env);
    for i in 0..200 {
        members.push_back(member(&s.env, i, 50));
    }
    s.contract.set_allocation(&members);
    let next = migrate(&s);
    assert_eq!(next.get_allocation(), members);

    let s = world(1_500, 1_500);
    let oracle = OracleConfig {
        oracle_contract: Address::generate(&s.env),
        price_asset: Some(Symbol::new(&s.env, "NGN")),
        stellar_asset: None,
        max_age_secs: 300,
        denominated_amount: 500_000,
        secondary_oracle: None,
        secondary_price_asset: None,
        secondary_stellar_asset: None,
        max_divergence_bps: None,
        twap_records: None,
        twap_window_secs: None,
        fx_floor: None,
        fx_cap: None,
    };
    let mut snapshot = s.contract.export_snapshot();
    snapshot.oracle_config = Vec::from_array(&s.env, [oracle.clone()]);
    let first = successor(&s.env);
    first.import_snapshot(&s.buyer, &snapshot);
    let next = successor(&s.env);
    first.migrate_to(&next.address, &wasm_hash(&next.address));
    assert_eq!(next.get_oracle_config(), Some(oracle));
}

#[test]
fn an_accepted_arbitration_needs_the_arbiter_and_moves_with_its_bond() {
    let s = world(1_500, 1_500);
    let arbiter = Address::generate(&s.env);
    s.token_admin.mint(&arbiter, &1_000);
    s.token_admin.mint(&s.cooperative, &1_000);
    s.contract.configure_arbitration(&ArbiterConfig {
        arbiter: arbiter.clone(),
        fee_amount: 100,
        buyer_fee_bps: 0,
        bond_amount: 500,
        ruling_window_secs: 1_000,
    });
    disputed(&s);
    s.contract.fund_arbiter_fee(&s.cooperative);
    s.contract.accept_arbitration();
    let held = s.token.balance(&s.contract.address);

    let next = migrate(&s);
    let signers: std::vec::Vec<Address> = s.env.auths().into_iter().map(|a| a.0).collect();
    assert!(signers.contains(&arbiter));

    assert_eq!(s.token.balance(&next.address), held);
    assert_eq!(
        next.get_arbitration_state().phase,
        ArbitrationPhase::Accepted
    );
    assert_eq!(
        s.contract.get_arbitration_state().phase,
        ArbitrationPhase::None
    );
    next.arbiter_rule_split(&10_000);
    assert_eq!(next.get_status(), Status::SettledBySplit);
    assert_eq!(s.token.balance(&next.address), 0);
}

#[test]
fn migration_needs_all_three_parties_and_each_signs_the_target_and_hash() {
    let s = world(1_500, 1_500);
    locked(&s);
    let next = successor(&s.env);
    let hash = wasm_hash(&next.address);

    s.contract.migrate_to(&next.address, &hash);
    let auths = s.env.auths();
    for party in [&s.buyer, &s.cooperative, &s.warehouse] {
        assert!(auths.iter().any(|(signer, _)| signer == party));
    }

    // Any two of the three are not enough.
    for missing in 0..3 {
        let s = world(1_500, 1_500);
        locked(&s);
        let next = successor(&s.env);
        let hash = wasm_hash(&next.address);
        let invoke = MockAuthInvoke {
            contract: &s.contract.address,
            fn_name: "migrate_to",
            args: (next.address.clone(), hash.clone()).into_val(&s.env),
            sub_invokes: &[],
        };
        let parties = [&s.buyer, &s.cooperative, &s.warehouse];
        let auths: std::vec::Vec<MockAuth> = (0..3)
            .filter(|i| *i != missing)
            .map(|i| MockAuth {
                address: parties[i],
                invoke: &invoke,
            })
            .collect();
        assert!(s
            .contract
            .mock_auths(&auths)
            .try_migrate_to(&next.address, &hash)
            .is_err());
        assert_eq!(s.status(), Status::Locked);
    }
}

#[test]
fn a_bad_target_leaves_the_commitment_untouched() {
    let s = world(1_500, 1_500);
    locked(&s);
    let next = successor(&s.env);
    let hash = wasm_hash(&next.address);
    let held = s.token.balance(&s.contract.address);
    let invalid = Err(Ok(Error::InvalidMigrationTarget));

    assert_eq!(
        s.contract.try_migrate_to(&s.contract.address, &hash),
        invalid
    );
    assert_eq!(s.contract.try_migrate_to(&s.buyer, &hash), invalid);
    let other = BytesN::from_array(&s.env, &[3; 32]);
    assert_eq!(s.contract.try_migrate_to(&next.address, &other), invalid);

    // A successor somebody else initialized first is refused.
    let taken = world(1_500, 1_500);
    let squatted = successor(&taken.env);
    squatted.import_snapshot(&taken.buyer, &taken.contract.export_snapshot());
    locked(&taken);
    assert!(taken
        .contract
        .try_migrate_to(&squatted.address, &wasm_hash(&squatted.address))
        .is_err());
    assert_eq!(taken.status(), Status::Locked);
    assert!(taken.token.balance(&taken.contract.address) > 0);

    assert_eq!(s.status(), Status::Locked);
    assert_eq!(s.token.balance(&s.contract.address), held);
}

#[test]
fn an_ended_commitment_cannot_migrate() {
    for (name, drive, status) in ENDED {
        let s = world(1_500, 1_500);
        drive(&s);
        assert_eq!(s.status(), *status, "{name}");
        let next = successor(&s.env);
        assert_eq!(
            s.contract
                .try_migrate_to(&next.address, &wasm_hash(&next.address)),
            Err(Ok(Error::InvalidState)),
            "{name}"
        );
    }
}

#[test]
fn a_token_sent_to_the_successor_early_cannot_block_migration() {
    let s = world(1_500, 1_500);
    locked(&s);
    let next = successor(&s.env);
    s.token_admin.mint(&next.address, &1);
    s.contract
        .migrate_to(&next.address, &wasm_hash(&next.address));
    assert_eq!(s.token.balance(&next.address), s.bps(3_000) + 1);
}

#[test]
fn export_round_trips_through_import_for_every_status() {
    for (name, drive, status) in LIVE.iter().chain(ENDED) {
        let s = world(1_500, 1_500);
        drive(&s);
        let snapshot = s.contract.export_snapshot();
        assert_eq!(snapshot.version, SNAPSHOT_VERSION);
        assert_eq!(snapshot.commitment.status, *status, "{name}");

        let next = successor(&s.env);
        s.token_admin.mint(&next.address, &snapshot.escrow_balance);
        next.import_snapshot(&s.buyer, &snapshot);
        assert_eq!(next.export_snapshot(), snapshot, "{name}");
    }
}

type Mutation = fn(&mut CommitmentSnapshot);

#[test]
fn invalid_snapshots_are_rejected_with_specific_errors() {
    let cases: &[(&str, Drive, Mutation, Error)] = &[
        (
            "newer version",
            locked,
            |s| s.version = 2,
            Error::UnsupportedSnapshotVersion,
        ),
        (
            "version zero",
            locked,
            |s| s.version = 0,
            Error::UnsupportedSnapshotVersion,
        ),
        (
            "migrated status",
            locked,
            |s| s.commitment.status = Status::Migrated,
            Error::InvalidSnapshotStatus,
        ),
        (
            "disputed without deadline",
            disputed,
            |s| s.commitment.dispute_deadline = 0,
            Error::InvalidSnapshotStatus,
        ),
        (
            "disputed from draft",
            disputed,
            |s| s.commitment.dispute_pre_status = Status::Draft,
            Error::InvalidSnapshotStatus,
        ),
        (
            "stray pre-status",
            locked,
            |s| s.commitment.dispute_pre_status = Status::Locked,
            Error::InvalidSnapshotStatus,
        ),
        (
            "dispute count",
            locked,
            |s| s.commitment.dispute_count = 4,
            Error::InvalidSnapshotStatus,
        ),
        (
            "window not open",
            advance1,
            |s| s.commitment.advance1_deadline = 0,
            Error::InvalidSnapshotDeadline,
        ),
        (
            "window too early",
            locked,
            |s| s.commitment.advance2_deadline = 5,
            Error::InvalidSnapshotDeadline,
        ),
        (
            "remainder early",
            locked,
            |s| s.commitment.remainder_deadline = 5,
            Error::InvalidSnapshotDeadline,
        ),
        (
            "fx deadline",
            delivered,
            |s| s.commitment.fx_shortfall_deadline = 5,
            Error::InvalidSnapshotDeadline,
        ),
        (
            "claimed and expired",
            checkpoint,
            |s| s.commitment.advance1_expired = true,
            Error::InvalidSnapshotFlags,
        ),
        (
            "claimed unopened",
            locked,
            |s| s.commitment.advance1_claimed = true,
            Error::InvalidSnapshotFlags,
        ),
        (
            "delivered unfunded",
            delivered,
            |s| s.commitment.remainder_funded = false,
            Error::InvalidSnapshotFlags,
        ),
        (
            "early delivery data",
            locked,
            |s| s.commitment.settlement_bps = 1,
            Error::InvalidSnapshotFlags,
        ),
        (
            "grade out of range",
            delivered,
            |s| s.commitment.grade_index = 3,
            Error::InvalidSnapshotFlags,
        ),
        (
            "created in the future",
            locked,
            |s| {
                s.commitment.created_at = 10;
            },
            Error::InvalidSnapshotFlags,
        ),
        (
            "zero amount",
            locked,
            |s| s.commitment.total_amount = 0,
            Error::ZeroAmount,
        ),
        (
            "bps over 100%",
            locked,
            |s| s.commitment.advance1_bps = 9_000,
            Error::InvalidBps,
        ),
        (
            "no delivery window",
            locked,
            |s| s.commitment.delivery_deadline = s.commitment.created_at,
            Error::InvalidWindow,
        ),
        (
            "zero quantity",
            locked,
            |s| s.commitment.contracted_quantity = 0,
            Error::InvalidQuantity,
        ),
        (
            "negative balance",
            locked,
            |s| s.escrow_balance = -1,
            Error::InvalidSnapshotFlags,
        ),
        (
            "bond without acceptance",
            disputed,
            |s| s.arbitration.bond_held = 1,
            Error::InvalidSnapshotFlags,
        ),
        (
            "ruling deadline",
            disputed,
            |s| s.arbitration.ruling_deadline = 1,
            Error::InvalidSnapshotDeadline,
        ),
    ];
    for (name, drive, mutate, expected) in cases {
        let s = world(1_500, 1_500);
        drive(&s);
        let mut snapshot = s.contract.export_snapshot();
        mutate(&mut snapshot);
        let next = successor(&s.env);
        assert_eq!(
            next.try_import_snapshot(&s.buyer, &snapshot),
            Err(Ok(*expected)),
            "{name}"
        );
        assert_eq!(
            next.try_get_status(),
            Err(Ok(Error::NotInitialized)),
            "{name}"
        );
    }
}

#[test]
fn import_refuses_an_unfunded_instance_and_a_second_import() {
    let s = world(1_500, 1_500);
    locked(&s);
    let snapshot = s.contract.export_snapshot();
    let next = successor(&s.env);
    assert_eq!(
        next.try_import_snapshot(&s.buyer, &snapshot),
        Err(Ok(Error::MigrationBalanceMismatch))
    );
    s.token_admin.mint(&next.address, &snapshot.escrow_balance);
    next.import_snapshot(&s.buyer, &snapshot);
    assert_eq!(
        next.try_import_snapshot(&s.buyer, &snapshot),
        Err(Ok(Error::AlreadyInitialized))
    );
    assert_eq!(
        s.contract.try_import_snapshot(&s.buyer, &snapshot),
        Err(Ok(Error::AlreadyInitialized))
    );
}

fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/snapshot_v1")
        .join(format!("{name}.xdr.hex"))
}

fn to_hex(bytes: &Bytes) -> std::string::String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Cross-version import: bytes written by the build that introduced version 1
/// must still decode, and still import, on every later build.
#[test]
fn pinned_version_1_fixtures_still_decode_and_import() {
    let bless = std::env::var_os("BLESS").is_some();
    for (name, drive, status) in LIVE.iter().chain(ENDED) {
        let s = world(1_500, 1_500);
        drive(&s);
        if bless {
            let hex = to_hex(&s.contract.export_snapshot().to_xdr(&s.env));
            std::fs::create_dir_all(fixture_path(name).parent().unwrap()).unwrap();
            std::fs::write(fixture_path(name), hex + "\n").unwrap();
        }
        let hex = std::fs::read_to_string(fixture_path(name)).expect(name);
        let mut bytes = Bytes::new(&s.env);
        for i in (0..hex.trim().len()).step_by(2) {
            bytes.push_back(u8::from_str_radix(&hex.trim()[i..i + 2], 16).unwrap());
        }
        let mut snapshot = CommitmentSnapshot::from_xdr(&s.env, &bytes).expect(name);
        assert_eq!(snapshot.version, 1, "{name}");
        assert_eq!(snapshot.commitment.status, *status, "{name}");

        // The fixture's token lives in another environment; point it at a
        // real one so the import can check the balance.
        snapshot.commitment.token = s.token.address.clone();
        if s.env.ledger().timestamp() < snapshot.commitment.created_at {
            s.env.ledger().set_timestamp(snapshot.commitment.created_at);
        }
        let next = successor(&s.env);
        s.token_admin.mint(&next.address, &snapshot.escrow_balance);
        next.import_snapshot(&snapshot.commitment.buyer, &snapshot);
        assert_eq!(next.get_status(), *status, "{name}");
    }
}

/// Without `mock_all_auths`: each party signs exactly `migrate_to` with the
/// successor's `import_snapshot` beneath it, which is what a wallet is asked to
/// sign on chain.
#[test]
fn the_exact_signature_tree_a_wallet_signs_is_enough() {
    let s = world(1_500, 1_500);
    locked(&s);
    let next = successor(&s.env);
    let hash = wasm_hash(&next.address);
    let snapshot = s.contract.export_snapshot();

    let import = [MockAuthInvoke {
        contract: &next.address,
        fn_name: "import_snapshot",
        args: (s.contract.address.clone(), snapshot).into_val(&s.env),
        sub_invokes: &[],
    }];
    let invoke = MockAuthInvoke {
        contract: &s.contract.address,
        fn_name: "migrate_to",
        args: (next.address.clone(), hash.clone()).into_val(&s.env),
        sub_invokes: &import,
    };
    let auths = [&s.buyer, &s.cooperative, &s.warehouse].map(|address| MockAuth {
        address,
        invoke: &invoke,
    });
    s.contract
        .mock_auths(&auths)
        .migrate_to(&next.address, &hash);
    assert_eq!(next.get_status(), Status::Locked);
}
