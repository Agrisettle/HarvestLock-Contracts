//! #474 — structured whole-lifecycle sequence fuzz target.
//!
//! Thin cargo-fuzz entry point; the harness and its invariant checks live in
//! `src/lib.rs::run_lifecycle` so they can also be smoke-tested with
//! `cargo test --lib` on stable (no nightly, sanitizer, or libFuzzer runtime
//! needed). Unlike `entry_points`, which fuzzes a single call's arguments, this
//! decodes the byte stream into a *sequence* of (time jump, method) steps
//! against one escrow instance and asserts value conservation and the
//! commitment invariants after every step.

#![no_main]

use harvestlock_escrow_fuzz::run_lifecycle;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if !data.is_empty() {
        run_lifecycle(data);
    }
});
