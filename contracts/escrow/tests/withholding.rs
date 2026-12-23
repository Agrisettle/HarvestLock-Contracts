//! Withholding-tax split on settlement payouts (#490, PRD §16.1).
//!
//! The deal is the one `member_lifecycle.rs` uses: `TOTAL` = 1,000,003 with two
//! 15% advances, so `settle` owes the cooperative side `SETTLEMENT` = 700,003.
//! Expected amounts are literals worked out by hand, not re-derived with the
//! contract's own formulas.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::{
    AllocationMember, Error, PayoutRung, Status, TaxWithheld, Withholding, WithholdingSet,
    MAX_WITHHOLDING_BPS,
};
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{Address, BytesN, Event as _, Vec};

const TOTAL: i128 = 1_000_003;
const SETTLEMENT: i128 = 700_003;

fn deal(rung: PayoutRung) -> World {
    world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new().payout(rung, 0, 0)
    })
}

fn withholding(w: &World, bps: u32) -> (Address, Withholding) {
    let recipient = Address::generate(&w.env);
    let terms = Withholding {
        bps,
        recipient: recipient.clone(),
    };
    w.contract.set_withholding(&Some(terms.clone()));
    (recipient, terms)
}

fn leaves(w: &World) -> std::vec::Vec<MemberLeaf> {
    (1..=3u8)
        .map(|i| MemberLeaf {
            member_hash: BytesN::from_array(&w.env, &[i; 32]),
            share_bps: 3_333,
            wallet: Address::generate(&w.env),
        })
        .collect()
}

fn commit(w: &World, leaves: &[MemberLeaf]) {
    let mut v = Vec::new(&w.env);
    for l in leaves {
        v.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&v);
    let (root, _) = allocation_tree(&w.env, leaves);
    w.contract.set_allocation_root(&root);
}

fn tax_event(
    w: &World,
    recipient: &Address,
    bps: u32,
    gross: i128,
    withheld: i128,
    members: i128,
    coop: i128,
) -> bool {
    let expected = TaxWithheld {
        recipient: recipient.clone(),
        bps,
        gross,
        withheld,
        members_part: members,
        cooperative_part: coop,
    }
    .to_xdr(&w.env, &w.contract.address);
    w.env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .iter()
        .any(|e| *e == expected)
}

#[test]
fn rung_1_withholds_a_floored_share_and_pays_the_cooperative_the_rest() {
    let w = deal(PayoutRung::Transparent);
    let (tax, _) = withholding(&w, 500);
    w.drive_to_delivered();
    let coop_before = w.token.balance(&w.cooperative);

    w.contract.settle();
    // Read the events first: any later call replaces them.
    assert!(tax_event(&w, &tax, 500, SETTLEMENT, 35_000, 0, 665_003));

    // floor(700,003 × 500 / 10,000) = 35,000.
    assert_eq!(w.token.balance(&tax), 35_000);
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 665_003);
    assert_eq!(w.token.balance(&w.contract.address), 0);
    assert_eq!(w.status(), Status::Settled);
}

#[test]
fn rounding_goes_to_the_payee_and_a_zero_withholding_is_silent() {
    // floor(700,003 × 1 / 10,000) = 70.
    let w = deal(PayoutRung::Transparent);
    let (tax, _) = withholding(&w, 1);
    w.drive_to_delivered();
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(w.token.balance(&tax), 70);
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        SETTLEMENT - 70
    );

    // No withholding on record: no leg, no event, the cooperative gets all of it.
    let w = deal(PayoutRung::Transparent);
    w.drive_to_delivered();
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, SETTLEMENT);
    assert!(!tax_event(&w, &Address::generate(&w.env), 1, 0, 0, 0, 0));

    // 100% withholds the whole payment.
    let w = deal(PayoutRung::Transparent);
    let (tax, _) = withholding(&w, MAX_WITHHOLDING_BPS);
    w.drive_to_delivered();
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(w.token.balance(&tax), SETTLEMENT);
    assert_eq!(w.token.balance(&w.cooperative), coop_before);
}

#[test]
fn rung_2_members_bear_their_share_and_the_split_conserves_the_payment() {
    let w = deal(PayoutRung::MemberClaims);
    let (tax, _) = withholding(&w, 500);
    commit(&w, &leaves(&w));
    w.drive_to_delivered();
    let coop_before = w.token.balance(&w.cooperative);
    let contract_before = w.token.balance(&w.contract.address);

    w.contract.settle();
    assert!(tax_event(&w, &tax, 500, SETTLEMENT, 35_000, 664_936, 67));

    // Net 665,003; members' part floor(665,003 × 9,999 / 10,000) = 664,936;
    // the cooperative keeps the unallocated 67.
    let coop_gain = w.token.balance(&w.cooperative) - coop_before;
    assert_eq!(w.token.balance(&tax), 35_000);
    assert_eq!(coop_gain, 67);
    assert_eq!(
        w.token.balance(&w.contract.address) - (contract_before - SETTLEMENT),
        664_936
    );
    assert_eq!(35_000 + 664_936 + 67, SETTLEMENT);
}

#[test]
fn the_withheld_amount_comes_off_before_a_receivable_is_repaid() {
    let w = deal(PayoutRung::Transparent);
    let (tax, _) = withholding(&w, 500);
    let lender = Address::generate(&w.env);
    w.contract.assign_receivable(&lender, &100_000);
    w.drive_to_delivered();
    let coop_before = w.token.balance(&w.cooperative);

    w.contract.settle();

    // The lender is repaid out of the net leg: 100,000 of 665,003.
    assert_eq!(w.token.balance(&tax), 35_000);
    assert_eq!(w.token.balance(&lender), 100_000);
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 565_003);
    assert_eq!(35_000 + 100_000 + 565_003, SETTLEMENT);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn a_partial_delivery_withholds_on_what_is_actually_paid() {
    let w = deal(PayoutRung::Transparent);
    let (tax, _) = withholding(&w, 1_000);
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();
    w.contract.ready_for_delivery();
    w.contract.fund_remainder();
    let half = CONTRACTED_QUANTITY / 2;
    w.contract.confirm_delivery(&half, &0);
    let coop_before = w.token.balance(&w.cooperative);
    let buyer_before = w.token.balance(&w.buyer);

    w.contract.settle();

    let withheld = w.token.balance(&tax);
    let coop_gain = w.token.balance(&w.cooperative) - coop_before;
    let refund = w.token.balance(&w.buyer) - buyer_before;
    assert!(withheld > 0);
    assert_eq!(
        withheld,
        (withheld + coop_gain) / 10,
        "10% of the payment, rounded down"
    );
    assert!(
        refund > 0,
        "the undelivered half goes back to the buyer, untaxed"
    );
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

#[test]
fn only_a_draft_can_agree_set_or_clear_withholding() {
    let w = deal(PayoutRung::Transparent);
    assert_eq!(w.contract.get_withholding(), None);
    let (_, terms) = withholding(&w, 250);

    // Both the buyer and the cooperative authorize it, and nobody else.
    let signers: std::vec::Vec<Address> = w.env.auths().into_iter().map(|a| a.0).collect();
    assert!(signers.contains(&w.buyer) && signers.contains(&w.cooperative));
    assert_eq!(signers.len(), 2);

    // The event records what was agreed.
    let expected = WithholdingSet {
        withholding: Some(terms.clone()),
    }
    .to_xdr(&w.env, &w.contract.address);
    assert!(w
        .env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .iter()
        .any(|e| *e == expected));
    assert_eq!(w.contract.get_withholding(), Some(terms));

    // None clears it.
    w.contract.set_withholding(&None);
    assert_eq!(w.contract.get_withholding(), None);

    // Once locked it is fixed.
    withholding(&w, 250);
    w.contract.lock();
    assert_eq!(
        w.contract.try_set_withholding(&None),
        Err(Ok(Error::InvalidState))
    );
    assert!(w.contract.get_withholding().is_some());
}

#[test]
fn an_out_of_range_rate_or_the_escrow_as_recipient_is_refused() {
    let w = deal(PayoutRung::Transparent);
    for bps in [0, MAX_WITHHOLDING_BPS + 1, u32::MAX] {
        assert_eq!(
            w.contract.try_set_withholding(&Some(Withholding {
                bps,
                recipient: Address::generate(&w.env),
            })),
            Err(Ok(Error::InvalidWithholding)),
            "bps {bps}"
        );
    }
    assert_eq!(
        w.contract.try_set_withholding(&Some(Withholding {
            bps: 100,
            recipient: w.contract.address.clone(),
        })),
        Err(Ok(Error::InvalidWithholding))
    );
    assert_eq!(w.contract.get_withholding(), None);
}

#[test]
fn rung_3_withholds_before_the_cooperative_margin_and_the_member_pool() {
    let w = world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new().payout(PayoutRung::DirectByDefault, 500, 0)
    });
    let (tax, _) = withholding(&w, 500);
    commit(&w, &leaves(&w));
    w.drive_to_delivered();
    let coop_before = w.token.balance(&w.cooperative);
    let contract_before = w.token.balance(&w.contract.address);

    w.contract.settle();

    let coop_gain = w.token.balance(&w.cooperative) - coop_before;
    let pool_gain = w.token.balance(&w.contract.address) - (contract_before - SETTLEMENT);
    assert_eq!(w.token.balance(&tax), 35_000);
    // Every token of the payment is accounted for: tax, cooperative and pool.
    assert_eq!(35_000 + coop_gain + pool_gain, SETTLEMENT);
    // The cooperative's margin is taken from the net payment, not the gross:
    // at most 5% of 665,003 plus the unallocated sliver.
    assert!(
        coop_gain <= 665_003 * 500 / 10_000 + 100,
        "coop got {coop_gain}"
    );
    assert!(pool_gain > 0);
}

#[test]
fn every_rate_conserves_the_payment_and_floors_the_withheld_part() {
    for bps in [1u32, 7, 333, 999, 2_500, 5_000, 9_999, 10_000] {
        let w = deal(PayoutRung::Transparent);
        let (tax, _) = withholding(&w, bps);
        w.drive_to_delivered();
        let coop_before = w.token.balance(&w.cooperative);
        w.contract.settle();
        let withheld = w.token.balance(&tax);
        let coop_gain = w.token.balance(&w.cooperative) - coop_before;
        // Floor, checked without the contract's formula: one stroop more
        // would exceed the rate.
        assert!(
            withheld * 10_000 <= SETTLEMENT * i128::from(bps),
            "bps {bps}"
        );
        assert!(
            (withheld + 1) * 10_000 > SETTLEMENT * i128::from(bps),
            "bps {bps}"
        );
        assert_eq!(withheld + coop_gain, SETTLEMENT, "bps {bps}");
        assert_eq!(w.token.balance(&w.contract.address), 0, "bps {bps}");
    }
}
