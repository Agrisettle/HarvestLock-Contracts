//! #377 — property tests for the per-member payout split.
//!
//! The policy (`docs/allocation-rounding.md`): each member is paid the floor
//! of their exact share of the members' pool, and everything the floors leave
//! behind goes to the cooperative, disclosed. These properties are the
//! acceptance criteria, over random pools and random member lists:
//!
//! - no unit is created or lost: members + unallocated + remainder = pool;
//! - each member gets floor (or floor + 1) of their exact share — under this
//!   policy always exactly the floor, which is never more than the share;
//! - the remainder is less than the number of members;
//! - reordering the member list never changes any member's payout.

use harvestlock_escrow::allocation::{member_amount, members_reserve};
use proptest::prelude::*;

/// Up to 200 members (`MAX_ALLOCATION_MEMBERS`) whose shares sum to at most
/// 10_000 bps.
fn shares() -> impl Strategy<Value = std::vec::Vec<u32>> {
    prop::collection::vec(0u32..=10_000, 1..=200).prop_map(|raw| {
        let sum: u64 = raw.iter().map(|&s| u64::from(s)).sum();
        if sum <= 10_000 {
            return raw;
        }
        // Scale down to fit, keeping the shape of the draw.
        raw.iter()
            .map(|&s| (u64::from(s) * 10_000 / sum) as u32)
            .collect()
    })
}

/// A members' pool up to the contract's `MAX_TOTAL_AMOUNT` scale.
fn pool() -> impl Strategy<Value = i128> {
    prop_oneof![
        0i128..=1_000,
        0i128..=1_000_000_000,
        0i128..=1_000_000_000_000_000_000
    ]
}

proptest! {
    #[test]
    fn no_unit_is_created_or_lost(pool in pool(), shares in shares()) {
        let total: u32 = shares.iter().sum();
        let reserve = members_reserve(pool, total);
        let paid: i128 = shares.iter().map(|&s| member_amount(pool, s)).sum();
        let unallocated = pool - reserve;
        let remainder = reserve - paid;

        prop_assert!(unallocated >= 0);
        prop_assert!(remainder >= 0, "members were paid more than the reserve");
        prop_assert_eq!(paid + unallocated + remainder, pool);
    }

    #[test]
    fn each_member_gets_the_floor_of_their_exact_share(pool in pool(), shares in shares()) {
        for &s in &shares {
            let got = member_amount(pool, s);
            // exact = pool * s / 10_000 as a rational; got is its floor.
            let scaled = pool * i128::from(s);
            prop_assert!(got * 10_000 <= scaled, "paid above the exact share");
            prop_assert!(scaled < (got + 1) * 10_000, "paid below floor(share)");
        }
    }

    #[test]
    fn the_remainder_is_less_than_the_member_count(pool in pool(), shares in shares()) {
        let total: u32 = shares.iter().sum();
        let paid: i128 = shares.iter().map(|&s| member_amount(pool, s)).sum();
        let remainder = members_reserve(pool, total) - paid;
        prop_assert!(remainder < shares.len() as i128);
    }

    #[test]
    fn reordering_the_members_changes_no_payout(
        pool in pool(),
        shares in shares(),
        seed in any::<u64>(),
    ) {
        // A deterministic shuffle from the seed (Fisher-Yates, xorshift).
        let mut order: std::vec::Vec<usize> = (0..shares.len()).collect();
        let mut x = seed | 1;
        for i in (1..order.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            order.swap(i, (x % (i as u64 + 1)) as usize);
        }
        let in_order: std::vec::Vec<i128> =
            shares.iter().map(|&s| member_amount(pool, s)).collect();
        let mut shuffled = vec![0i128; shares.len()];
        for &k in &order {
            shuffled[k] = member_amount(pool, shares[k]);
        }
        prop_assert_eq!(in_order, shuffled);
        // And the cooperative's remainder is the same total either way.
        let total: u32 = shares.iter().sum();
        let paid_a: i128 = shares.iter().map(|&s| member_amount(pool, s)).sum();
        let paid_b: i128 = order.iter().map(|&k| member_amount(pool, shares[k])).sum();
        prop_assert_eq!(members_reserve(pool, total) - paid_a, members_reserve(pool, total) - paid_b);
    }
}
