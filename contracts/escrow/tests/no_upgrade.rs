//! #467: the escrow has no upgrade path, and migration is the only way a live
//! commitment reaches new code.
//!
//! `exported_interface.snapshot` lists every exported function. Adding or
//! removing one fails this test until the snapshot is updated in the same
//! change, which makes a new entry point (and so a new way to move funds or
//! code) a visible diff. The WASM itself is checked for the upgrade host
//! functions by `scripts/check-no-upgrade.py`, which the release workflow runs.

use std::collections::BTreeSet;

const SRC: &str = include_str!("../src/lib.rs");
const SNAPSHOT: &str = include_str!("../exported_interface.snapshot");

/// The `pub fn`s of the `#[contractimpl]` block: the contract's exports.
fn exported_functions() -> BTreeSet<String> {
    let start = SRC
        .lines()
        .position(|l| l.trim() == "#[contractimpl]")
        .expect("a #[contractimpl] block");
    SRC.lines()
        .skip(start + 1)
        .take_while(|l| *l != "}")
        .filter_map(|l| l.strip_prefix("    pub fn "))
        .map(|l| l.split('(').next().unwrap().to_string())
        .collect()
}

#[test]
fn the_exported_interface_matches_the_committed_snapshot() {
    let snapshot: BTreeSet<String> = SNAPSHOT
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    assert_eq!(
        exported_functions(),
        snapshot,
        "update contracts/escrow/exported_interface.snapshot with the change"
    );
}

#[test]
fn no_exported_function_replaces_code() {
    for name in exported_functions() {
        for forbidden in ["upgrade", "update_wasm", "set_wasm", "update_code"] {
            assert!(
                !name.contains(forbidden),
                "`{name}` looks like an upgrade entry point"
            );
        }
    }
}

#[test]
fn the_source_never_calls_a_code_replacing_host_function() {
    for forbidden in [
        "update_current_contract_wasm",
        "update_current_contract_executable",
    ] {
        let uses = SRC
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .filter(|l| l.contains(forbidden))
            .count();
        assert_eq!(uses, 0, "`{forbidden}` is used in the escrow source");
    }
}

#[test]
fn migration_is_the_only_entry_point_that_moves_a_commitment() {
    let moving: Vec<String> = exported_functions()
        .into_iter()
        .filter(|n| n.contains("migrat") || n.contains("snapshot"))
        .collect();
    assert_eq!(
        moving,
        ["export_snapshot", "get_migration", "import_snapshot", "migrate_to"]
    );
}
