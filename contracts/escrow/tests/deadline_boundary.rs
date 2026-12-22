//! #111 — exact deadline-boundary coverage for `advance1_deadline` /
//! `advance2_deadline`.
//!
//! The question this suite answers: when the ledger timestamp is *exactly*
//! equal to a tranche's deadline — not one second either side — which party
//! is allowed to act?
//!
//! **Actual operators in `lib.rs` (confirmed by reading the code, not
//! assumed):**
//!
//! - `claim_tranche` (reached via `claim_advance_1`/`claim_advance_2`):
//!   `if env.ledger().timestamp() > Self::tranche_deadline(&c, t) { Err(ClaimWindowPassed) }`
//!   → claiming is **inclusive** of the deadline instant.
//! - `reclaim_tranche` (reached via `reclaim_advance_1`/`reclaim_advance_2`):
//!   `if env.ledger().timestamp() <= Self::tranche_deadline(&c, t) { Err(ClaimWindowNotPassed) }`
//!   → reclaiming is **exclusive** of the deadline instant (earliest success
//!   is `deadline + 1`).
//!
//! The two guards are exact logical complements, so at every single ledger
//! timestamp exactly one of the two is available and neither is ever
//! simultaneously available or simultaneously blocked. There is no
//! off-by-one window where both are rejected (a deadlock) and no instant
//! where both are accepted (a double-spend of the tranche).
//!
//! Same shape, for reference, on the other deadline guards in this contract
//! (`fund_remainder` `>`, `expire_remainder_window` `<=`,
//! `reclaim_on_nondelivery` `<=`, `fund_fx_shortfall` `>`,
//! `expire_fx_shortfall_window` `<=`, `expire_dispute_window` `<=`) — each
//! pair is complementary. Only the advance-tranche pair is pinned here, per
//! the issue's scope.

#[path = "common/mod.rs"]
mod common;

use common::world;
use harvestlock_escrow::{DisputeEscalated, DisputeReason, Error, RulingOutcome, Status};
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{Address, Event as _};

// ---------- tranche 1, the exact boundary ----------

#[test]
fn claim_advance_1_exactly_at_deadline_succeeds() {
    let s = world(1_500, 2_000);
    let deadline = s.locked_tranche1_open();
    assert_eq!(
        deadline,
        common::WINDOW,
        "deadline == release time + window"
    );

    s.set_time(deadline); // now == advance1_deadline, exactly
    assert_eq!(s.now(), s.contract.get_commitment().advance1_deadline);

    s.contract.claim_advance_1();
    assert!(s.contract.get_commitment().advance1_claimed);
    assert_eq!(s.token.balance(&s.cooperative), s.bps(1_500));
    assert_eq!(s.token.balance(&s.buyer), s.total_amount - s.bps(3_500));
}

#[test]
fn claim_advance_1_exactly_one_tick_past_deadline_is_rejected() {
    let s = world(1_500, 2_000);
    let deadline = s.locked_tranche1_open();

    s.set_time(deadline + 1);
    assert_eq!(
        s.contract.try_claim_advance_1(),
        Err(Ok(Error::ClaimWindowPassed))
    );
    // Rejection must not resolve the tranche: no side effects landed.
    let c = s.contract.get_commitment();
    assert!(!c.advance1_claimed && !c.advance1_expired);
    assert_eq!(s.status(), Status::Advance1Released);
}

#[test]
fn reclaim_advance_1_exactly_at_deadline_is_rejected() {
    let s = world(1_500, 2_000);
    let deadline = s.locked_tranche1_open();

    s.set_time(deadline); // the instant *before* the window is considered passed
    assert_eq!(
        s.contract.try_reclaim_advance_1(),
        Err(Ok(Error::ClaimWindowNotPassed))
    );
    assert_eq!(s.token.balance(&s.buyer), s.total_amount - s.bps(3_500));
}

#[test]
fn reclaim_advance_1_exactly_one_tick_past_deadline_succeeds() {
    let s = world(1_500, 2_000);
    let deadline = s.locked_tranche1_open();

    s.set_time(deadline + 1);
    s.contract.reclaim_advance_1();

    let c = s.contract.get_commitment();
    assert!(c.advance1_expired && !c.advance1_claimed);
    assert_eq!(
        s.token.balance(&s.buyer),
        s.total_amount - s.bps(3_500) + s.bps(1_500)
    );
    assert_eq!(s.token.balance(&s.cooperative), 0);
}

// ---------- tranche 2, the exact boundary ----------

#[test]
fn claim_advance_2_exactly_at_deadline_succeeds() {
    let s = world(1_500, 2_000);
    let deadline = s.tranche2_open();
    assert_eq!(deadline, common::WINDOW);

    s.set_time(deadline);
    assert_eq!(s.now(), s.contract.get_commitment().advance2_deadline);

    s.contract.claim_advance_2();
    assert!(s.contract.get_commitment().advance2_claimed);
    assert_eq!(s.token.balance(&s.cooperative), s.bps(2_000));
}

#[test]
fn claim_advance_2_exactly_one_tick_past_deadline_is_rejected() {
    let s = world(1_500, 2_000);
    let deadline = s.tranche2_open();

    s.set_time(deadline + 1);
    assert_eq!(
        s.contract.try_claim_advance_2(),
        Err(Ok(Error::ClaimWindowPassed))
    );
    let c = s.contract.get_commitment();
    assert!(!c.advance2_claimed && !c.advance2_expired);
}

#[test]
fn reclaim_advance_2_exactly_at_deadline_is_rejected() {
    let s = world(1_500, 2_000);
    let deadline = s.tranche2_open();

    s.set_time(deadline);
    assert_eq!(
        s.contract.try_reclaim_advance_2(),
        Err(Ok(Error::ClaimWindowNotPassed))
    );
}

#[test]
fn reclaim_advance_2_exactly_one_tick_past_deadline_succeeds() {
    let s = world(1_500, 2_000);
    let deadline = s.tranche2_open();

    s.set_time(deadline + 1);
    s.contract.reclaim_advance_2();

    let c = s.contract.get_commitment();
    assert!(c.advance2_expired && !c.advance2_claimed);
    assert_eq!(
        s.token.balance(&s.buyer),
        s.total_amount - s.bps(3_500) + s.bps(2_000)
    );
}

// ---------- the boundary as a partition ----------

/// Both sides of the boundary, in one test, against the *same* deadline
/// value: at `D` only the cooperative's claim is available; at `D + 1` only
/// the buyer's reclaim is. This is the property no clearly-before /
/// clearly-after test can prove on its own.
#[test]
fn advance1_deadline_instant_belongs_to_claim_not_reclaim() {
    let s = world(1_500, 2_000);
    let deadline = s.locked_tranche1_open();

    s.set_time(deadline);
    s.contract.claim_advance_1(); // claim wins the boundary instant

    let s2 = world(1_500, 2_000);
    s2.locked_tranche1_open();
    s2.set_time(deadline);
    // and reclaim is precisely what loses it
    assert_eq!(
        s2.contract.try_reclaim_advance_1(),
        Err(Ok(Error::ClaimWindowNotPassed))
    );
    s2.set_time(deadline + 1);
    s2.contract.reclaim_advance_1();
    assert!(s2.contract.get_commitment().advance1_expired);
}

#[test]
fn advance2_deadline_instant_belongs_to_claim_not_reclaim() {
    let s = world(1_500, 2_000);
    let deadline = s.tranche2_open();

    s.set_time(deadline);
    s.contract.claim_advance_2();

    let s2 = world(1_500, 2_000);
    s2.tranche2_open();
    s2.set_time(deadline);
    assert_eq!(
        s2.contract.try_reclaim_advance_2(),
        Err(Ok(Error::ClaimWindowNotPassed))
    );
    s2.set_time(deadline + 1);
    s2.contract.reclaim_advance_2();
    assert!(s2.contract.get_commitment().advance2_expired);
}

/// The complement of the previous two: no timestamp where both actions are
/// available. Asserted on fresh worlds, since claiming and reclaiming both
/// mutate the tranche's resolution flags.
#[test]
fn no_timestamp_lets_both_claim_and_reclaim_the_same_tranche() {
    for offset in [common::WINDOW - 1, common::WINDOW, common::WINDOW + 1] {
        let a = world(1_500, 2_000);
        let deadline = a.locked_tranche1_open();
        a.set_time(offset);
        let claim_ok = a.contract.try_claim_advance_1().is_ok();

        let b = world(1_500, 2_000);
        b.locked_tranche1_open();
        b.set_time(offset);
        let reclaim_ok = b.contract.try_reclaim_advance_1().is_ok();

        assert!(
            claim_ok != reclaim_ok,
            "t={offset} (deadline={deadline}): claim_allowed={claim_ok} \
             reclaim_allowed={reclaim_ok} — exactly one must be allowed"
        );
    }
}

/// A tranche whose deadline has lapsed keeps both guards' *other* errors
/// intact at the boundary: `reclaim` at exactly `D` is `ClaimWindowNotPassed`
/// (a deadline error), not `AlreadyClaimed`/`AlreadyExpired`/`NotYetOpened`.
#[test]
fn boundary_error_is_the_deadline_error_not_a_state_error() {
    let s = world(1_500, 2_000);
    let deadline = s.locked_tranche1_open();
    s.set_time(deadline);

    assert_eq!(
        s.contract.try_reclaim_advance_1(),
        Err(Ok(Error::ClaimWindowNotPassed))
    );
    // And the tranche is still open one tick later, i.e. the boundary
    // instant did not itself expire anything.
    let c = s.contract.get_commitment();
    assert!(!c.advance1_claimed && !c.advance1_expired);
    s.set_time(deadline + 1);
    s.contract.reclaim_advance_1();
}

// ---------- #444: negotiation window / arbiter escalation boundary ----------

const NEGOTIATION_WINDOW: u64 = 3_600;

/// Helper: locked commitment with an arbiter configured, disputed at `t = 100`.
/// Returns `(world, arbiter_address, escalation_deadline)`.
fn disputed_with_arbiter() -> (common::World, Address, u64) {
    let s = world(1_500, 2_000);
    let arbiter = Address::generate(&s.env);
    s.contract
        .configure_arbiter(&harvestlock_escrow::EscalationConfig {
            arbiter: arbiter.clone(),
            negotiation_window_secs: NEGOTIATION_WINDOW,
        });
    s.set_time(100);
    s.contract.lock();
    s.contract
        .flag_dispute_with_reason(&s.buyer, &DisputeReason::NonDelivery);
    let ctx = s.contract.get_dispute_context().unwrap();
    assert_eq!(ctx.escalation_deadline, 100 + NEGOTIATION_WINDOW);
    assert!(!ctx.escalated);
    (s, arbiter, ctx.escalation_deadline)
}

#[test]
fn escalate_dispute_before_and_exactly_at_negotiation_deadline_is_rejected() {
    let (s, _arbiter, deadline) = disputed_with_arbiter();

    s.set_time(deadline - 1);
    assert_eq!(
        s.contract.try_escalate_dispute(),
        Err(Ok(Error::NegotiationWindowNotPassed))
    );
    assert!(!s.contract.get_dispute_context().unwrap().escalated);

    // At `now == escalation_deadline`, the negotiation window is still open.
    s.set_time(deadline);
    assert_eq!(
        s.contract.try_escalate_dispute(),
        Err(Ok(Error::NegotiationWindowNotPassed))
    );
    assert!(!s.contract.get_dispute_context().unwrap().escalated);
    assert_eq!(s.status(), Status::Disputed);
}

#[test]
fn escalate_dispute_one_tick_past_negotiation_deadline_succeeds_and_emits_event() {
    let (s, arbiter, deadline) = disputed_with_arbiter();

    s.set_time(deadline + 1);
    s.contract.escalate_dispute();
    let events = s.env.events().all().filter_by_contract(&s.contract.address);

    let ctx = s.contract.get_dispute_context().unwrap();
    assert!(ctx.escalated);
    assert_eq!(s.status(), Status::Disputed);

    let expected_event = DisputeEscalated {
        arbiter,
        reason: DisputeReason::NonDelivery,
        escalated_at: deadline + 1,
    }
    .to_xdr(&s.env, &s.contract.address);
    assert!(
        events.events().contains(&expected_event),
        "escalate_dispute must emit DisputeEscalated"
    );

    // Second escalation in the same dispute window is rejected.
    assert_eq!(
        s.contract.try_escalate_dispute(),
        Err(Ok(Error::DisputeAlreadyEscalated))
    );
}

#[test]
fn arbiter_rule_at_negotiation_deadline_is_rejected_and_succeeds_one_tick_past() {
    let (s, arbiter, deadline) = disputed_with_arbiter();
    let pre_escrow_bal = s.token.balance(&s.contract.address);
    let pre_buyer_bal = s.token.balance(&s.buyer);

    // Exact deadline instant: arbiter still barred.
    s.set_time(deadline);
    assert_eq!(
        s.contract
            .try_arbiter_rule(&RulingOutcome::CancelAndRefund, &0),
        Err(Ok(Error::NegotiationWindowNotPassed))
    );
    assert_eq!(s.status(), Status::Disputed);
    assert_eq!(s.token.balance(&s.contract.address), pre_escrow_bal);
    assert_eq!(s.token.balance(&s.buyer), pre_buyer_bal);

    // One tick past deadline: arbiter gains ruling authority and emits
    // DisputeEscalated automatically if escalate_dispute wasn't called first.
    s.set_time(deadline + 1);
    s.contract.arbiter_rule(&RulingOutcome::CancelAndRefund, &0);
    let events = s.env.events().all().filter_by_contract(&s.contract.address);

    assert_eq!(s.status(), Status::Cancelled);
    assert_eq!(s.contract.get_dispute_context(), None);
    assert_eq!(s.token.balance(&s.contract.address), 0);
    assert_eq!(s.token.balance(&s.buyer), s.total_amount);

    let expected_esc = DisputeEscalated {
        arbiter,
        reason: DisputeReason::NonDelivery,
        escalated_at: deadline + 1,
    }
    .to_xdr(&s.env, &s.contract.address);
    assert!(
        events.events().contains(&expected_esc),
        "direct arbiter_rule after negotiation window must emit DisputeEscalated"
    );
}

/// Party resolution (`resolve_dispute`) stays allowed before, at, and strictly
/// after `escalation_deadline` — including after `escalate_dispute` has run.
#[test]
fn resolve_dispute_remains_allowed_at_and_after_negotiation_deadline() {
    // At exact deadline.
    let (s_at, _, deadline) = disputed_with_arbiter();
    s_at.set_time(deadline);
    s_at.contract.resolve_dispute();
    assert_eq!(s_at.status(), Status::Locked);
    assert_eq!(s_at.contract.get_dispute_context(), None);

    // Strictly after deadline, before explicit escalation.
    let (s_after, _, deadline) = disputed_with_arbiter();
    s_after.set_time(deadline + 1);
    s_after.contract.resolve_dispute();
    assert_eq!(s_after.status(), Status::Locked);
    assert_eq!(s_after.contract.get_dispute_context(), None);

    // Strictly after deadline AND after `escalate_dispute` has already run.
    let (s_post_esc, _, deadline) = disputed_with_arbiter();
    s_post_esc.set_time(deadline + 1);
    s_post_esc.contract.escalate_dispute();
    assert!(s_post_esc.contract.get_dispute_context().unwrap().escalated);
    s_post_esc.contract.resolve_dispute();
    assert_eq!(s_post_esc.status(), Status::Locked);
    assert_eq!(s_post_esc.contract.get_dispute_context(), None);
}

// ---------- #382: the member claim window, the exact boundary ----------
//
// `claim_share` / `push_shares` / `mark_member_departed`:
// `if timestamp > claim_deadline { Err(ClaimWindowClosed) }` → claiming is
// **inclusive** of the deadline instant.
// `sweep_member_pool` / `sweep_unclaimed_member_shares`:
// `if timestamp <= claim_deadline { Err(ClaimWindowOpen) }` → sweeping is
// **exclusive** of it (earliest success is `deadline + 1`).
// The same complementary pair as the tranche claim / reclaim guards above, so
// no instant lets a member claim a share the sweep could also take.

/// A settled Rung 2 deal with a one-day member claim window and two members
/// of 5,000 bps behind a root. Returns the leaves, their proofs and the
/// claim deadline.
fn settled_with_member_claim_window() -> (
    common::World,
    std::vec::Vec<common::MemberLeaf>,
    std::vec::Vec<soroban_sdk::Vec<soroban_sdk::BytesN<32>>>,
    u64,
) {
    use harvestlock_escrow::{AllocationMember, DepartedMemberPolicy, PayoutRung};
    let w = common::world_with_terms(
        common::Terms::new()
            .payout(PayoutRung::MemberClaims, 0, 0)
            .members(DepartedMemberPolicy::ToCooperative, 86_400),
    );
    let leaves: std::vec::Vec<common::MemberLeaf> = [1u8, 2]
        .iter()
        .map(|n| common::MemberLeaf {
            member_hash: soroban_sdk::BytesN::from_array(&w.env, &[*n; 32]),
            share_bps: 5_000,
            wallet: Address::generate(&w.env),
        })
        .collect();
    let mut members = soroban_sdk::Vec::new(&w.env);
    for l in &leaves {
        members.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&members);
    let (root, proofs) = common::allocation_tree(&w.env, &leaves);
    w.contract.set_allocation_root(&root);
    w.drive_to_delivered();
    let settled_at = w.now();
    w.contract.settle();
    let deadline = w.contract.get_member_pool().unwrap().claim_deadline;
    assert_eq!(
        deadline,
        settled_at + 86_400,
        "the member window, not WINDOW"
    );
    (w, leaves, proofs, deadline)
}

fn claim_member(
    w: &common::World,
    leaf: &common::MemberLeaf,
    proof: &soroban_sdk::Vec<soroban_sdk::BytesN<32>>,
) -> Result<i128, Error> {
    match w
        .contract
        .try_claim_share(&leaf.member_hash, &leaf.share_bps, &leaf.wallet, proof)
    {
        Ok(Ok(amount)) => Ok(amount),
        Err(Ok(e)) => Err(e),
        other => panic!("unexpected host result: {other:?}"),
    }
}

#[test]
fn member_claim_exactly_at_the_claim_deadline_succeeds_and_the_sweep_is_refused() {
    let (w, leaves, proofs, deadline) = settled_with_member_claim_window();
    w.set_time(deadline);
    assert_eq!(
        w.contract.try_sweep_unclaimed_member_shares(&0),
        Err(Ok(Error::ClaimWindowOpen))
    );
    assert_eq!(
        w.contract.try_sweep_member_pool(),
        Err(Ok(Error::ClaimWindowOpen))
    );
    assert!(claim_member(&w, &leaves[0], &proofs[0]).is_ok());
}

#[test]
fn member_claim_one_tick_past_the_claim_deadline_is_refused_and_the_sweep_succeeds() {
    let (w, leaves, proofs, deadline) = settled_with_member_claim_window();
    w.set_time(deadline + 1);
    assert_eq!(
        claim_member(&w, &leaves[0], &proofs[0]),
        Err(Error::ClaimWindowClosed)
    );
    assert!(w.contract.try_sweep_unclaimed_member_shares(&0).is_ok());
    // Still refused after the sweep: the pool is gone.
    assert_eq!(
        claim_member(&w, &leaves[0], &proofs[0]),
        Err(Error::ClaimWindowClosed)
    );
}

#[test]
fn every_instant_around_the_claim_deadline_belongs_to_exactly_one_side() {
    for offset in [-1i64, 0, 1] {
        let (w, leaves, proofs, deadline) = settled_with_member_claim_window();
        w.set_time((deadline as i64 + offset) as u64);
        let can_claim = !matches!(
            claim_member(&w, &leaves[0], &proofs[0]),
            Err(Error::ClaimWindowClosed)
        );
        let can_sweep = !matches!(
            w.contract.try_sweep_unclaimed_member_shares(&0),
            Err(Ok(Error::ClaimWindowOpen))
        );
        assert!(
            can_claim != can_sweep,
            "at deadline{offset:+}: claim={can_claim}, sweep={can_sweep}"
        );
    }
}


// ---------- #416: bounded attestation window ----------
//
// `attestation_window_secs` is measured from `delivery_deadline`. Unset (0)
// keeps the historical cutoff at the deadline itself. When set, the final
// second the warehouse operator may confirm delivery is
// `delivery_deadline + attestation_window_secs`; one tick later only the
// non-delivery path remains and the buyer's forfeiture is exclusive.

fn attestation_window_world(window: u64) -> common::World {
    let w = common::world_with_terms(
        common::Terms::default()
            .advances(1_500, 1_500)
            .attestation_window_secs(window),
    );
    w.contract.lock();
    common::advance_to_remainder_funded(&w);
    w
}

fn assert_state_untouched(w: &common::World) {
    assert_eq!(w.status(), Status::ReadyForDelivery);
    let c = w.contract.get_commitment();
    assert!(c.remainder_funded);
    assert_eq!(c.delivered_quantity, 0);
    assert_eq!(c.settlement_bps, 0);
}

#[test]
fn attestation_window_unset_keeps_the_delivery_deadline_boundary() {
    let w = attestation_window_world(0);
    let deadline = w.contract.get_commitment().delivery_deadline;

    w.set_time(deadline);
    w.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE);
    assert_eq!(w.status(), Status::Delivered);

    let w2 = attestation_window_world(0);
    let deadline2 = w2.contract.get_commitment().delivery_deadline;
    w2.set_time(deadline2 + 1);
    assert_eq!(
        w2.contract
            .try_confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE),
        Err(Ok(Error::DeliveryDeadlinePassed))
    );
    assert_eq!(w2.status(), Status::ReadyForDelivery);
}

#[test]
fn attestation_window_extends_confirmation_through_its_exact_final_second() {
    let w = attestation_window_world(3_600);
    let deadline = w.contract.get_commitment().delivery_deadline;
    let final_second = deadline + 3_600;

    // Still legal strictly after the delivery deadline but inside the window.
    w.set_time(deadline + 1);
    w.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE);
    assert_eq!(w.status(), Status::Delivered);

    let edge = attestation_window_world(3_600);
    let edge_deadline = edge.contract.get_commitment().delivery_deadline;
    edge.set_time(edge_deadline + 3_600);
    edge.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE);
    assert_eq!(edge.status(), Status::Delivered);

    let late = attestation_window_world(3_600);
    let late_deadline = late.contract.get_commitment().delivery_deadline;
    late.set_time(late_deadline + 3_600 + 1);
    assert_eq!(
        late.contract
            .try_confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE),
        Err(Ok(Error::DeliveryDeadlinePassed))
    );
    assert_state_untouched(&late);
    assert_eq!(final_second, edge_deadline + 3_600);
}

#[test]
fn after_the_attestation_window_only_non_delivery_remains() {
    let w = attestation_window_world(3_600);
    let deadline = w.contract.get_commitment().delivery_deadline;
    w.set_time(deadline + 3_600 + 1);

    assert_eq!(
        w.contract
            .try_confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE),
        Err(Ok(Error::DeliveryDeadlinePassed))
    );
    w.contract.reclaim_on_nondelivery();
    assert_eq!(w.status(), Status::Forfeited);
}

#[test]
fn extending_the_delivery_deadline_moves_the_attestation_window_with_it() {
    let w = attestation_window_world(3_600);
    let original = w.contract.get_commitment().delivery_deadline;
    let extended = original + 86_400;
    w.contract.extend_delivery_deadline(&extended);

    w.set_time(extended + 3_600 + 1);
    assert_eq!(
        w.contract
            .try_confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE),
        Err(Ok(Error::DeliveryDeadlinePassed))
    );
    let w2 = attestation_window_world(3_600);
    let d2 = w2.contract.get_commitment().delivery_deadline;
    w2.contract.extend_delivery_deadline(&(d2 + 86_400));
    w2.set_time(d2 + 86_400 + 3_600);
    w2.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE);
    assert_eq!(w2.status(), Status::Delivered);
}
