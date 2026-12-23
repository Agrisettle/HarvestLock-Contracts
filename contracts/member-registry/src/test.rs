#![cfg(test)]
extern crate std;

use super::*;
use harvestlock_escrow::{EscrowContract, EscrowContractClient};
use soroban_sdk::testutils::Address as _;
use soroban_sdk::xdr::{Limits, ScVal, WriteXdr};
use soroban_sdk::{token, IntoVal, Symbol, TryFromVal, Val};

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn xdr<T: IntoVal<Env, Val>>(env: &Env, v: &T) -> std::vec::Vec<u8> {
    let val: Val = v.into_val(env);
    ScVal::try_from_val(env, &val)
        .unwrap()
        .to_xdr(Limits::none())
        .unwrap()
}

struct World<'a> {
    env: Env,
    registry: MemberRegistryContractClient<'a>,
    buyer: Address,
    cooperative: Address,
    warehouse: Address,
    token: Address,
}

fn world() -> World<'static> {
    let env = Env::default();
    env.mock_all_auths();
    let registry_id = env.register(MemberRegistryContract, ());
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    token::StellarAssetClient::new(&env, &token).mint(&buyer, &100_000_000i128);

    World {
        env,
        registry,
        buyer,
        cooperative,
        warehouse,
        token,
    }
}

/// A fresh initialized escrow, which is in `Draft` — a live, non-terminal
/// status.
fn escrow(w: &World) -> (Address, EscrowContractClient<'static>) {
    let id = w.env.register(EscrowContract, ());
    let client = EscrowContractClient::new(&w.env, &id);
    client.initialize(
        &w.buyer,
        &w.cooperative,
        &w.warehouse,
        &w.token,
        &harvestlock_escrow::CommitmentTerms {
            total_amount: 1_000_000,
            advance1_bps: 1_500,
            advance2_bps: 2_000,
            claim_window_secs: 7 * 24 * 60 * 60,
            remainder_window_secs: 7 * 24 * 60 * 60,
            delivery_window_secs: 120 * 24 * 60 * 60,
            contracted_quantity: 1_000,
            grade_price_bps: Vec::from_array(&w.env, [10_000u32, 9_000, 7_500]),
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
        &harvestlock_escrow::CommitmentMeta {
            crop: Symbol::new(&w.env, "MAIZE"),
            region: Symbol::new(&w.env, "KADUNA"),
            season: 2026,
            agreement_hash: BytesN::from_array(&w.env, &[7u8; 32]),
        },
        &None,
        &None,
    );
    (id, client)
}

/// The restated `Status` must encode exactly like the escrow's, or
/// `get_status` would decode into the wrong variant and a live commitment
/// could read as terminal.
#[test]
fn restated_status_encodes_identically_to_the_escrows() {
    let env = Env::default();
    let pairs = [
        (Status::Draft, harvestlock_escrow::Status::Draft),
        (Status::Locked, harvestlock_escrow::Status::Locked),
        (
            Status::Advance1Released,
            harvestlock_escrow::Status::Advance1Released,
        ),
        (
            Status::CheckpointPassed,
            harvestlock_escrow::Status::CheckpointPassed,
        ),
        (
            Status::Advance2Released,
            harvestlock_escrow::Status::Advance2Released,
        ),
        (
            Status::ReadyForDelivery,
            harvestlock_escrow::Status::ReadyForDelivery,
        ),
        (Status::Delivered, harvestlock_escrow::Status::Delivered),
        (Status::Settled, harvestlock_escrow::Status::Settled),
        (Status::Cancelled, harvestlock_escrow::Status::Cancelled),
        (Status::Defaulted, harvestlock_escrow::Status::Defaulted),
        (Status::Forfeited, harvestlock_escrow::Status::Forfeited),
        (Status::Disputed, harvestlock_escrow::Status::Disputed),
        (
            Status::SettledBySplit,
            harvestlock_escrow::Status::SettledBySplit,
        ),
    ];
    for (mine, theirs) in pairs {
        assert_eq!(
            xdr(&env, &mine),
            xdr(&env, &theirs),
            "restated {mine:?} must encode like the escrow's"
        );
    }
}

/// The headline requirement: the same member cannot be counted by two live
/// commitments at once, across two different escrow instances.
#[test]
fn double_registration_is_rejected_across_two_escrow_instances() {
    let w = world();
    let (first, _) = escrow(&w);
    let (second, _) = escrow(&w);
    let member = hash(&w.env, 1);

    w.registry.register(&first, &member);
    assert_eq!(w.registry.holder_of(&member), Some(first.clone()));
    assert!(w.registry.is_member_active(&member));

    assert_eq!(
        w.registry.try_register(&second, &member),
        Err(Ok(RegistryError::AlreadyActive))
    );
    // The first commitment keeps the member; a rejected registration changes
    // nothing.
    assert_eq!(w.registry.holder_of(&member), Some(first));

    // A different member in the second commitment is fine — the check is
    // per-member, not per-commitment.
    let other_member = hash(&w.env, 2);
    w.registry.register(&second, &other_member);
    assert_eq!(w.registry.holder_of(&other_member), Some(second));
}

/// Re-registering the same member against the same commitment is idempotent:
/// `set_allocation` is one-time, but a retried transaction must not fail.
#[test]
fn re_registering_the_same_commitment_is_idempotent() {
    let w = world();
    let (commitment, _) = escrow(&w);
    let member = hash(&w.env, 1);

    w.registry.register(&commitment, &member);
    w.registry.register(&commitment, &member);
    assert_eq!(w.registry.holder_of(&member), Some(commitment));
}

/// A batch either registers every member or none: a commitment cannot end up
/// with half its allocation counted.
#[test]
fn a_batch_with_one_conflict_registers_nothing() {
    let w = world();
    let (first, _) = escrow(&w);
    let (second, _) = escrow(&w);
    let contested = hash(&w.env, 5);
    w.registry.register(&first, &contested);

    let batch = Vec::from_array(
        &w.env,
        [hash(&w.env, 6), contested.clone(), hash(&w.env, 7)],
    );
    assert_eq!(
        w.registry.try_register_many(&second, &batch),
        Err(Ok(RegistryError::AlreadyActive))
    );

    // Not even the member listed before the conflict was kept.
    assert_eq!(w.registry.holder_of(&hash(&w.env, 6)), None);
    assert_eq!(w.registry.holder_of(&hash(&w.env, 7)), None);
    assert_eq!(w.registry.holder_of(&contested), Some(first));
}

#[test]
fn a_batch_over_the_cap_is_rejected() {
    let w = world();
    let (commitment, _) = escrow(&w);
    let mut batch = Vec::new(&w.env);
    for i in 0..=MAX_MEMBERS_PER_CALL {
        let mut bytes = [0u8; 32];
        bytes[..4].copy_from_slice(&i.to_be_bytes());
        batch.push_back(BytesN::from_array(&w.env, &bytes));
    }
    assert_eq!(batch.len(), MAX_MEMBERS_PER_CALL + 1);
    assert_eq!(
        w.registry.try_register_many(&commitment, &batch),
        Err(Ok(RegistryError::TooManyMembers))
    );
    assert_eq!(
        w.registry.try_release_many(&commitment, &batch),
        Err(Ok(RegistryError::TooManyMembers))
    );
}

#[test]
fn an_unknown_member_is_not_active() {
    let w = world();
    let member = hash(&w.env, 9);
    assert_eq!(w.registry.holder_of(&member), None);
    assert!(!w.registry.is_member_active(&member));
}

/// Releasing a member this commitment does not hold is an error, not a quiet
/// success — it would otherwise hide a wrong commitment address.
#[test]
fn releasing_a_member_you_do_not_hold_is_rejected() {
    let w = world();
    let (first, _) = escrow(&w);
    let (second, _) = escrow(&w);
    let member = hash(&w.env, 1);
    w.registry.register(&first, &member);

    assert_eq!(
        w.registry.try_release(&second, &member),
        Err(Ok(RegistryError::NotHolder))
    );
    assert_eq!(
        w.registry.try_release(&first, &hash(&w.env, 2)),
        Err(Ok(RegistryError::NotHolder))
    );
    assert_eq!(w.registry.holder_of(&member), Some(first));
}

/// A live commitment can release its own member, which frees the slot for
/// another commitment.
#[test]
fn releasing_frees_the_member_for_another_commitment() {
    let w = world();
    let (first, _) = escrow(&w);
    let (second, _) = escrow(&w);
    let member = hash(&w.env, 1);

    w.registry.register(&first, &member);
    w.registry.release(&first, &member);
    assert_eq!(w.registry.holder_of(&member), None);
    assert!(!w.registry.is_member_active(&member));

    w.registry.register(&second, &member);
    assert_eq!(w.registry.holder_of(&member), Some(second));
}

/// `release_many` skips what the commitment does not hold, so a crank can
/// re-run a page without tracking its own progress.
#[test]
fn release_many_skips_what_is_not_held_and_counts_what_it_removed() {
    let w = world();
    let (commitment, _) = escrow(&w);
    let mine = Vec::from_array(&w.env, [hash(&w.env, 1), hash(&w.env, 2)]);
    w.registry.register_many(&commitment, &mine);

    let page = Vec::from_array(&w.env, [hash(&w.env, 1), hash(&w.env, 2), hash(&w.env, 3)]);
    assert_eq!(w.registry.release_many(&commitment, &page), 2);
    // Re-running the same page removes nothing and does not fail.
    assert_eq!(w.registry.release_many(&commitment, &page), 0);
    assert_eq!(w.registry.holder_of(&hash(&w.env, 1)), None);
}

/// The two-party override: one side's consent is not enough, both together
/// are, and a commitment cannot name itself.
#[test]
fn the_multi_crop_override_needs_both_sides() {
    let w = world();
    let (maize, _) = escrow(&w);
    let (cassava, _) = escrow(&w);
    let member = hash(&w.env, 1);
    w.registry.register(&maize, &member);

    // One side only: still refused.
    w.registry.grant_override(&maize, &member, &cassava);
    assert!(!w.registry.override_is_mutual(&member, &maize, &cassava));
    assert_eq!(
        w.registry.try_register(&cassava, &member),
        Err(Ok(RegistryError::AlreadyActive))
    );

    // Both sides: the second commitment may now count the member too.
    w.registry.grant_override(&cassava, &member, &maize);
    assert!(w.registry.override_is_mutual(&member, &maize, &cassava));
    w.registry.register(&cassava, &member);
    assert_eq!(w.registry.holder_of(&member), Some(cassava.clone()));

    // The override is per member and per pair: another member of the same two
    // commitments is still exclusive.
    let other = hash(&w.env, 2);
    w.registry.register(&maize, &other);
    assert_eq!(
        w.registry.try_register(&cassava, &other),
        Err(Ok(RegistryError::AlreadyActive))
    );
}

#[test]
fn a_commitment_cannot_override_against_itself() {
    let w = world();
    let (commitment, _) = escrow(&w);
    let member = hash(&w.env, 1);
    assert_eq!(
        w.registry
            .try_grant_override(&commitment, &member, &commitment),
        Err(Ok(RegistryError::SelfOverride))
    );
}

/// A registration against an address that is not a reachable commitment fails
/// closed: the registry must never read "unreachable" as "free".
#[test]
fn an_unreachable_holder_blocks_rather_than_frees() {
    let w = world();
    let (real, _) = escrow(&w);
    let member = hash(&w.env, 1);

    // Hold the slot with an address that answers no `get_status` at all.
    let ghost = Address::generate(&w.env);
    w.registry.register(&ghost, &member);

    assert_eq!(
        w.registry.try_register(&real, &member),
        Err(Ok(RegistryError::HolderUnreachable))
    );
    assert!(
        w.registry.is_member_active(&member),
        "an unreachable holder must read as active"
    );
    // Third-party cleanup also fails closed: it cannot prove the holder is
    // finished, so it must not reclaim the slot.
    let page = Vec::from_array(&w.env, [member.clone()]);
    assert_eq!(
        w.registry.try_release_terminal(&ghost, &page),
        Err(Ok(RegistryError::HolderUnreachable))
    );
}

// ---------- #391: the escrow reporting to the registry ----------

use harvestlock_escrow::testutils::{advance_time, world_in, World as EscrowWorld};
use harvestlock_escrow::{AllocationMember, Error as EscrowError, Status as EscrowStatus};

/// Two escrow commitments and a registry in one environment.
fn two_commitments(env: &Env) -> (Address, EscrowWorld, EscrowWorld) {
    let registry_id = env.register(MemberRegistryContract, ());
    let buyer = Address::generate(env);
    let cooperative_a = Address::generate(env);
    let cooperative_b = Address::generate(env);
    let warehouse = Address::generate(env);
    let a = world_in(
        env,
        buyer.clone(),
        cooperative_a,
        warehouse.clone(),
        1_500,
        2_000,
        7 * 24 * 60 * 60,
    );
    let b = world_in(
        env,
        buyer,
        cooperative_b,
        warehouse,
        1_500,
        2_000,
        7 * 24 * 60 * 60,
    );
    (registry_id, a, b)
}

fn allocation(env: &Env, hashes: &[u8]) -> Vec<AllocationMember> {
    let mut members = Vec::new(env);
    let share = 10_000 / hashes.len() as u32;
    for n in hashes {
        members.push_back(AllocationMember {
            member_hash: hash(env, *n),
            share_bps: share,
        });
    }
    members
}

/// With a registry configured, recording the allocation claims every member
/// against it.
#[test]
fn set_allocation_registers_every_member() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, _) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    a.contract.set_member_registry(&registry_id);
    assert_eq!(a.contract.get_member_registry(), Some(registry_id.clone()));
    a.contract.set_allocation(&allocation(&env, &[1, 2, 3]));

    for n in [1u8, 2, 3] {
        assert_eq!(
            registry.holder_of(&hash(&env, n)),
            Some(a.contract.address.clone()),
            "member {n} must be claimed by the commitment that recorded it"
        );
        assert!(registry.is_member_active(&hash(&env, n)));
    }
}

/// The cross-contract check PRD §16.3 asks for: a second live commitment
/// cannot record an allocation containing a member the first already counts.
#[test]
fn a_second_commitment_cannot_claim_a_member_already_counted() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, b) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    a.contract.set_member_registry(&registry_id);
    b.contract.set_member_registry(&registry_id);
    a.contract.set_allocation(&allocation(&env, &[1, 2]));

    // Member 2 overlaps, so the whole allocation is refused.
    assert_eq!(
        b.contract.try_set_allocation(&allocation(&env, &[2, 3])),
        Err(Ok(EscrowError::MemberAlreadyCommitted))
    );
    // Nothing was recorded, in either contract.
    assert_eq!(
        b.contract.try_get_allocation(),
        Err(Ok(EscrowError::AllocationNotSet))
    );
    assert_eq!(registry.holder_of(&hash(&env, 3)), None);
    assert_eq!(
        registry.holder_of(&hash(&env, 2)),
        Some(a.contract.address.clone())
    );

    // A disjoint allocation goes through.
    b.contract.set_allocation(&allocation(&env, &[3, 4]));
    assert_eq!(b.contract.get_allocation().len(), 2);
    assert_eq!(registry.holder_of(&hash(&env, 3)), Some(b.contract.address));
}

/// A commitment with no registry configured behaves exactly as before: the
/// allocation is recorded and nothing is claimed anywhere.
#[test]
fn a_commitment_without_a_registry_is_unchanged() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, b) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    assert_eq!(a.contract.get_member_registry(), None);
    a.contract.set_allocation(&allocation(&env, &[1, 2]));
    assert_eq!(a.contract.get_allocation().len(), 2);
    assert_eq!(registry.holder_of(&hash(&env, 1)), None);

    // And the same members are free for another registry-less commitment —
    // opting out means opting out of the check, which is the Rung 1 default.
    b.contract.set_allocation(&allocation(&env, &[1, 2]));
    assert_eq!(b.contract.get_allocation().len(), 2);
}

/// The registry is immutable once agreed, and `Draft` only.
#[test]
fn the_registry_is_set_once_in_draft() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, _) = two_commitments(&env);

    a.contract.set_member_registry(&registry_id);
    assert_eq!(
        a.contract.try_set_member_registry(&registry_id),
        Err(Ok(EscrowError::MemberRegistryAlreadySet))
    );

    // Past Draft it cannot be configured at all.
    let env2 = Env::default();
    env2.mock_all_auths();
    let (registry2, c, _) = two_commitments(&env2);
    c.contract.lock();
    assert_eq!(c.contract.get_status(), EscrowStatus::Locked);
    assert_eq!(
        c.contract.try_set_member_registry(&registry2),
        Err(Ok(EscrowError::InvalidState))
    );
}

/// The two-party override admits a genuinely multi-crop member, and needs
/// both cooperatives to have consented.
#[test]
fn the_multi_crop_override_lets_two_commitments_share_a_member() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, maize, cassava) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);
    let member = hash(&env, 1);

    maize.contract.set_member_registry(&registry_id);
    cassava.contract.set_member_registry(&registry_id);
    maize.contract.set_allocation(&allocation(&env, &[1, 2]));

    // One side's consent is not enough.
    maize
        .contract
        .consent_multi_commitment(&member, &cassava.contract.address);
    assert_eq!(
        cassava
            .contract
            .try_set_allocation(&allocation(&env, &[1, 3])),
        Err(Ok(EscrowError::MemberAlreadyCommitted))
    );

    // With both halves granted, the shared member is admitted.
    cassava
        .contract
        .consent_multi_commitment(&member, &maize.contract.address);
    assert!(registry.override_is_mutual(
        &member,
        &maize.contract.address,
        &cassava.contract.address
    ));
    cassava.contract.set_allocation(&allocation(&env, &[1, 3]));
    assert_eq!(cassava.contract.get_allocation().len(), 2);
}

#[test]
fn consent_needs_a_registry_to_be_configured() {
    let env = Env::default();
    env.mock_all_auths();
    let (_, a, b) = two_commitments(&env);
    assert_eq!(
        a.contract
            .try_consent_multi_commitment(&hash(&env, 1), &b.contract.address),
        Err(Ok(EscrowError::MemberRegistryNotSet))
    );
}

/// Drive a commitment to one terminal status. Each arm is the shortest path
/// the lifecycle allows to that end state.
fn drive_to_terminal(s: &EscrowWorld, target: EscrowStatus) {
    match target {
        EscrowStatus::Settled => {
            s.contract.lock();
            s.contract.release_advance_1();
            s.contract.claim_advance_1();
            s.contract.mark_checkpoint();
            s.contract.release_advance_2();
            s.contract.claim_advance_2();
            s.contract.ready_for_delivery();
            s.contract.fund_remainder();
            s.contract.confirm_delivery(&1_000, &0);
            s.contract.settle();
        }
        EscrowStatus::Cancelled => {
            s.contract.cancel();
        }
        EscrowStatus::Forfeited => {
            s.contract.lock();
            advance_time(s, 121 * 24 * 60 * 60);
            s.contract.reclaim_on_nondelivery();
        }
        other => panic!("unsupported terminal target {other:?}"),
    }
    assert_eq!(s.contract.get_status(), target);
}

/// Release works from every terminal path, and only from a terminal one.
#[test]
fn members_are_releasable_on_every_terminal_path() {
    for target in [
        EscrowStatus::Settled,
        EscrowStatus::Cancelled,
        EscrowStatus::Forfeited,
    ] {
        let env = Env::default();
        env.mock_all_auths();
        let (registry_id, a, _) = two_commitments(&env);
        let registry = MemberRegistryContractClient::new(&env, &registry_id);

        a.contract.set_member_registry(&registry_id);
        a.contract.set_allocation(&allocation(&env, &[1, 2, 3]));

        // A live commitment keeps its members.
        assert_eq!(
            a.contract.try_release_members(&0, &10),
            Err(Ok(EscrowError::MemberReleaseNotTerminal)),
            "{target:?}: a live commitment must not release"
        );

        drive_to_terminal(&a, target);

        assert_eq!(
            a.contract.release_members(&0, &10),
            3,
            "{target:?}: every member should be released"
        );
        for n in [1u8, 2, 3] {
            assert_eq!(
                registry.holder_of(&hash(&env, n)),
                None,
                "{target:?}: member {n} should be free"
            );
        }

        // Re-running the page is harmless.
        assert_eq!(a.contract.release_members(&0, &10), 0);
    }
}

#[test]
fn report_terminal_accepts_terminal_escrows_and_rejects_live_ones() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, _) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    registry.register_escrow(&a.contract.address);
    assert_eq!(
        registry.try_report_terminal(&a.contract.address, &Status::Draft),
        Err(Ok(RegistryError::HolderStillLive))
    );

    drive_to_terminal(&a, EscrowStatus::Settled);
    assert_eq!(
        registry.report_terminal(&a.contract.address, &Status::Settled),
        ()
    );
}

/// A missed release is not a stuck member: the registry treats a slot held by
/// a terminal commitment as free, so the next commitment takes it over.
#[test]
fn a_terminal_commitment_does_not_block_the_next_one() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, b) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    a.contract.set_member_registry(&registry_id);
    b.contract.set_member_registry(&registry_id);
    a.contract.set_allocation(&allocation(&env, &[1, 2]));

    // Settle without ever calling release_members.
    drive_to_terminal(&a, EscrowStatus::Settled);
    assert!(
        !registry.is_member_active(&hash(&env, 1)),
        "a settled commitment counts nobody"
    );

    // The next season's commitment claims the same members with no cleanup.
    b.contract.set_allocation(&allocation(&env, &[1, 2]));
    assert_eq!(
        registry.holder_of(&hash(&env, 1)),
        Some(b.contract.address.clone())
    );
}

/// Release pages, so a 200-member allocation never needs one oversized call.
#[test]
fn release_is_paged() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, _) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    a.contract.set_member_registry(&registry_id);
    a.contract
        .set_allocation(&allocation(&env, &[1, 2, 3, 4, 5]));
    drive_to_terminal(&a, EscrowStatus::Cancelled);

    assert_eq!(a.contract.release_members(&0, &2), 2);
    assert_eq!(registry.holder_of(&hash(&env, 1)), None);
    assert_eq!(
        registry.holder_of(&hash(&env, 3)),
        Some(a.contract.address.clone())
    );
    assert_eq!(a.contract.release_members(&2, &2), 2);
    assert_eq!(a.contract.release_members(&4, &2), 1);
    // Past the end is empty, not an error.
    assert_eq!(a.contract.release_members(&5, &2), 0);
    assert_eq!(a.contract.release_members(&99, &2), 0);
}

/// Third-party cleanup after a commitment that settled without releasing:
/// anybody may reclaim the entries, but only once it is really finished.
#[test]
fn release_terminal_is_permissionless_cleanup_after_settlement() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, _) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);

    a.contract.set_member_registry(&registry_id);
    a.contract.set_allocation(&allocation(&env, &[1, 2]));
    let page = Vec::from_array(&env, [hash(&env, 1), hash(&env, 2)]);

    // While the commitment is live nobody else may reclaim its entries.
    assert_eq!(
        registry.try_release_terminal(&a.contract.address, &page),
        Err(Ok(RegistryError::HolderStillLive))
    );

    drive_to_terminal(&a, EscrowStatus::Settled);

    // Settled: the crank reclaims both entries without the commitment's help.
    assert_eq!(registry.release_terminal(&a.contract.address, &page), 2);
    assert_eq!(registry.holder_of(&hash(&env, 1)), None);
    // Re-running is harmless.
    assert_eq!(registry.release_terminal(&a.contract.address, &page), 0);
}

/// #380: a joint amendment moves the registrations with the list — members it
/// drops are released, members it adds are registered with the same
/// uniqueness check as `set_allocation`, and a refused amendment changes
/// nothing in either contract.
#[test]
fn an_amendment_moves_registrations_with_the_list() {
    let env = Env::default();
    env.mock_all_auths();
    let (registry_id, a, b) = two_commitments(&env);
    let registry = MemberRegistryContractClient::new(&env, &registry_id);
    a.contract.set_member_registry(&registry_id);
    b.contract.set_member_registry(&registry_id);
    a.contract.set_allocation(&allocation(&env, &[1, 2]));
    b.contract.set_allocation(&allocation(&env, &[3]));

    // Member 3 is counted by `b`: the amendment is refused whole.
    assert_eq!(
        a.contract
            .try_amend_allocation(&allocation(&env, &[1, 3]), &None),
        Err(Ok(EscrowError::MemberAlreadyCommitted))
    );
    assert_eq!(
        registry.holder_of(&hash(&env, 2)),
        Some(a.contract.address.clone())
    );
    assert_eq!(a.contract.get_allocation_version(), 1);

    // Member 2 leaves the list and member 4 joins it.
    assert_eq!(
        a.contract
            .amend_allocation(&allocation(&env, &[1, 4]), &None),
        2
    );
    assert_eq!(
        registry.holder_of(&hash(&env, 1)),
        Some(a.contract.address.clone())
    );
    assert_eq!(registry.holder_of(&hash(&env, 2)), None);
    assert_eq!(
        registry.holder_of(&hash(&env, 4)),
        Some(a.contract.address.clone())
    );
    // The released member is free for another commitment.
    b.contract.amend_allocation(&allocation(&env, &[2]), &None);
    assert_eq!(registry.holder_of(&hash(&env, 2)), Some(b.contract.address));
    assert_eq!(registry.holder_of(&hash(&env, 3)), None);
}
