//! #464 — what passkey (secp256r1/WebAuthn) verification costs the
//! cooperative account: 1, 2 and 3 signatures, with and without the spending
//! policy's allowance check, recorded in `docs/gas-costs.md`.
//!
//! Same harness as the escrow's `tests/budget.rs` (#222): the host's own cost
//! model, native Rust under the test env, meter reset immediately before the
//! one measured call, a fresh account per row so no earlier call (a spend
//! record, a used nonce) changes a later figure. Every signer is a passkey.
//!
//! Two kinds of call, so the policy's part can be read off:
//!
//! - a cooperative call on another contract (`claim_advance_1` is on
//!   `lead_functions`, `bind_member_wallet` is not and needs the co-signer):
//!   the policy only matches the name, it reads no spend record;
//! - a token `transfer` out of the account: with the lead alone the
//!   allowance check reads the asset's rolling window and records the spend;
//!   with the co-signer it is classified as an outflow and the allowance is
//!   skipped.
//!
//! Each kind also has a row with the account's auth mocked (no
//! `__check_auth` at all), so the difference is what authorizing through the
//! account costs.
//!
//! The rendered table is committed in `docs/gas-costs.md` between the
//! `coop-account-budget` markers; [`table_in_gas_costs_is_current`] fails if
//! it drifts. After a change that moves a number, regenerate and review:
//!
//! ```text
//! BLESS_COOP_BUDGET=1 cargo test -p harvestlock-coop-account --test passkey_costs
//! ```
//!
//! The figures are a floor, as `docs/gas-costs.md` explains: the P-256 and
//! SHA-256 host functions and storage are metered as on chain, but the
//! account's own byte handling (the challenge search, base64url) runs natively
//! and is not.

mod support;

use harvestlock_coop_account::MAX_WINDOW_SPENDS;
use soroban_sdk::testutils::{MockAuth, MockAuthInvoke};
use soroban_sdk::{IntoVal, Symbol, Val, Vec};
use support::*;

/// Per-transaction network limits, as `contracts/escrow/tests/resource_limits.rs`
/// records them (#224, testnet `ConfigSetting`, 2026-11-24).
const TX_MAX_INSTRUCTIONS: u64 = 400_000_000;
const TX_MEMORY_LIMIT_BYTES: u64 = 41_943_040;
/// Same bound `resource_limits.rs` asserts: half the network limit.
const LIMIT_FRACTION_PERCENT: u64 = 50;

const AMOUNT: i128 = 1_000;

struct Row {
    call: &'static str,
    signatures: &'static str,
    policy: &'static str,
    cpu: u64,
    mem: u64,
}

fn metered(c: &Coop, call: impl FnOnce()) -> (u64, u64) {
    c.env.cost_estimate().budget().reset_unlimited();
    call();
    let b = c.env.cost_estimate().budget();
    (b.cpu_instruction_cost(), b.memory_bytes_cost())
}

fn target_invoke<'a>(c: &'a Coop, fn_name: &'a str) -> MockAuthInvoke<'a> {
    MockAuthInvoke {
        contract: &c.target,
        fn_name,
        args: (c.account.clone(),).into_val(&c.env),
        sub_invokes: &[],
    }
}

fn transfer_invoke(c: &Coop) -> MockAuthInvoke<'_> {
    MockAuthInvoke {
        contract: &c.token.address,
        fn_name: "transfer",
        args: (c.account.clone(), c.payee.clone(), AMOUNT).into_val(&c.env),
        sub_invokes: &[],
    }
}

fn invoke_target(c: &Coop, fn_name: &str) {
    let args: Vec<Val> = (c.account.clone(),).into_val(&c.env);
    let _: u32 = c
        .env
        .invoke_contract(&c.target, &Symbol::new(&c.env, fn_name), args);
}

/// `fn_name` on the target, authorized by `who` (or mocked when empty).
fn call(fn_name: &'static str, who: &[Who]) -> (u64, u64) {
    let c = Coop::deploy(true);
    let invoke = target_invoke(&c, fn_name);
    if who.is_empty() {
        c.env.mock_auths(&[MockAuth {
            address: &c.account,
            invoke: &invoke,
        }]);
    } else {
        c.env.set_auths(&[c.entry(&invoke, &c.by(who))]);
    }
    metered(&c, || invoke_target(&c, fn_name))
}

/// A transfer out to the allow-listed payee, authorized by `who` (or mocked
/// when empty), after `earlier` lead-alone spends already in the window.
fn transfer(who: &[Who], earlier: u32) -> (u64, u64) {
    let c = Coop::deploy(true);
    for _ in 0..earlier {
        assert!(c.send_as(&c.payee.clone(), 1, &c.by(&[Who::Lead])));
    }
    let invoke = transfer_invoke(&c);
    if who.is_empty() {
        c.env.mock_auths(&[MockAuth {
            address: &c.account,
            invoke: &invoke,
        }]);
    } else {
        c.env.set_auths(&[c.entry(&invoke, &c.by(who))]);
    }
    let before = c.token.balance(&c.payee);
    let cost = metered(&c, || c.token.transfer(&c.account, &c.payee, &AMOUNT));
    assert_eq!(c.token.balance(&c.payee), before + AMOUNT);
    cost
}

/// `initiate_recovery` approved by `who`.
fn initiate(who: &[Who]) -> (u64, u64) {
    let c = Coop::deploy(true);
    let new_lead = Passkey::new(60).signer(&c.env);
    let invoke = MockAuthInvoke {
        contract: &c.account,
        fn_name: "initiate_recovery",
        args: (new_lead.clone(),).into_val(&c.env),
        sub_invokes: &[],
    };
    c.env.set_auths(&[c.entry(&invoke, &c.by(who))]);
    let cost = metered(&c, || {
        c.client.initiate_recovery(&new_lead);
    });
    assert!(c.client.pending_recovery().is_some());
    cost
}

fn measure_all() -> std::vec::Vec<Row> {
    use Who::*;
    let full = MAX_WINDOW_SPENDS - 1;
    let mut rows = std::vec::Vec::new();
    let mut push = |call, signatures, policy, (cpu, mem): (u64, u64)| {
        rows.push(Row {
            call,
            signatures,
            policy,
            cpu,
            mem,
        })
    };
    push(
        "`claim_advance_1` (on `lead_functions`)",
        "none (auth mocked)",
        "—",
        call("claim_advance_1", &[]),
    );
    push(
        "`claim_advance_1` (on `lead_functions`)",
        "1 (lead)",
        "name match only",
        call("claim_advance_1", &[Lead]),
    );
    push(
        "`bind_member_wallet` (not on the list)",
        "2 (lead + co-signer)",
        "name match only",
        call("bind_member_wallet", &[Lead, CoSigner]),
    );
    push(
        "`bind_member_wallet` (not on the list)",
        "3 (lead + co-signer + officer)",
        "name match only",
        call("bind_member_wallet", &[Lead, CoSigner, Officer]),
    );
    push(
        "`transfer` out to an allow-listed payee",
        "none (auth mocked)",
        "—",
        transfer(&[], 0),
    );
    push(
        "`transfer` out to an allow-listed payee",
        "1 (lead)",
        "allowance check, empty window",
        transfer(&[Lead], 0),
    );
    push(
        "`transfer` out to an allow-listed payee",
        "1 (lead)",
        "allowance check, 31 earlier spends in the window",
        transfer(&[Lead], full),
    );
    push(
        "`transfer` out to an allow-listed payee",
        "2 (lead + co-signer)",
        "outflow rule, allowance skipped",
        transfer(&[Lead, CoSigner], 0),
    );
    push(
        "`transfer` out to an allow-listed payee",
        "3 (lead + co-signer + officer)",
        "outflow rule, allowance skipped",
        transfer(&[Lead, CoSigner, Officer], 0),
    );
    push(
        "`initiate_recovery`",
        "2 recovery",
        "—",
        initiate(&[CoSigner, Officer]),
    );
    push(
        "`initiate_recovery`",
        "3 recovery",
        "—",
        initiate(&[CoSigner, Warehouse, Officer]),
    );
    rows
}

fn pct(value: u64, limit: u64) -> std::string::String {
    std::format!("{:.2}%", value as f64 * 100.0 / limit as f64)
}

fn render(rows: &[Row]) -> std::string::String {
    let mut out = std::string::String::from(
        "| Call | Signatures | Spending policy | CPU instructions | % of tx CPU limit | Memory bytes | % of tx memory limit |\n\
         |---|---|---|---:|---:|---:|---:|\n",
    );
    for r in rows {
        out.push_str(&std::format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            r.call,
            r.signatures,
            r.policy,
            r.cpu,
            pct(r.cpu, TX_MAX_INSTRUCTIONS),
            r.mem,
            pct(r.mem, TX_MEMORY_LIMIT_BYTES)
        ));
    }
    out
}

/// Every row stays under half the per-transaction limits, so a cooperative
/// call can carry three passkey signatures and still leave the escrow call it
/// authorizes most of the transaction. Also pins the shape: each passkey adds
/// cost, and a full spend window costs more than an empty one.
#[test]
fn passkey_auth_stays_within_half_the_transaction_limits() {
    let rows = measure_all();
    for r in &rows {
        assert!(
            r.cpu * 100 <= TX_MAX_INSTRUCTIONS * LIMIT_FRACTION_PERCENT,
            "{} / {}: {} instructions exceeds {LIMIT_FRACTION_PERCENT}% of the tx limit",
            r.call,
            r.signatures,
            r.cpu
        );
        assert!(
            r.mem * 100 <= TX_MEMORY_LIMIT_BYTES * LIMIT_FRACTION_PERCENT,
            "{} / {}: {} bytes exceeds {LIMIT_FRACTION_PERCENT}% of the tx memory limit",
            r.call,
            r.signatures,
            r.mem
        );
    }
    let cpu = |i: usize| rows[i].cpu;
    // Calls: mocked < 1 < 2 < 3 passkeys.
    assert!(cpu(0) < cpu(1) && cpu(1) < cpu(2) && cpu(2) < cpu(3));
    // Transfers: mocked < 1 passkey; a full window costs more than an empty
    // one; 2 < 3 passkeys.
    assert!(cpu(4) < cpu(5) && cpu(5) < cpu(6) && cpu(7) < cpu(8));
    // Recovery: 2 < 3 recovery passkeys.
    assert!(cpu(9) < cpu(10));
}

const BEGIN: &str = "<!-- coop-account-budget:begin -->";
const END: &str = "<!-- coop-account-budget:end -->";

#[test]
fn table_in_gas_costs_is_current() {
    let table = render(&measure_all());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/gas-costs.md");
    let doc = std::fs::read_to_string(&path).expect("docs/gas-costs.md exists");
    let start = doc.find(BEGIN).expect("begin marker") + BEGIN.len();
    let end = doc.find(END).expect("end marker");
    if std::env::var("BLESS_COOP_BUDGET").is_ok() {
        let updated = std::format!("{}\n{}\n{}", &doc[..start], table.trim(), &doc[end..]);
        std::fs::write(&path, updated).expect("doc written");
        return;
    }
    assert_eq!(
        doc[start..end].trim(),
        table.trim(),
        "docs/gas-costs.md's passkey table is out of date; regenerate it with \
         BLESS_COOP_BUDGET=1 cargo test -p harvestlock-coop-account --test passkey_costs"
    );
}
