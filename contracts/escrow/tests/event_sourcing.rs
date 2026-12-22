//! Issue #216 — Prove the event stream is enough to rebuild a commitment's
//! state without reading storage.
//! Because `env.events().all()` returns events from the **last invocation
//! only**, each test accumulates events into a `Vec` after every call.
//! The reducer folds that accumulated log into an `IndexerView` and asserts
//! that every event-derivable field matches the value returned by
//! `get_commitment()`.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::world;
use harvestlock_escrow::{Status, StatusChanged};
use soroban_sdk::testutils::Events as _;
use soroban_sdk::{Address, Env, Event as _};

// ---------------------------------------------------------------------------
// EventLog — accumulated across invocations

struct EventLog(std::vec::Vec<soroban_sdk::xdr::ContractEvent>);

impl EventLog {
    fn new() -> Self {
        Self(std::vec::Vec::new())
    }

    /// Drain events from the last invocation into the log.
    fn collect(&mut self, env: &Env, contract: &Address) {
        let filtered = env.events().all().filter_by_contract(contract);
        self.0.extend_from_slice(filtered.events());
    }
}

// ---------------------------------------------------------------------------
// IndexerView — what a pure-event indexer can know about a commitment

#[derive(Debug, Default)]
struct IndexerView {
    status: Option<Status>,
}

/// Probe all statuses to find a match against the topic.
fn all_statuses() -> &'static [Status] {
    &[
        Status::Draft,
        Status::Locked,
        Status::Advance1Released,
        Status::CheckpointPassed,
        Status::Advance2Released,
        Status::ReadyForDelivery,
        Status::Delivered,
        Status::Settled,
        Status::Cancelled,
        Status::Defaulted,
        Status::Forfeited,
        Status::Disputed,
    ]
}

// ---------------------------------------------------------------------------
// Reducer

fn fold_log(log: &EventLog, env: &Env, contract: &Address) -> IndexerView {
    use soroban_sdk::xdr::{ContractEventBody, ScVal};
    let mut view = IndexerView::default();

    for event in &log.0 {
        let ContractEventBody::V0(body) = &event.body else {
            continue;
        };
        let Some(ScVal::Symbol(sym)) = body.topics.first() else {
            continue;
        };
        let sym_bytes: &[u8] = sym.as_ref();

        match sym_bytes {
            b"status_changed" => {
                if let Some(to_topic) = body.topics.get(2) {
                    for &s in all_statuses() {
                        let probe = StatusChanged {
                            from: Status::Draft,
                            to: s,
                        };
                        let probe_event = probe.to_xdr(env, contract);
                        if let ContractEventBody::V0(pb) = &probe_event.body {
                            if pb.topics.get(2) == Some(to_topic) {
                                view.status = Some(s);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    view
}

// ---------------------------------------------------------------------------
// Tests

#[test]
fn projection_equals_get_commitment_on_happy_path() {
    let scene = world(1500, 1500);
    let contract = &scene.contract;

    // Lock
    contract.lock();
    let mut log = EventLog::new();
    log.collect(&scene.env, &scene.contract.address);

    // Release advance 1
    contract.release_advance_1();
    log.collect(&scene.env, &scene.contract.address);

    // Claim advance 1
    contract.claim_advance_1();
    log.collect(&scene.env, &scene.contract.address);

    // Mark checkpoint
    contract.mark_checkpoint();
    log.collect(&scene.env, &scene.contract.address);

    // Release advance 2
    contract.release_advance_2();
    log.collect(&scene.env, &scene.contract.address);

    // Claim advance 2
    contract.claim_advance_2();
    log.collect(&scene.env, &scene.contract.address);

    // Ready for delivery
    contract.ready_for_delivery();
    log.collect(&scene.env, &scene.contract.address);

    // Fund remainder
    contract.fund_remainder();
    log.collect(&scene.env, &scene.contract.address);

    // Confirm delivery
    contract.confirm_delivery(&1, &0);
    log.collect(&scene.env, &scene.contract.address);

    // Settle
    contract.settle();
    log.collect(&scene.env, &scene.contract.address);

    // Verify projection matches get_commitment
    let indexer_view = fold_log(&log, &scene.env, &scene.contract.address);
    let commitment = scene.contract.get_commitment();

    assert_eq!(indexer_view.status, Some(commitment.status));
}
