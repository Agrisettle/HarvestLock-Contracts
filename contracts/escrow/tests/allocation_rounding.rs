//! Property tests for the member-pool rounding rule (#377,
//! `docs/transparency-ladder.md` §7): every share is floored, the remainder
//! goes to the cooperative, and nothing depends on member order.
//!
//! These exercise the same pure functions `claim_share`, `push_shares` and
//! `sweep_member_pool` pay with: [`member_share`] and
//! [`allocation_remainder`].

use harvestlock_escrow::{allocation_remainder, member_share, AllocationMember};
use proptest::prelude::*;
use soroban_sdk::{BytesN, Env, Vec};

fn allocation(env: &Env, shares: &[u32]) -> Vec<AllocationMember> {
    let mut v = Vec::new(env);
    for (i, s) in shares.iter().enumerate() {
        let mut bytes = [0u8; 32];
        bytes[..4].copy_from_slice(&(i as u32).to_be_bytes());
        v.push_back(AllocationMember {
            member_hash: BytesN::from_array(env, &bytes),
            share_bps: *s,
        });
    }
    v
}

/// 1..=200 members (`MAX_ALLOCATION_MEMBERS`) whose shares sum to at most
/// 10,000 bps, as `set_allocation` requires.
fn shares() -> impl Strategy<Value = std::vec::Vec<u32>> {
    prop::collection::vec(1u32..=10_000, 1..=200).prop_map(|raw| {
        let mut out = std::vec::Vec::new();
        let mut total: u32 = 0;
        for s in raw {
            let room = 10_000 - total;
            if room == 0 {
                break;
            }
            let s = s.min(room);
            total += s;
            out.push(s);
        }
        out
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// No unit is created or lost: the members' floored shares plus the
    /// remainder are exactly the funded pool, and the remainder is less than
    /// one unit per member.
    #[test]
    fn shares_and_remainder_add_up_to_the_pool(
        funded in 0i128..=10_000_000_000_000i128,
        shares in shares(),
    ) {
        let env = Env::default();
        let total: u32 = shares.iter().sum();
        let members = allocation(&env, &shares);
        let paid: i128 = shares.iter().map(|s| member_share(funded, *s, total)).sum();
        let remainder = allocation_remainder(funded, &members, total);
        prop_assert_eq!(paid + remainder, funded);
        prop_assert!(remainder >= 0);
        prop_assert!(remainder < shares.len() as i128 || funded == 0);
    }

    /// Each member receives the floor of their exact share
    /// `funded × share / total` — never more, and less by under one unit.
    #[test]
    fn each_member_gets_the_floor_of_their_exact_share(
        funded in 0i128..=10_000_000_000_000i128,
        shares in shares(),
    ) {
        let total: u32 = shares.iter().sum();
        for s in &shares {
            let got = member_share(funded, *s, total);
            let exact_num = funded * i128::from(*s);
            let den = i128::from(total);
            prop_assert!(got * den <= exact_num);
            prop_assert!(exact_num < (got + 1) * den);
        }
    }

    /// Reordering the member list changes no member's payout and not the
    /// remainder.
    #[test]
    fn member_order_changes_nothing(
        funded in 0i128..=10_000_000_000_000i128,
        shares in shares(),
        seed in any::<u64>(),
    ) {
        let env = Env::default();
        let total: u32 = shares.iter().sum();
        let mut shuffled = shares.clone();
        // Deterministic Fisher–Yates from the seed.
        let mut x = seed | 1;
        for i in (1..shuffled.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            shuffled.swap(i, (x % (i as u64 + 1)) as usize);
        }
        let mut a: std::vec::Vec<i128> =
            shares.iter().map(|s| member_share(funded, *s, total)).collect();
        let mut b: std::vec::Vec<i128> =
            shuffled.iter().map(|s| member_share(funded, *s, total)).collect();
        a.sort();
        b.sort();
        prop_assert_eq!(a, b);
        prop_assert_eq!(
            allocation_remainder(funded, &allocation(&env, &shares), total),
            allocation_remainder(funded, &allocation(&env, &shuffled), total)
        );
    }
}

/// The fixture deal's numbers (`docs/0003-lifecycle-narrative.md` §13).
#[test]
fn the_worked_example() {
    let env = Env::default();
    let members = allocation(&env, &[3_333, 3_333, 3_333]);
    // Rung 2: pool 699,932 → 233,310 each, remainder 2.
    assert_eq!(member_share(699_932, 3_333, 9_999), 233_310);
    assert_eq!(allocation_remainder(699_932, &members, 9_999), 2);
    // Rung 3, 5% margin: pool 665,003 → 221,667 each, remainder 2.
    assert_eq!(member_share(665_003, 3_333, 9_999), 221_667);
    assert_eq!(allocation_remainder(665_003, &members, 9_999), 2);
}

/// The edges `member_share` guards: nothing to divide by, nothing allocated
/// to the member, an empty or negative pool, and a leaf naming more than the
/// whole allocation (capped at the whole pool, never more).
#[test]
fn member_share_edges() {
    assert_eq!(member_share(100, 5, 0), 0);
    assert_eq!(member_share(100, 0, 0), 0);
    assert_eq!(member_share(100, 0, 10), 0);
    assert_eq!(member_share(0, 5, 10), 0);
    assert_eq!(member_share(-100, 5, 10), 0);
    assert_eq!(member_share(100, 20, 10), 100);
    assert_eq!(member_share(100, 10, 10), 100);
    assert_eq!(member_share(100, 5, 10), 50);
}
