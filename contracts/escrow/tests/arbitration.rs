//! Integration tests for issues #443, #445, and #446:
//! - #443: partial-split dispute outcome (`resolve_dispute_split`, `SettledBySplit`, rounding & conservation)
//! - #445: on-chain dispute evidence anchoring (`flag_dispute` optional `reason_code`/`evidence_hash`, `add_evidence`, `MAX_DISPUTE_EVIDENCE`)
//! - #446: arbiter fee split, no-show bond, ruling, no-show forfeiture, and early-settlement refunds

#[path = "common/mod.rs"]
mod common;

use common::{deposit_amount, world_in_with_terms, Terms, World, REMAINDER_WINDOW};
use harvestlock_escrow::{
    ArbiterAccepted, ArbiterBondForfeited, ArbiterConfig, ArbiterConfigured, ArbiterFeeFunded,
    ArbitrationPhase, DisputeEnded, DisputeFlagged, DisputeOutcome, DisputeSplitSettled, Error,
    EscrowContract, EscrowContractClient, EvidenceAdded, Payout, Status, MAX_DISPUTE_EVIDENCE,
    MAX_TOTAL_AMOUNT,
};
use soroban_sdk::testutils::{
    Address as _, AuthorizedFunction, EnvTestConfig, Events as _, Ledger as _, MockAuth,
    MockAuthInvoke,
};
use soroban_sdk::{symbol_short, Address, BytesN, Env, Event as _, IntoVal};

fn fresh_env() -> Env {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    env
}

fn fresh_world(terms: Terms) -> World {
    let env = fresh_env();
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    world_in_with_terms(&env, buyer, cooperative, warehouse, terms)
}

fn default_world() -> World {
    fresh_world(Terms::default())
}

fn arbiter_cfg(
    arbiter: Address,
    fee_amount: i128,
    buyer_fee_bps: u32,
    bond_amount: i128,
    ruling_window_secs: u64,
) -> ArbiterConfig {
    ArbiterConfig {
        arbiter,
        fee_amount,
        buyer_fee_bps,
        bond_amount,
        ruling_window_secs,
    }
}

fn escrow_signers(env: &Env, contract_id: &Address) -> std::vec::Vec<Address> {
    env.auths()
        .into_iter()
        .filter(|(_, inv)| {
            matches!(
                &inv.function,
                AuthorizedFunction::Contract((id, _, _)) if id == contract_id
            )
        })
        .map(|(signer, _)| signer)
        .collect()
}

fn last_events_has(w: &World, expected: impl soroban_sdk::Event) -> bool {
    let want = expected.to_xdr(&w.env, &w.contract.address);
    w.env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .iter()
        .any(|e| e == &want)
}

// ===========================================================================
// #443 — Partial-split dispute settlement
// ===========================================================================

#[test]
fn resolve_dispute_split_even_split_conserves_funds_and_emits_events() {
    let w = default_world();
    let initial_buyer = w.token.balance(&w.buyer);
    let deposit = deposit_amount(w.total_amount, 1_500, 1_500);
    assert_eq!(deposit, 300_000);

    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);
    assert_eq!(w.status(), Status::Disputed);

    w.contract.resolve_dispute_split(&5_000);
    assert!(last_events_has(
        &w,
        DisputeSplitSettled {
            outcome: DisputeOutcome::Split,
            cooperative_bps: 5_000,
            cooperative_amount: 150_000,
            buyer_amount: 150_000,
        }
    ));
    assert!(last_events_has(
        &w,
        DisputeEnded {
            outcome: DisputeOutcome::Split,
            restored: Status::SettledBySplit,
        }
    ));
    assert!(last_events_has(
        &w,
        Payout {
            reason: symbol_short!("spl_coop"),
            to: w.cooperative.clone(),
            amount: 150_000,
        }
    ));
    assert!(last_events_has(
        &w,
        Payout {
            reason: symbol_short!("spl_buy"),
            to: w.buyer.clone(),
            amount: 150_000,
        }
    ));

    assert_eq!(w.status(), Status::SettledBySplit);
    let c = w.contract.get_commitment();
    assert_eq!(c.dispute_pre_status, Status::Draft);
    assert_eq!(c.dispute_deadline, 0);
    assert_eq!(w.token.balance(&w.contract.address), 0);
    assert_eq!(w.token.balance(&w.cooperative), 150_000);
    assert_eq!(w.token.balance(&w.buyer), initial_buyer - deposit + 150_000);
    assert_eq!(
        w.token.balance(&w.buyer) + w.token.balance(&w.cooperative),
        initial_buyer
    );
}

#[test]
fn resolve_dispute_split_rounding_dust_goes_to_buyer_and_conserves_every_stroop() {
    // 100% deposit so escrow balance equals exact total_amount for crisp prime checks.
    for (total, bps, want_coop, want_buyer) in [
        (100_003i128, 3_333u32, 33_330i128, 66_673i128),
        (1, 9_999, 0, 1),
        (1, 10_000, 1, 0),
        (3, 3_334, 1, 2),
        (9_999, 1, 0, 9_999),
        (10_000, 1, 1, 9_999),
        (7, 5_000, 3, 4),
    ] {
        let terms = Terms {
            total_amount: total,
            advance1_bps: 10_000,
            advance2_bps: 0,
            ..Terms::default()
        };
        let w = fresh_world(terms);
        w.contract.lock();
        w.contract.flag_dispute(&w.cooperative, &None, &None);
        w.contract.resolve_dispute_split(&bps);

        assert_eq!(w.status(), Status::SettledBySplit);
        assert_eq!(w.token.balance(&w.contract.address), 0);
        assert_eq!(
            w.token.balance(&w.cooperative),
            want_coop,
            "coop share mismatch for total={total}, bps={bps}"
        );
        assert_eq!(
            w.token.balance(&w.buyer),
            want_buyer,
            "buyer share mismatch for total={total}, bps={bps}"
        );
        assert_eq!(want_coop + want_buyer, total);
    }
}

#[test]
fn resolve_dispute_split_extremes_0_bps_and_10000_bps() {
    // 0 bps: 100% to buyer, 0 to cooperative (no spl_coop payout event).
    let w0 = default_world();
    w0.contract.lock();
    w0.contract.flag_dispute(&w0.buyer, &None, &None);
    w0.contract.resolve_dispute_split(&0);
    assert!(last_events_has(
        &w0,
        Payout {
            reason: symbol_short!("spl_buy"),
            to: w0.buyer.clone(),
            amount: 300_000,
        }
    ));
    assert_eq!(w0.status(), Status::SettledBySplit);
    assert_eq!(w0.token.balance(&w0.contract.address), 0);
    assert_eq!(w0.token.balance(&w0.cooperative), 0);
    assert_eq!(w0.token.balance(&w0.buyer), w0.total_amount);

    // 10_000 bps: 100% to cooperative, 0 to buyer.
    let w1 = default_world();
    w1.contract.lock();
    w1.contract.flag_dispute(&w1.buyer, &None, &None);
    w1.contract.resolve_dispute_split(&10_000);
    assert!(last_events_has(
        &w1,
        Payout {
            reason: symbol_short!("spl_coop"),
            to: w1.cooperative.clone(),
            amount: 300_000,
        }
    ));
    assert_eq!(w1.status(), Status::SettledBySplit);
    assert_eq!(w1.token.balance(&w1.contract.address), 0);
    assert_eq!(w1.token.balance(&w1.cooperative), 300_000);
    assert_eq!(w1.token.balance(&w1.buyer), 700_000);
}

#[test]
fn resolve_dispute_split_with_zero_remaining_balance_and_after_claimed_advances() {
    // Zero remaining balance: both advances claimed, remainder unfunded.
    let w_zero = default_world();
    w_zero.contract.lock();
    w_zero.contract.release_advance_1();
    w_zero.contract.claim_advance_1();
    w_zero.contract.mark_checkpoint();
    w_zero.contract.release_advance_2();
    w_zero.contract.claim_advance_2();
    w_zero.contract.ready_for_delivery();
    assert_eq!(w_zero.token.balance(&w_zero.contract.address), 0);
    w_zero.contract.flag_dispute(&w_zero.buyer, &None, &None);
    w_zero.contract.resolve_dispute_split(&5_000);
    assert_eq!(w_zero.status(), Status::SettledBySplit);
    assert_eq!(w_zero.token.balance(&w_zero.contract.address), 0);
    assert_eq!(w_zero.token.balance(&w_zero.cooperative), 300_000);
    assert_eq!(w_zero.token.balance(&w_zero.buyer), 700_000);

    // Claimed advances are never clawed back; split applies only to remaining escrow.
    let w = default_world();
    w.drive_to_delivered();
    assert_eq!(w.token.balance(&w.cooperative), 300_000);
    assert_eq!(w.token.balance(&w.contract.address), 700_000);
    w.contract.flag_dispute(&w.buyer, &None, &None);
    w.contract.resolve_dispute_split(&4_000); // 40% of 700_000 = 280_000 to coop, 420_000 to buyer
    assert_eq!(w.status(), Status::SettledBySplit);
    assert_eq!(w.token.balance(&w.contract.address), 0);
    assert_eq!(w.token.balance(&w.cooperative), 300_000 + 280_000);
    assert_eq!(w.token.balance(&w.buyer), 420_000);
    assert_eq!(
        w.token.balance(&w.cooperative) + w.token.balance(&w.buyer),
        w.total_amount
    );
}

#[test]
fn resolve_dispute_split_guards_and_terminal_barricade() {
    let w = default_world();
    assert_eq!(
        w.contract.try_resolve_dispute_split(&5_000),
        Err(Ok(Error::InvalidState))
    );
    w.contract.lock();
    assert_eq!(
        w.contract.try_resolve_dispute_split(&5_000),
        Err(Ok(Error::InvalidState))
    );
    w.contract.flag_dispute(&w.buyer, &None, &None);
    assert_eq!(
        w.contract.try_resolve_dispute_split(&10_001),
        Err(Ok(Error::InvalidBps))
    );
    assert_eq!(
        w.contract.try_resolve_dispute_split(&u32::MAX),
        Err(Ok(Error::InvalidBps))
    );
    assert_eq!(w.status(), Status::Disputed);

    w.contract.resolve_dispute_split(&5_000);
    assert_eq!(w.status(), Status::SettledBySplit);

    // Terminal barricade: no state-changing call succeeds from SettledBySplit.
    let hash = BytesN::from_array(&w.env, &[1u8; 32]);
    assert_eq!(w.contract.try_lock(), Err(Ok(Error::InvalidState)));
    assert_eq!(w.contract.try_cancel(), Err(Ok(Error::InvalidState)));
    assert_eq!(w.contract.try_settle(), Err(Ok(Error::InvalidState)));
    assert_eq!(
        w.contract.try_flag_dispute(&w.buyer, &None, &None),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_add_evidence(&w.buyer, &hash),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_resolve_dispute(),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_resolve_dispute_split(&5_000),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_expire_dispute_window(),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_fund_arbiter_fee(&w.buyer),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_accept_arbitration(),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_arbiter_rule_split(&5_000),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.try_forfeit_arbiter_bond(),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn resolve_dispute_split_requires_buyer_and_cooperative_auth() {
    let w = default_world();
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);

    let inv = MockAuthInvoke {
        contract: &w.contract.address,
        fn_name: "resolve_dispute_split",
        args: (5_000u32,).into_val(&w.env),
        sub_invokes: &[],
    };

    // Buyer alone fails.
    w.env.mock_auths(&[MockAuth {
        address: &w.buyer,
        invoke: &inv,
    }]);
    assert!(w.contract.try_resolve_dispute_split(&5_000).is_err());

    // Cooperative alone fails.
    w.env.mock_auths(&[MockAuth {
        address: &w.cooperative,
        invoke: &inv,
    }]);
    assert!(w.contract.try_resolve_dispute_split(&5_000).is_err());

    // Warehouse alone fails.
    w.env.mock_auths(&[MockAuth {
        address: &w.warehouse,
        invoke: &inv,
    }]);
    assert!(w.contract.try_resolve_dispute_split(&5_000).is_err());

    // Both buyer and cooperative succeed.
    w.env.mock_auths(&[
        MockAuth {
            address: &w.buyer,
            invoke: &inv,
        },
        MockAuth {
            address: &w.cooperative,
            invoke: &inv,
        },
    ]);
    w.contract.resolve_dispute_split(&5_000);
    assert_eq!(w.status(), Status::SettledBySplit);

    // Shared buyer == cooperative succeeds with a single signature.
    let env = fresh_env();
    let shared = Address::generate(&env);
    let wh = Address::generate(&env);
    let w_shared = world_in_with_terms(&env, shared.clone(), shared.clone(), wh, Terms::default());
    w_shared.contract.lock();
    w_shared.contract.flag_dispute(&shared, &None, &None);
    let inv_shared = MockAuthInvoke {
        contract: &w_shared.contract.address,
        fn_name: "resolve_dispute_split",
        args: (2_500u32,).into_val(&env),
        sub_invokes: &[],
    };
    env.mock_auths(&[MockAuth {
        address: &shared,
        invoke: &inv_shared,
    }]);
    w_shared.contract.resolve_dispute_split(&2_500);
    assert_eq!(w_shared.status(), Status::SettledBySplit);
}

// ===========================================================================
// #445 — On-chain dispute evidence anchoring
// ===========================================================================

#[test]
fn flag_dispute_optional_reason_code_and_evidence_hash() {
    let w = default_world();
    w.contract.lock();
    assert_eq!(w.contract.get_dispute_evidence().len(), 0);

    w.set_time(123);
    let h1 = BytesN::from_array(&w.env, &[0xAAu8; 32]);
    w.contract
        .flag_dispute(&w.buyer, &Some(42), &Some(h1.clone()));
    assert!(last_events_has(
        &w,
        EvidenceAdded {
            submitter: w.buyer.clone(),
            evidence_hash: h1.clone(),
            index: 0,
        }
    ));
    assert!(last_events_has(
        &w,
        DisputeFlagged {
            flagger: w.buyer.clone(),
            pre_status: Status::Locked,
            deadline: 123 + REMAINDER_WINDOW,
            reason_code: Some(42),
        }
    ));

    let evidence = w.contract.get_dispute_evidence();
    assert_eq!(evidence.len(), 1);
    let entry = evidence.get(0).unwrap();
    assert_eq!(entry.submitter, w.buyer);
    assert_eq!(entry.evidence_hash, h1);
    assert_eq!(entry.submitted_at, 123);
}

#[test]
fn add_evidence_accepts_all_parties_rejects_non_parties_and_wrong_state() {
    let w = default_world();
    let hash = BytesN::from_array(&w.env, &[0x11u8; 32]);

    // Wrong states before Disputed.
    assert_eq!(
        w.contract.try_add_evidence(&w.buyer, &hash),
        Err(Ok(Error::InvalidState))
    );
    w.contract.lock();
    assert_eq!(
        w.contract.try_add_evidence(&w.buyer, &hash),
        Err(Ok(Error::InvalidState))
    );

    w.contract.flag_dispute(&w.buyer, &None, &None);

    // Non-party rejected.
    let stranger = Address::generate(&w.env);
    assert_eq!(
        w.contract.try_add_evidence(&stranger, &hash),
        Err(Ok(Error::NotAParty))
    );

    // All three named parties can anchor evidence with distinct timestamps & indices.
    let h_buyer = BytesN::from_array(&w.env, &[1u8; 32]);
    let h_coop = BytesN::from_array(&w.env, &[2u8; 32]);
    let h_wh = BytesN::from_array(&w.env, &[3u8; 32]);

    w.set_time(10);
    w.contract.add_evidence(&w.buyer, &h_buyer);
    assert!(last_events_has(
        &w,
        EvidenceAdded {
            submitter: w.buyer.clone(),
            evidence_hash: h_buyer.clone(),
            index: 0,
        }
    ));

    w.set_time(20);
    w.contract.add_evidence(&w.cooperative, &h_coop);
    assert!(last_events_has(
        &w,
        EvidenceAdded {
            submitter: w.cooperative.clone(),
            evidence_hash: h_coop.clone(),
            index: 1,
        }
    ));

    w.set_time(30);
    w.contract.add_evidence(&w.warehouse, &h_wh);
    assert!(last_events_has(
        &w,
        EvidenceAdded {
            submitter: w.warehouse.clone(),
            evidence_hash: h_wh.clone(),
            index: 2,
        }
    ));

    let list = w.contract.get_dispute_evidence();
    assert_eq!(list.len(), 3);
    assert_eq!(list.get(0).unwrap().submitter, w.buyer);
    assert_eq!(list.get(0).unwrap().submitted_at, 10);
    assert_eq!(list.get(1).unwrap().submitter, w.cooperative);
    assert_eq!(list.get(1).unwrap().submitted_at, 20);
    assert_eq!(list.get(2).unwrap().submitter, w.warehouse);
    assert_eq!(list.get(2).unwrap().submitted_at, 30);

    // Wrong signer fails auth.
    let h4 = BytesN::from_array(&w.env, &[4u8; 32]);
    let inv = MockAuthInvoke {
        contract: &w.contract.address,
        fn_name: "add_evidence",
        args: (w.buyer.clone(), h4.clone()).into_val(&w.env),
        sub_invokes: &[],
    };
    w.env.mock_auths(&[MockAuth {
        address: &w.cooperative,
        invoke: &inv,
    }]);
    assert!(w.contract.try_add_evidence(&w.buyer, &h4).is_err());
}

#[test]
fn evidence_cap_enforced_across_add_evidence_and_flag_dispute() {
    let w = default_world();
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);

    for i in 0..MAX_DISPUTE_EVIDENCE {
        let h = BytesN::from_array(&w.env, &[i as u8; 32]);
        w.contract.add_evidence(&w.buyer, &h);
    }
    assert_eq!(
        w.contract.get_dispute_evidence().len(),
        MAX_DISPUTE_EVIDENCE
    );

    // 17th entry rejected.
    let extra = BytesN::from_array(&w.env, &[0xFFu8; 32]);
    assert_eq!(
        w.contract.try_add_evidence(&w.cooperative, &extra),
        Err(Ok(Error::EvidenceCapReached))
    );

    // After resolving, re-flagging WITH an evidence hash must reject cleanly without changing status.
    w.contract.resolve_dispute();
    assert_eq!(w.status(), Status::Locked);
    assert_eq!(
        w.contract
            .try_flag_dispute(&w.buyer, &Some(1), &Some(extra)),
        Err(Ok(Error::EvidenceCapReached))
    );
    assert_eq!(w.status(), Status::Locked);

    // Re-flagging WITHOUT an evidence hash still succeeds.
    w.contract.flag_dispute(&w.buyer, &Some(2), &None);
    assert_eq!(w.status(), Status::Disputed);
}

#[test]
fn get_dispute_evidence_rejects_uninitialized() {
    let env = fresh_env();
    let id = env.register(EscrowContract, ());
    let client = EscrowContractClient::new(&env, &id);
    assert_eq!(
        client.try_get_dispute_evidence(),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_get_arbiter_config(),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_get_arbitration_state(),
        Err(Ok(Error::NotInitialized))
    );
}

// ===========================================================================
// #446 — Arbiter fee and no-show bond
// ===========================================================================

#[test]
fn configure_arbitration_validation_immutability_and_auth() {
    let w = default_world();
    let arbiter = Address::generate(&w.env);
    assert_eq!(w.contract.get_arbiter_config(), None);
    assert_eq!(
        w.contract.get_arbitration_state().phase,
        ArbitrationPhase::None
    );

    // Invalid configs.
    assert_eq!(
        w.contract
            .try_configure_arbitration(&arbiter_cfg(arbiter.clone(), -1, 5_000, 100, 60)),
        Err(Ok(Error::InvalidArbiterConfig))
    );
    assert_eq!(
        w.contract.try_configure_arbitration(&arbiter_cfg(
            arbiter.clone(),
            MAX_TOTAL_AMOUNT + 1,
            5_000,
            100,
            60
        )),
        Err(Ok(Error::InvalidArbiterConfig))
    );
    assert_eq!(
        w.contract
            .try_configure_arbitration(&arbiter_cfg(arbiter.clone(), 100, 5_000, -1, 60)),
        Err(Ok(Error::InvalidArbiterConfig))
    );
    assert_eq!(
        w.contract.try_configure_arbitration(&arbiter_cfg(
            arbiter.clone(),
            100,
            5_000,
            MAX_TOTAL_AMOUNT + 1,
            60
        )),
        Err(Ok(Error::InvalidArbiterConfig))
    );
    assert_eq!(
        w.contract
            .try_configure_arbitration(&arbiter_cfg(arbiter.clone(), 100, 10_001, 100, 60)),
        Err(Ok(Error::InvalidArbiterConfig))
    );
    assert_eq!(
        w.contract
            .try_configure_arbitration(&arbiter_cfg(arbiter.clone(), 100, 5_000, 100, 0)),
        Err(Ok(Error::InvalidArbiterConfig))
    );
    assert_eq!(
        w.contract
            .try_configure_arbitration(&arbiter_cfg(w.buyer.clone(), 100, 5_000, 100, 60)),
        Err(Ok(Error::InvalidArbiterConfig))
    );
    assert_eq!(
        w.contract.try_configure_arbitration(&arbiter_cfg(
            w.cooperative.clone(),
            100,
            5_000,
            100,
            60
        )),
        Err(Ok(Error::InvalidArbiterConfig))
    );

    let valid = arbiter_cfg(arbiter.clone(), 10_000, 5_000, 20_000, 86_400);
    // Buyer alone cannot configure.
    let inv = MockAuthInvoke {
        contract: &w.contract.address,
        fn_name: "configure_arbitration",
        args: (valid.clone(),).into_val(&w.env),
        sub_invokes: &[],
    };
    w.env.mock_auths(&[MockAuth {
        address: &w.buyer,
        invoke: &inv,
    }]);
    assert!(w.contract.try_configure_arbitration(&valid).is_err());

    // Buyer + cooperative succeed.
    w.env.mock_auths(&[
        MockAuth {
            address: &w.buyer,
            invoke: &inv,
        },
        MockAuth {
            address: &w.cooperative,
            invoke: &inv,
        },
    ]);
    w.contract.configure_arbitration(&valid);
    assert!(last_events_has(
        &w,
        ArbiterConfigured {
            arbiter: arbiter.clone(),
            fee_amount: 10_000,
            buyer_fee_bps: 5_000,
            bond_amount: 20_000,
            ruling_window_secs: 86_400,
        }
    ));
    assert_eq!(w.contract.get_arbiter_config(), Some(valid.clone()));

    // Second configure rejected.
    w.env.mock_all_auths();
    assert_eq!(
        w.contract.try_configure_arbitration(&valid),
        Err(Ok(Error::ArbiterAlreadyConfigured))
    );

    // Outside Draft rejected.
    let w2 = default_world();
    w2.contract.lock();
    let valid2 = arbiter_cfg(Address::generate(&w2.env), 10_000, 5_000, 20_000, 86_400);
    assert_eq!(
        w2.contract.try_configure_arbitration(&valid2),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn arbiter_methods_reject_when_unconfigured() {
    let w = default_world();
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);

    assert_eq!(
        w.contract.try_fund_arbiter_fee(&w.buyer),
        Err(Ok(Error::ArbiterNotConfigured))
    );
    assert_eq!(
        w.contract.try_accept_arbitration(),
        Err(Ok(Error::ArbiterNotConfigured))
    );
    assert_eq!(
        w.contract.try_arbiter_rule_split(&5_000),
        Err(Ok(Error::ArbiterNotConfigured))
    );
    assert_eq!(
        w.contract.try_forfeit_arbiter_bond(),
        Err(Ok(Error::ArbiterNotConfigured))
    );
}

#[test]
fn fund_arbiter_fee_covers_all_split_shapes_and_guards() {
    // 1. Odd fee split (10_001 at 3_333 bps -> buyer 3_333, coop 6_668)
    let w = default_world();
    let arbiter = Address::generate(&w.env);
    w.contract
        .configure_arbitration(&arbiter_cfg(arbiter.clone(), 10_001, 3_333, 5_000, 1_000));
    w.token_admin.mint(&w.cooperative, &10_000);
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);

    // Warehouse & stranger rejected.
    assert_eq!(
        w.contract.try_fund_arbiter_fee(&w.warehouse),
        Err(Ok(Error::NotAParty))
    );
    assert_eq!(
        w.contract.try_fund_arbiter_fee(&arbiter),
        Err(Ok(Error::NotAParty))
    );

    // Buyer pays first.
    w.contract.fund_arbiter_fee(&w.buyer);
    assert!(last_events_has(
        &w,
        ArbiterFeeFunded {
            payer: w.buyer.clone(),
            amount: 3_333,
            fully_funded: false,
        }
    ));
    let st = w.contract.get_arbitration_state();
    assert_eq!(st.phase, ArbitrationPhase::Funding);
    assert!(st.buyer_fee_funded);
    assert!(!st.cooperative_fee_funded);
    assert_eq!(st.buyer_fee_paid, 3_333);
    assert_eq!(st.cooperative_fee_paid, 0);

    // Buyer cannot double-pay; arbiter cannot accept before coop pays.
    assert_eq!(
        w.contract.try_fund_arbiter_fee(&w.buyer),
        Err(Ok(Error::ArbiterFeeAlreadyFunded))
    );
    assert_eq!(
        w.contract.try_accept_arbitration(),
        Err(Ok(Error::ArbiterFeeNotFunded))
    );

    // Coop pays remainder.
    w.contract.fund_arbiter_fee(&w.cooperative);
    assert!(last_events_has(
        &w,
        ArbiterFeeFunded {
            payer: w.cooperative.clone(),
            amount: 6_668,
            fully_funded: true,
        }
    ));
    let st2 = w.contract.get_arbitration_state();
    assert_eq!(st2.phase, ArbitrationPhase::FeeFunded);
    assert_eq!(st2.buyer_fee_paid + st2.cooperative_fee_paid, 10_001);
    assert_eq!(st2.cooperative_fee_paid, 6_668);
    assert_eq!(
        w.contract.try_fund_arbiter_fee(&w.cooperative),
        Err(Ok(Error::ArbiterFeeAlreadyFunded))
    );

    // 2. 100% buyer split (buyer_fee_bps = 10_000): coop cannot pay, buyer alone completes.
    let w_b = default_world();
    w_b.contract.configure_arbitration(&arbiter_cfg(
        Address::generate(&w_b.env),
        5_000,
        10_000,
        1_000,
        600,
    ));
    w_b.contract.lock();
    w_b.contract.flag_dispute(&w_b.buyer, &None, &None);
    assert_eq!(
        w_b.contract.try_fund_arbiter_fee(&w_b.cooperative),
        Err(Ok(Error::ArbiterFeeAlreadyFunded))
    );
    w_b.contract.fund_arbiter_fee(&w_b.buyer);
    assert_eq!(
        w_b.contract.get_arbitration_state().phase,
        ArbitrationPhase::FeeFunded
    );

    // 3. 100% coop split (buyer_fee_bps = 0): buyer cannot pay, coop alone completes.
    let w_c = default_world();
    w_c.contract.configure_arbitration(&arbiter_cfg(
        Address::generate(&w_c.env),
        5_000,
        0,
        1_000,
        600,
    ));
    w_c.token_admin.mint(&w_c.cooperative, &5_000);
    w_c.contract.lock();
    w_c.contract.flag_dispute(&w_c.cooperative, &None, &None);
    assert_eq!(
        w_c.contract.try_fund_arbiter_fee(&w_c.buyer),
        Err(Ok(Error::ArbiterFeeAlreadyFunded))
    );
    w_c.contract.fund_arbiter_fee(&w_c.cooperative);
    assert_eq!(
        w_c.contract.get_arbitration_state().phase,
        ArbitrationPhase::FeeFunded
    );

    // 4. Zero fee (pro-bono arbiter): single call by cooperative opens FeeFunded.
    let w_z = default_world();
    w_z.contract.configure_arbitration(&arbiter_cfg(
        Address::generate(&w_z.env),
        0,
        5_000,
        1_000,
        600,
    ));
    w_z.contract.lock();
    w_z.contract.flag_dispute(&w_z.buyer, &None, &None);
    w_z.contract.fund_arbiter_fee(&w_z.cooperative);
    assert_eq!(
        w_z.contract.get_arbitration_state().phase,
        ArbitrationPhase::FeeFunded
    );

    // 5. Shared buyer == cooperative pays both shares in one call.
    let env = fresh_env();
    let shared = Address::generate(&env);
    let wh = Address::generate(&env);
    let w_s = world_in_with_terms(&env, shared.clone(), shared.clone(), wh, Terms::default());
    w_s.contract.configure_arbitration(&arbiter_cfg(
        Address::generate(&env),
        10_000,
        4_000,
        1_000,
        600,
    ));
    w_s.contract.lock();
    let bal_before = w_s.token.balance(&w_s.contract.address);
    w_s.contract.flag_dispute(&shared, &None, &None);
    w_s.contract.fund_arbiter_fee(&shared);
    let st_s = w_s.contract.get_arbitration_state();
    assert_eq!(st_s.phase, ArbitrationPhase::FeeFunded);
    assert_eq!(st_s.buyer_fee_paid, 4_000);
    assert_eq!(st_s.cooperative_fee_paid, 6_000);
    assert_eq!(
        w_s.token.balance(&w_s.contract.address) - bal_before,
        10_000
    );
}

#[test]
fn combination_1_arbiter_rules_within_window_conserves_all_funds() {
    let w = default_world();
    let arbiter = Address::generate(&w.env);
    let fee = 10_001i128; // buyer = 4_000, coop = 6_001
    let bond = 25_000i128;
    let ruling_window = REMAINDER_WINDOW + 1_000; // longer than dispute window to test extension

    w.contract.configure_arbitration(&arbiter_cfg(
        arbiter.clone(),
        fee,
        4_000,
        bond,
        ruling_window,
    ));
    w.token_admin.mint(&w.cooperative, &50_000);
    w.token_admin.mint(&arbiter, &bond);

    let buyer_init = w.token.balance(&w.buyer);
    let coop_init = w.token.balance(&w.cooperative);
    let arbiter_init = w.token.balance(&arbiter);
    let total_supply = buyer_init + coop_init + arbiter_init;

    w.contract.lock(); // escrow = 300_000
    w.contract.flag_dispute(&w.buyer, &Some(3), &None);
    let orig_dispute_deadline = w.contract.get_commitment().dispute_deadline;

    // Cannot rule or forfeit before acceptance.
    assert_eq!(
        w.contract.try_arbiter_rule_split(&5_000),
        Err(Ok(Error::ArbitrationNotAccepted))
    );
    assert_eq!(
        w.contract.try_forfeit_arbiter_bond(),
        Err(Ok(Error::ArbitrationNotAccepted))
    );

    w.contract.fund_arbiter_fee(&w.buyer);
    w.contract.fund_arbiter_fee(&w.cooperative);

    w.set_time(100);
    w.contract.accept_arbitration();
    assert!(last_events_has(
        &w,
        ArbiterAccepted {
            arbiter: arbiter.clone(),
            bond_amount: bond,
            ruling_deadline: 100 + ruling_window,
        }
    ));
    let arb = w.contract.get_arbitration_state();
    assert_eq!(arb.phase, ArbitrationPhase::Accepted);
    assert_eq!(arb.bond_held, bond);
    assert_eq!(arb.ruling_deadline, 100 + ruling_window);
    assert!(arb.ruling_deadline > orig_dispute_deadline);
    assert_eq!(
        w.contract.get_commitment().dispute_deadline,
        arb.ruling_deadline
    );

    // Double accept rejected.
    assert_eq!(
        w.contract.try_accept_arbitration(),
        Err(Ok(Error::ArbitrationAlreadyAccepted))
    );
    // expire_dispute_window blocked while accepted.
    assert_eq!(
        w.contract.try_expire_dispute_window(),
        Err(Ok(Error::ArbitrationActive))
    );
    // Invalid bps rejected.
    assert_eq!(
        w.contract.try_arbiter_rule_split(&10_001),
        Err(Ok(Error::InvalidBps))
    );

    // At exact ruling_deadline (inclusive), arbiter ruling succeeds!
    w.set_time(arb.ruling_deadline);
    // And forfeit_arbiter_bond is still refused at exact deadline.
    assert_eq!(
        w.contract.try_forfeit_arbiter_bond(),
        Err(Ok(Error::RulingWindowNotPassed))
    );

    let _ = w.env.auths();
    w.contract.arbiter_rule_split(&3_333); // coop gets floor(300_000 * 3333 / 10000) = 99_990; buyer gets 200_010
    assert_eq!(
        escrow_signers(&w.env, &w.contract.address),
        std::vec![arbiter.clone()]
    );
    assert!(last_events_has(
        &w,
        DisputeSplitSettled {
            outcome: DisputeOutcome::Arbitrated,
            cooperative_bps: 3_333,
            cooperative_amount: 99_990,
            buyer_amount: 200_010,
        }
    ));
    assert!(last_events_has(
        &w,
        DisputeEnded {
            outcome: DisputeOutcome::Arbitrated,
            restored: Status::SettledBySplit,
        }
    ));
    assert!(last_events_has(
        &w,
        Payout {
            reason: symbol_short!("arb_pay"),
            to: arbiter.clone(),
            amount: fee + bond,
        }
    ));

    assert_eq!(w.status(), Status::SettledBySplit);
    assert_eq!(
        w.contract.get_arbitration_state().phase,
        ArbitrationPhase::None
    );
    assert_eq!(w.token.balance(&w.contract.address), 0);
    assert_eq!(w.token.balance(&arbiter), arbiter_init + fee);
    assert_eq!(w.token.balance(&w.cooperative), coop_init - 6_001 + 99_990);
    assert_eq!(
        w.token.balance(&w.buyer),
        buyer_init - 300_000 - 4_000 + 200_010
    );
    assert_eq!(
        w.token.balance(&w.buyer)
            + w.token.balance(&w.cooperative)
            + w.token.balance(&arbiter)
            + w.token.balance(&w.contract.address),
        total_supply
    );
}

#[test]
fn combination_2_arbiter_noshow_forfeits_bond_and_refunds_fees_conserves_all_funds() {
    let w = default_world();
    let arbiter = Address::generate(&w.env);
    let fee = 10_001i128; // buyer = 5_000, coop = 5_001
    let bond = 20_001i128; // odd bond: coop_bond = 10_000, buyer_bond = 10_001
    let ruling_window = 1_000u64; // shorter than dispute_window -> dispute_deadline unchanged

    w.contract.configure_arbitration(&arbiter_cfg(
        arbiter.clone(),
        fee,
        5_000,
        bond,
        ruling_window,
    ));
    w.token_admin.mint(&w.cooperative, &50_000);
    w.token_admin.mint(&arbiter, &bond);

    let buyer_init = w.token.balance(&w.buyer);
    let coop_init = w.token.balance(&w.cooperative);
    let arbiter_init = w.token.balance(&arbiter);
    let total_supply = buyer_init + coop_init + arbiter_init;

    w.contract.lock(); // escrow = 300_000
    w.contract.flag_dispute(&w.buyer, &None, &None);
    let orig_dispute_deadline = w.contract.get_commitment().dispute_deadline;
    w.contract.fund_arbiter_fee(&w.buyer);
    w.contract.fund_arbiter_fee(&w.cooperative);
    w.contract.accept_arbitration();

    let arb = w.contract.get_arbitration_state();
    assert_eq!(
        w.contract.get_commitment().dispute_deadline,
        orig_dispute_deadline
    );

    // Strictly past ruling_deadline: arbiter ruling is rejected, forfeiture succeeds permissionlessly!
    w.set_time(arb.ruling_deadline + 1);
    assert_eq!(
        w.contract.try_arbiter_rule_split(&5_000),
        Err(Ok(Error::RulingWindowPassed))
    );

    let _ = w.env.auths();
    w.contract.forfeit_arbiter_bond();
    assert_eq!(
        escrow_signers(&w.env, &w.contract.address).len(),
        0,
        "forfeit_arbiter_bond must be permissionless"
    );
    assert!(last_events_has(
        &w,
        ArbiterBondForfeited {
            arbiter: arbiter.clone(),
            buyer_bond: 10_001,
            cooperative_bond: 10_000,
            buyer_fee_refund: 5_000,
            cooperative_fee_refund: 5_001,
        }
    ));

    assert_eq!(w.status(), Status::Disputed);
    assert_eq!(
        w.contract.get_arbitration_state().phase,
        ArbitrationPhase::None
    );
    // Escrow balance untouched; arbiter lost bond; both parties received fee refund + bond share.
    assert_eq!(w.token.balance(&w.contract.address), 300_000);
    assert_eq!(w.token.balance(&arbiter), 0);
    assert_eq!(w.token.balance(&w.buyer), buyer_init - 300_000 + 10_001);
    assert_eq!(w.token.balance(&w.cooperative), coop_init + 10_000);
    assert_eq!(
        w.token.balance(&w.buyer)
            + w.token.balance(&w.cooperative)
            + w.token.balance(&arbiter)
            + w.token.balance(&w.contract.address),
        total_supply
    );

    // Parties can still settle the remaining escrow cleanly afterward.
    w.contract.resolve_dispute_split(&5_000);
    assert_eq!(w.status(), Status::SettledBySplit);
    assert_eq!(w.token.balance(&w.contract.address), 0);
    assert_eq!(
        w.token.balance(&w.buyer) + w.token.balance(&w.cooperative) + w.token.balance(&arbiter),
        total_supply
    );
}

#[test]
fn combination_3a_parties_settle_by_split_before_ruling_refunds_fee_and_returns_bond() {
    let w = default_world();
    let arbiter = Address::generate(&w.env);
    let fee = 12_000i128; // buyer = 6_000, coop = 6_000
    let bond = 30_000i128;

    w.contract
        .configure_arbitration(&arbiter_cfg(arbiter.clone(), fee, 5_000, bond, 86_400));
    w.token_admin.mint(&w.cooperative, &50_000);
    w.token_admin.mint(&arbiter, &bond);

    let buyer_init = w.token.balance(&w.buyer);
    let coop_init = w.token.balance(&w.cooperative);
    let arbiter_init = w.token.balance(&arbiter);
    let total_supply = buyer_init + coop_init + arbiter_init;

    w.contract.lock(); // escrow = 300_000
    w.contract.flag_dispute(&w.buyer, &None, &None);
    w.contract.fund_arbiter_fee(&w.buyer);
    w.contract.fund_arbiter_fee(&w.cooperative);
    w.contract.accept_arbitration();

    // Contract holds 300_000 escrow + 12_000 fee + 30_000 bond = 342_000.
    assert_eq!(w.token.balance(&w.contract.address), 342_000);

    // Parties settle 60/40 before ruling!
    w.contract.resolve_dispute_split(&6_000);
    assert!(last_events_has(
        &w,
        Payout {
            reason: symbol_short!("bond_ret"),
            to: arbiter.clone(),
            amount: bond,
        }
    ));

    assert_eq!(w.status(), Status::SettledBySplit);
    assert_eq!(
        w.contract.get_arbitration_state().phase,
        ArbitrationPhase::None
    );
    assert_eq!(w.token.balance(&w.contract.address), 0);
    // Arbiter gets full bond returned (net 0).
    assert_eq!(w.token.balance(&arbiter), arbiter_init);
    // Cooperative gets fee refunded + 60% of 300_000 (= 180_000).
    assert_eq!(w.token.balance(&w.cooperative), coop_init + 180_000);
    // Buyer gets fee refunded + 40% of 300_000 (= 120_000).
    assert_eq!(w.token.balance(&w.buyer), buyer_init - 300_000 + 120_000);
    assert_eq!(
        w.token.balance(&w.buyer) + w.token.balance(&w.cooperative) + w.token.balance(&arbiter),
        total_supply
    );
}

#[test]
fn combination_3b_parties_resolve_unanimously_before_ruling_refunds_fee_and_returns_bond() {
    let w = default_world();
    let arbiter = Address::generate(&w.env);
    let fee = 10_000i128;
    let bond = 20_000i128;

    w.contract
        .configure_arbitration(&arbiter_cfg(arbiter.clone(), fee, 5_000, bond, 86_400));
    w.token_admin.mint(&w.cooperative, &50_000);
    w.token_admin.mint(&arbiter, &bond);

    let buyer_init = w.token.balance(&w.buyer);
    let coop_init = w.token.balance(&w.cooperative);
    let arbiter_init = w.token.balance(&arbiter);
    let total_supply = buyer_init + coop_init + arbiter_init;

    w.contract.lock(); // escrow = 300_000
    w.contract.flag_dispute(&w.buyer, &None, &None);
    w.contract.fund_arbiter_fee(&w.buyer);
    w.contract.fund_arbiter_fee(&w.cooperative);
    w.contract.accept_arbitration();

    w.contract.resolve_dispute();

    assert_eq!(w.status(), Status::Locked);
    assert_eq!(
        w.contract.get_arbitration_state().phase,
        ArbitrationPhase::None
    );
    assert_eq!(w.token.balance(&w.contract.address), 300_000);
    assert_eq!(w.token.balance(&arbiter), arbiter_init);
    assert_eq!(w.token.balance(&w.cooperative), coop_init);
    assert_eq!(w.token.balance(&w.buyer), buyer_init - 300_000);
    assert_eq!(
        w.token.balance(&w.buyer)
            + w.token.balance(&w.cooperative)
            + w.token.balance(&arbiter)
            + w.token.balance(&w.contract.address),
        total_supply
    );
}

#[test]
fn combination_4_unaccepted_fee_funding_refunded_on_expiry_and_split() {
    // 4a: Partial funding (only buyer paid) refunded when dispute expires.
    let w1 = default_world();
    let arbiter1 = Address::generate(&w1.env);
    w1.contract
        .configure_arbitration(&arbiter_cfg(arbiter1, 10_000, 5_000, 20_000, 86_400));
    let buyer1_init = w1.token.balance(&w1.buyer);
    w1.contract.lock();
    w1.contract.flag_dispute(&w1.buyer, &None, &None);
    w1.contract.fund_arbiter_fee(&w1.buyer);
    assert_eq!(w1.token.balance(&w1.contract.address), 305_000);
    let d1 = w1.contract.get_commitment().dispute_deadline;
    w1.set_time(d1 + 1);
    w1.contract.expire_dispute_window();
    assert_eq!(w1.status(), Status::Locked);
    assert_eq!(w1.contract.get_commitment().dispute_count, 1);
    assert_eq!(
        w1.contract.get_arbitration_state().phase,
        ArbitrationPhase::None
    );
    assert_eq!(w1.token.balance(&w1.contract.address), 300_000);
    assert_eq!(w1.token.balance(&w1.buyer), buyer1_init - 300_000);

    // 4b: Full fee funded, arbiter never accepts, dispute expires -> both refunded.
    let w2 = default_world();
    let arbiter2 = Address::generate(&w2.env);
    w2.contract
        .configure_arbitration(&arbiter_cfg(arbiter2, 10_000, 3_000, 20_000, 86_400));
    w2.token_admin.mint(&w2.cooperative, &10_000);
    let buyer2_init = w2.token.balance(&w2.buyer);
    let coop2_init = w2.token.balance(&w2.cooperative);
    w2.contract.lock();
    w2.contract.flag_dispute(&w2.buyer, &None, &None);
    w2.contract.fund_arbiter_fee(&w2.buyer);
    w2.contract.fund_arbiter_fee(&w2.cooperative);
    assert_eq!(w2.token.balance(&w2.contract.address), 310_000);
    let d2 = w2.contract.get_commitment().dispute_deadline;
    w2.set_time(d2 + 1);
    w2.contract.expire_dispute_window();
    assert_eq!(w2.status(), Status::Locked);
    assert_eq!(w2.token.balance(&w2.contract.address), 300_000);
    assert_eq!(w2.token.balance(&w2.buyer), buyer2_init - 300_000);
    assert_eq!(w2.token.balance(&w2.cooperative), coop2_init);
}

#[test]
fn arbitration_boundary_values_and_available_actions() {
    use harvestlock_escrow::{AuthParty, MAX_TOTAL_AMOUNT};
    use soroban_sdk::Symbol;

    // Exact boundary values: fee_amount == MAX_TOTAL_AMOUNT and bond_amount == 0.
    let w1 = default_world();
    w1.contract.configure_arbitration(&arbiter_cfg(
        Address::generate(&w1.env),
        MAX_TOTAL_AMOUNT,
        5_000,
        0,
        600,
    ));

    // Exact boundary value: bond_amount == MAX_TOTAL_AMOUNT.
    let w2 = default_world();
    w2.contract.configure_arbitration(&arbiter_cfg(
        Address::generate(&w2.env),
        0,
        5_000,
        MAX_TOTAL_AMOUNT,
        600,
    ));

    // available_actions includes fund_arbiter_fee with BuyerOrCooperative while Disputed,
    // and arbiter_rule_split accepts cooperative_bps == 10_000.
    let w3 = default_world();
    let arbiter = Address::generate(&w3.env);
    w3.contract
        .configure_arbitration(&arbiter_cfg(arbiter.clone(), 0, 5_000, 0, 600));
    w3.contract.lock();
    w3.contract.flag_dispute(&w3.buyer, &None, &None);

    let actions = w3.contract.available_actions();
    let expected_fn = Symbol::new(&w3.env, "fund_arbiter_fee");
    let fund_action = actions
        .iter()
        .find(|a| a.function == expected_fn)
        .expect("fund_arbiter_fee must be listed while Disputed");
    assert_eq!(fund_action.auth, AuthParty::BuyerOrCooperative);

    w3.contract.fund_arbiter_fee(&w3.buyer);
    w3.contract.accept_arbitration();
    w3.contract.arbiter_rule_split(&10_000);
    assert_eq!(w3.status(), Status::SettledBySplit);
    assert_eq!(w3.token.balance(&w3.cooperative), 300_000);
}
