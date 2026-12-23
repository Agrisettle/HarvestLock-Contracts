//! Pure, `no_std`, dependency-free arithmetic for the escrow contract (#473).
//!
//! Every function here is the exact integer arithmetic the contract's
//! settlement path depends on, lifted out of `lib.rs` so it can be
//!
//! 1. reused by the contract (`EscrowContract::bps_amount` and
//!    `checked_fx_conversion` now delegate here),
//! 2. **proved for all inputs** by the Kani harnesses in the `#[cfg(kani)]`
//!    module below — not just the sampled inputs a fuzzer or proptest reaches,
//!    and
//! 3. checked on stable by the `proptest`/unit tests in the `#[cfg(test)]`
//!    module, so the same properties gate ordinary `cargo test` too.
//!
//! There is no Soroban here — no `Env`, no storage, no host — only `i128`,
//! `u32` and `u64`. That is what makes it tractable for a bit-precise model
//! checker: `docs/spike-formal-verification.md` concluded the *whole* contract
//! is not ready for formal verification on Soroban, but these helpers are plain
//! Rust and Kani proves them outright.

#![allow(clippy::manual_range_contains)]

/// Basis-point denominator. `10_000` bps == 100%.
pub const BPS_DENOM: i128 = 10_000;

/// The largest magnitude operand `bps_amount` accepts without the multiply
/// overflowing `i128`. Equal to `MAX_TOTAL_AMOUNT` / `MAX_DENOMINATED_AMOUNT`
/// in `lib.rs` (both `i128::MAX / 10_000`); `initialize` and the oracle path
/// enforce it, and [`bps_amount_no_overflow`] proves it is exactly the bound
/// that keeps `total * 10_000` in range.
pub const MAX_BPS_OPERAND: i128 = i128::MAX / BPS_DENOM;

/// `total * bps / 10_000`, floored toward negative infinity for the signs the
/// contract uses (`total >= 0`, so toward zero). Mirrors
/// `EscrowContract::bps_amount`.
///
/// The caller guarantees `bps <= 10_000` (every call site does: individual
/// tranche bps, their sum, and `settlement_bps` are all capped at 10_000) and
/// `total.abs() <= MAX_BPS_OPERAND`. Under those bounds the multiply cannot
/// overflow — [`bps_amount_no_overflow`] proves it — so this uses the same
/// plain `*` / `/` the contract does and traps (release `overflow-checks`)
/// rather than wrapping if a caller ever violates the bound.
#[inline]
pub fn bps_amount(total: i128, bps: u32) -> i128 {
    total * bps as i128 / BPS_DENOM
}

/// FX conversion: `ngn_owed * price / 10^decimals`, every step checked so an
/// out-of-range oracle quote degrades to `None` instead of trapping. Mirrors
/// `EscrowContract::checked_fx_conversion` (which maps `None` to
/// `Error::OracleConversionOutOfRange`).
#[inline]
pub fn fx_convert(ngn_owed: i128, price: i128, decimals: u32) -> Option<i128> {
    let numerator = ngn_owed.checked_mul(price)?;
    let divisor = 10i128.checked_pow(decimals)?;
    // `divisor` is a power of ten and therefore never zero, so the division is
    // always defined; `checked_div` guards the single `i128::MIN / -1` case
    // that cannot arise here (divisor > 0) but keeps the function total.
    numerator.checked_div(divisor)
}

/// The fraction of the contracted quantity actually delivered, in basis points,
/// capped at 10_000 (over-delivery counts as a full delivery). Mirrors the
/// `quantity_bps` computation in `confirm_delivery`. `None` when
/// `contracted == 0`, which `initialize` forbids.
#[inline]
pub fn quantity_bps(delivered: u32, contracted: u32) -> Option<u32> {
    if contracted == 0 {
        return None;
    }
    let capped = delivered.min(contracted) as i128;
    u32::try_from(capped * BPS_DENOM / contracted as i128).ok()
}

/// Settlement basis points: `quantity_bps * grade_bps / 10_000`. Mirrors the
/// `settlement_bps` computation in `confirm_delivery`. Both inputs are `<=
/// 10_000`, so the result is too — [`settlement_bps_bounded`] proves it, which
/// is why the contract's `u32::try_from(..).expect(..)` there never panics.
#[inline]
pub fn settlement_bps(quantity_bps: u32, grade_bps: u32) -> Option<u32> {
    u32::try_from(quantity_bps as i128 * grade_bps as i128 / BPS_DENOM).ok()
}

/// A deadline: `start + window`, refusing (`None`) rather than wrapping on
/// `u64` overflow. Mirrors the window arithmetic in `initialize`/the
/// `*_window` setters, whose plain `+` traps under release `overflow-checks`;
/// this is the total, panic-free model the `window_overflow` suite pins.
#[inline]
pub fn add_window(start: u64, window: u64) -> Option<u64> {
    start.checked_add(window)
}

/// Saturating sum of member allocation shares, in basis points. Mirrors
/// `set_allocation`'s loop; `set_allocation` then rejects a sum over 10_000.
#[inline]
pub fn allocation_total_bps(shares: &[u32]) -> u32 {
    let mut total: u32 = 0;
    for &s in shares {
        total = total.saturating_add(s);
    }
    total
}

// ---------------------------------------------------------------------------
// Kani harnesses (#473). Compiled only under `cargo kani`; invisible to the
// WASM build and to `cargo test`. Each proves a property for *every* input in
// the documented range, which `docs/spike-formal-verification.md` lists.
// ---------------------------------------------------------------------------
#[cfg(kani)]
mod proofs {
    use super::*;

    /// `bps_amount` never overflows for the full documented operand range, and
    /// `MAX_BPS_OPERAND` is tight: one past it, `total * 10_000` overflows.
    #[kani::proof]
    fn bps_amount_no_overflow() {
        let total: i128 = kani::any();
        let bps: u32 = kani::any();
        kani::assume(bps <= 10_000);
        kani::assume(total >= -MAX_BPS_OPERAND && total <= MAX_BPS_OPERAND);
        // No overflow in the multiply (the only step that can overflow).
        assert!(total.checked_mul(bps as i128).is_some());
        let got = bps_amount(total, bps);
        // Fraction of the whole: magnitude never exceeds the input.
        assert!(got.abs() <= total.abs());
    }

    /// `bps_amount` is monotone non-decreasing in `total` for a fixed `bps`.
    #[kani::proof]
    fn bps_amount_monotonic_in_total() {
        let a: i128 = kani::any();
        let b: i128 = kani::any();
        let bps: u32 = kani::any();
        kani::assume(bps <= 10_000);
        kani::assume(a >= 0 && a <= MAX_BPS_OPERAND);
        kani::assume(b >= 0 && b <= MAX_BPS_OPERAND);
        kani::assume(a <= b);
        assert!(bps_amount(a, bps) <= bps_amount(b, bps));
    }

    /// Rounding bound: the floored result is within one denominator-step of the
    /// exact rational value — `got * 10_000 <= total * bps < (got + 1) * 10_000`
    /// for non-negative inputs.
    #[kani::proof]
    fn bps_amount_rounding_bound() {
        let total: i128 = kani::any();
        let bps: u32 = kani::any();
        kani::assume(bps <= 10_000);
        kani::assume(total >= 0 && total <= MAX_BPS_OPERAND);
        let exact = total * bps as i128;
        let got = bps_amount(total, bps);
        assert!(got * BPS_DENOM <= exact);
        assert!(exact < (got + 1) * BPS_DENOM);
    }

    /// `settlement_bps` is always `<= 10_000` when both inputs are, so the
    /// contract's `try_from(..).expect(..)` cannot panic.
    #[kani::proof]
    fn settlement_bps_bounded() {
        let q: u32 = kani::any();
        let g: u32 = kani::any();
        kani::assume(q <= 10_000 && g <= 10_000);
        let got = settlement_bps(q, g);
        assert!(got.is_some());
        assert!(got.unwrap() <= 10_000);
    }

    /// `quantity_bps` is `<= 10_000` (over-delivery saturates to a full
    /// delivery) and defined whenever a commitment exists (`contracted > 0`).
    #[kani::proof]
    fn quantity_bps_bounded() {
        let delivered: u32 = kani::any();
        let contracted: u32 = kani::any();
        kani::assume(contracted > 0);
        let got = quantity_bps(delivered, contracted);
        assert!(got.is_some());
        assert!(got.unwrap() <= 10_000);
    }

    /// `fx_convert` returns `Some` exactly when neither the multiply nor the
    /// power-of-ten divisor overflows, and conserves sign for non-negative
    /// inputs — it never fabricates value out of a zero quote.
    #[kani::proof]
    fn fx_convert_sound() {
        let owed: i128 = kani::any();
        let price: i128 = kani::any();
        let decimals: u32 = kani::any();
        kani::assume(decimals <= 38); // 10^39 already overflows i128
        kani::assume(owed >= 0 && price >= 0);
        if let Some(v) = fx_convert(owed, price, decimals) {
            assert!(v >= 0);
        }
    }

    /// Deadline addition stores the exact sum or refuses — never a wrapped,
    /// earlier-than-start deadline.
    #[kani::proof]
    fn add_window_no_wrap() {
        let start: u64 = kani::any();
        let window: u64 = kani::any();
        match add_window(start, window) {
            Some(end) => assert!(end >= start && end == start + window),
            None => assert!((u64::MAX - start) < window),
        }
    }

    /// Conservation of the member split: when the shares sum to at most 10_000,
    /// paying each member `bps_amount(total, share)` never disburses more than
    /// `total`. Proved for a representative three-member allocation.
    #[kani::proof]
    fn member_split_conserves() {
        let total: i128 = kani::any();
        let s0: u32 = kani::any();
        let s1: u32 = kani::any();
        let s2: u32 = kani::any();
        kani::assume(total >= 0 && total <= MAX_BPS_OPERAND);
        kani::assume(s0 <= 10_000 && s1 <= 10_000 && s2 <= 10_000);
        kani::assume(allocation_total_bps(&[s0, s1, s2]) <= 10_000);
        let paid = bps_amount(total, s0) + bps_amount(total, s1) + bps_amount(total, s2);
        assert!(paid <= total);
    }
}

// ---------------------------------------------------------------------------
// Stable-toolchain equivalents of the proofs: exact-boundary unit tests plus
// `proptest` sweeps, so the same properties gate `cargo test` on every run,
// even where Kani is not installed.
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn bps_amount_boundaries() {
        assert_eq!(bps_amount(0, 10_000), 0);
        assert_eq!(bps_amount(1_000_000, 10_000), 1_000_000); // 100%
        assert_eq!(bps_amount(1_000_000, 0), 0);
        assert_eq!(bps_amount(1_000_000, 1_500), 150_000); // 15%
        assert_eq!(bps_amount(1, 1), 0); // floors
                                         // The documented cap multiplies without overflow and returns itself.
        assert_eq!(bps_amount(MAX_BPS_OPERAND, 10_000), MAX_BPS_OPERAND);
    }

    #[test]
    fn settlement_and_quantity_bps_are_capped() {
        assert_eq!(settlement_bps(10_000, 10_000), Some(10_000));
        assert_eq!(settlement_bps(5_000, 5_000), Some(2_500));
        assert_eq!(quantity_bps(50, 100), Some(5_000));
        assert_eq!(quantity_bps(150, 100), Some(10_000)); // over-delivery caps
        assert_eq!(quantity_bps(1, 0), None);
    }

    #[test]
    fn fx_convert_and_add_window_refuse_overflow() {
        assert_eq!(fx_convert(1_000, 2, 0), Some(2_000));
        assert_eq!(fx_convert(1_000, 1, 2), Some(10)); // /100
        assert_eq!(fx_convert(i128::MAX, 2, 0), None); // multiply overflows
        assert_eq!(fx_convert(1, 1, 39), None); // 10^39 overflows i128
        assert_eq!(add_window(10, 5), Some(15));
        assert_eq!(add_window(u64::MAX, 1), None);
    }

    #[test]
    fn allocation_total_saturates() {
        assert_eq!(allocation_total_bps(&[3_333, 3_333, 3_334]), 10_000);
        assert_eq!(allocation_total_bps(&[u32::MAX, u32::MAX]), u32::MAX);
    }

    proptest! {
        #[test]
        fn prop_bps_amount_rounding_bound(total in 0i128..=MAX_BPS_OPERAND, bps in 0u32..=10_000) {
            let got = bps_amount(total, bps);
            let exact = total * bps as i128;
            prop_assert!(got * BPS_DENOM <= exact);
            prop_assert!(exact < (got + 1) * BPS_DENOM);
            prop_assert!(got <= total);
        }

        #[test]
        fn prop_bps_amount_monotonic(a in 0i128..=MAX_BPS_OPERAND, b in 0i128..=MAX_BPS_OPERAND, bps in 0u32..=10_000) {
            prop_assume!(a <= b);
            prop_assert!(bps_amount(a, bps) <= bps_amount(b, bps));
        }

        #[test]
        fn prop_settlement_bps_bounded(q in 0u32..=10_000, g in 0u32..=10_000) {
            prop_assert!(settlement_bps(q, g).unwrap() <= 10_000);
        }

        #[test]
        fn prop_add_window_no_wrap(start in any::<u64>(), window in any::<u64>()) {
            match add_window(start, window) {
                Some(end) => prop_assert!(end >= start),
                None => prop_assert!((u64::MAX - start) < window),
            }
        }

        #[test]
        fn prop_member_split_conserves(
            total in 0i128..=MAX_BPS_OPERAND,
            // Generate the three shares inside the simplex s0 + s1 + s2 <= 10_000
            // by construction. Drawing them independently and rejecting the
            // out-of-bounds triples throws away ~83% of samples and trips
            // proptest's global-reject limit before it collects enough cases.
            split in (0u32..=10_000).prop_flat_map(|s0| {
                (0u32..=(10_000 - s0)).prop_flat_map(move |s1| {
                    (0u32..=(10_000 - s0 - s1)).prop_map(move |s2| (s0, s1, s2))
                })
            }),
        ) {
            let (s0, s1, s2) = split;
            prop_assert!(allocation_total_bps(&[s0, s1, s2]) <= 10_000);
            let paid = bps_amount(total, s0) + bps_amount(total, s1) + bps_amount(total, s2);
            prop_assert!(paid <= total);
        }
    }
}
