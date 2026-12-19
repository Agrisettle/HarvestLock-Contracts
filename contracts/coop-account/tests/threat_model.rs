//! #466 — the threats in `docs/coop-account.md` §12, each as a test against
//! `harvestlock-coop-account`.
//!
//! Where a threat row's verdict names a test, the test is in this file,
//! `recovery_drill.rs`, `passkey_costs.rs` or the household account's suite.
//! [`every_threat_links_to_a_test_or_an_accepted_risk`] fails if a row names
//! a test that does not exist.

mod support;

use harvestlock_coop_account::{AccountError, Approval, Policy, Proof, Signer, MAX_WINDOW_SPENDS};
use soroban_sdk::auth::{
    Context, ContractContext, ContractExecutable, CreateContractHostFnContext,
};
use soroban_sdk::testutils::{Address as _, Ledger as _, MockAuthInvoke};
use soroban_sdk::{vec, Address, Bytes, BytesN, IntoVal, Symbol, Vec};
use support::*;

const PAYLOAD: [u8; 32] = [7; 32];

fn context(c: &Coop, contract: &Address, fn_name: &str, args: Vec<soroban_sdk::Val>) -> Context {
    Context::Contract(ContractContext {
        contract: contract.clone(),
        fn_name: Symbol::new(&c.env, fn_name),
        args,
    })
}

/// The everyday cooperative call: on `lead_functions`, so the lead alone
/// should be enough.
fn everyday(c: &Coop) -> Context {
    context(
        c,
        &c.target,
        "claim_advance_1",
        (c.account.clone(),).into_val(&c.env),
    )
}

/// The lead's well-formed approval over `PAYLOAD`, with `a` changed.
fn lead_with(c: &Coop, a: Assertion) -> Vec<Approval> {
    approvals(
        &c.env,
        &PAYLOAD,
        &[By {
            role: c.role(Who::Lead),
            key: &c.lead,
            assertion: a,
        }],
    )
}

fn check_lead(
    c: &Coop,
    a: Assertion,
) -> Result<(), Result<AccountError, soroban_sdk::InvokeError>> {
    c.check(&PAYLOAD, lead_with(c, a), vec![&c.env, everyday(c)])
}

// ===========================================================================
// Passkey assertions
// ===========================================================================

#[test]
fn an_assertion_for_another_relying_party_is_refused() {
    let c = Coop::deploy(false);
    let phished = Assertion {
        rp_id: "coop-harvestlock.example",
        ..Assertion::default()
    };
    assert_eq!(check_lead(&c, phished), Err(Ok(AccountError::RpIdMismatch)));
    assert_eq!(check_lead(&c, Assertion::default()), Ok(()));
}

#[test]
fn an_assertion_for_another_payload_is_refused() {
    let c = Coop::deploy(false);
    let other = Assertion {
        challenge_override: Some([9; 32]),
        ..Assertion::default()
    };
    assert_eq!(
        check_lead(&c, other),
        Err(Ok(AccountError::ChallengeMismatch))
    );
}

#[test]
fn a_challenge_smuggled_inside_another_field_is_refused() {
    let c = Coop::deploy(false);
    // The real challenge appears, JSON-escaped, inside another field's
    // value; the `challenge` key itself holds a different one.
    let smuggled = Assertion {
        challenge_override: Some([9; 32]),
        smuggle_real_challenge: true,
        ..Assertion::default()
    };
    assert_eq!(
        check_lead(&c, smuggled),
        Err(Ok(AccountError::ChallengeMismatch))
    );
}

#[test]
fn user_presence_and_verification_are_required() {
    let c = Coop::deploy(false);
    let no_uv = Assertion {
        flags: FLAG_UP,
        ..Assertion::default()
    };
    assert_eq!(
        check_lead(&c, no_uv),
        Err(Ok(AccountError::UserNotVerified))
    );
    let no_up = Assertion {
        flags: FLAG_UV,
        ..Assertion::default()
    };
    assert_eq!(check_lead(&c, no_up), Err(Ok(AccountError::UserNotPresent)));
}

#[test]
fn a_registration_ceremony_is_not_an_assertion() {
    let c = Coop::deploy(false);
    let create = Assertion {
        kind: "webauthn.create",
        ..Assertion::default()
    };
    assert_eq!(
        check_lead(&c, create),
        Err(Ok(AccountError::WrongClientDataType))
    );
}

#[test]
fn malformed_assertions_are_refused() {
    let c = Coop::deploy(false);
    let env = &c.env;
    let ctx = vec![env, everyday(&c)];
    let good = c.lead.assert(env, &PAYLOAD, &Assertion::default());
    let as_approval = |a: harvestlock_coop_account::WebAuthnAssertion| {
        vec![
            env,
            Approval {
                role: c.role(Who::Lead),
                proof: Proof::WebAuthn(a),
            },
        ]
    };

    let mut short = good.clone();
    short.authenticator_data = good.authenticator_data.slice(0..36);
    assert_eq!(
        c.check(&PAYLOAD, as_approval(short), ctx.clone()),
        Err(Ok(AccountError::MalformedAuthenticatorData))
    );
    let mut long = good.clone();
    long.authenticator_data
        .append(&Bytes::from_slice(env, &[0; 1024]));
    assert_eq!(
        c.check(&PAYLOAD, as_approval(long), ctx.clone()),
        Err(Ok(AccountError::MalformedAuthenticatorData))
    );
    let mut padded = good.clone();
    padded
        .client_data_json
        .append(&Bytes::from_slice(env, &[b' '; 1024]));
    assert_eq!(
        c.check(&PAYLOAD, as_approval(padded), ctx.clone()),
        Err(Ok(AccountError::ClientDataTooLong))
    );
    // Everything well formed but the signature: the host's P-256 check
    // aborts the authorization outright.
    let mut forged = good.clone();
    forged.signature = BytesN::from_array(env, &[1; 64]);
    assert!(matches!(
        c.check(&PAYLOAD, as_approval(forged), ctx.clone()),
        Err(Err(_))
    ));
    assert_eq!(c.check(&PAYLOAD, as_approval(good), ctx), Ok(()));
}

#[test]
fn a_proof_of_the_wrong_kind_is_refused() {
    let c = Coop::deploy(false);
    // An ed25519 signature offered for the lead's passkey.
    let wrong = vec![
        &c.env,
        Approval {
            role: c.role(Who::Lead),
            proof: Proof::Ed25519(BytesN::from_array(&c.env, &[0; 64])),
        },
    ];
    assert_eq!(
        c.check(&PAYLOAD, wrong, vec![&c.env, everyday(&c)]),
        Err(Ok(AccountError::ProofKeyMismatch))
    );
}

// ===========================================================================
// Approvals: who, how many, how often
// ===========================================================================

#[test]
fn an_unknown_signer_index_is_refused() {
    let c = Coop::deploy(false);
    let stranger = Passkey::new(99);
    let by = [By {
        role: harvestlock_coop_account::Role::Recovery(7),
        key: &stranger,
        assertion: Assertion::default(),
    }];
    assert_eq!(
        c.check(
            &PAYLOAD,
            approvals(&c.env, &PAYLOAD, &by),
            vec![&c.env, everyday(&c)]
        ),
        Err(Ok(AccountError::UnknownSigner))
    );
    // A stranger's passkey under the lead's role fails the signature itself.
    let by = [By {
        role: c.role(Who::Lead),
        key: &stranger,
        assertion: Assertion::default(),
    }];
    assert!(matches!(
        c.check(
            &PAYLOAD,
            approvals(&c.env, &PAYLOAD, &by),
            vec![&c.env, everyday(&c)]
        ),
        Err(Err(_))
    ));
}

#[test]
fn one_role_cannot_approve_twice() {
    let c = Coop::deploy(false);
    let twice = approvals(&c.env, &PAYLOAD, &c.by(&[Who::CoSigner, Who::CoSigner]));
    let initiate = context(
        &c,
        &c.account,
        "initiate_recovery",
        (Passkey::new(50).signer(&c.env),).into_val(&c.env),
    );
    assert_eq!(
        c.check(&PAYLOAD, twice, vec![&c.env, initiate]),
        Err(Ok(AccountError::DuplicateApproval))
    );
}

#[test]
fn too_many_approvals_or_no_context_are_refused() {
    let c = Coop::deploy(false);
    let all = [Who::Lead, Who::CoSigner, Who::Warehouse, Who::Officer];
    let mut five = approvals(&c.env, &PAYLOAD, &c.by(&all));
    five.push_back(five.get(0).unwrap());
    assert_eq!(
        c.check(&PAYLOAD, five, vec![&c.env, everyday(&c)]),
        Err(Ok(AccountError::TooManyApprovals))
    );
    assert_eq!(
        c.check(
            &PAYLOAD,
            lead_with(&c, Assertion::default()),
            Vec::new(&c.env)
        ),
        Err(Ok(AccountError::EmptyContext))
    );
}

#[test]
fn a_replayed_entry_is_refused() {
    let c = Coop::deploy(false);
    let invoke = MockAuthInvoke {
        contract: &c.target,
        fn_name: "claim_advance_1",
        args: (c.account.clone(),).into_val(&c.env),
        sub_invokes: &[],
    };
    let e = c.entry(&invoke, &c.by(&[Who::Lead]));
    let target = TargetClient::new(&c.env, &c.target);
    c.env.set_auths(std::slice::from_ref(&e));
    assert!(target.try_claim_advance_1(&c.account).is_ok());
    c.env.set_auths(&[e]);
    assert!(target.try_claim_advance_1(&c.account).is_err());
}

#[test]
fn a_throwaway_lead_key_stops_counting_after_it_expires() {
    let c = Coop::deploy(false);
    c.env.ledger().with_mut(|l| l.sequence_number = 100);
    let now = c.env.ledger().sequence();
    let throwaway = Passkey::new(70);
    let expiring = Signer {
        key: throwaway.signer(&c.env).key,
        expires_at_ledger: Some(now + 10),
    };
    // Already-expired keys cannot be proposed at all.
    let stale = Signer {
        key: throwaway.signer(&c.env).key,
        expires_at_ledger: Some(now - 1),
    };
    let invoke = |s: &Signer| MockAuthInvoke {
        contract: &c.account,
        fn_name: "initiate_recovery",
        args: (s.clone(),).into_val(&c.env),
        sub_invokes: &[],
    };
    c.env
        .set_auths(&[c.entry(&invoke(&stale), &c.by(&[Who::CoSigner, Who::Officer]))]);
    assert_eq!(
        c.client.try_initiate_recovery(&stale),
        Err(Ok(AccountError::SignerExpired))
    );

    // Rotate to the throwaway key (the §4.4 onboarding drill), use it, and
    // watch it stop counting after its last ledger.
    c.env
        .set_auths(&[c.entry(&invoke(&expiring), &c.by(&[Who::CoSigner, Who::Officer]))]);
    c.client.initiate_recovery(&expiring);
    c.days(3);
    assert_eq!(c.execute(), Ok(()));
    let with_throwaway = || {
        [By {
            role: c.role(Who::Lead),
            key: &throwaway,
            assertion: Assertion::default(),
        }]
    };
    assert!(c.call_as("claim_advance_1", &with_throwaway()));
    c.env.ledger().with_mut(|l| l.sequence_number = now + 11);
    let ctx = vec![&c.env, everyday(&c)];
    assert_eq!(
        c.check(
            &PAYLOAD,
            approvals(&c.env, &PAYLOAD, &with_throwaway()),
            ctx
        ),
        Err(Ok(AccountError::SignerExpired))
    );
}

// ===========================================================================
// Who may do what
// ===========================================================================

#[test]
fn recovery_signers_alone_cannot_act_as_the_cooperative() {
    let c = Coop::deploy(false);
    let set = [Who::CoSigner, Who::Warehouse, Who::Officer];
    assert!(!c.call_as("claim_advance_1", &c.by(&set)));
    assert_eq!(
        c.check(
            &PAYLOAD,
            approvals(&c.env, &PAYLOAD, &c.by(&set)),
            vec![&c.env, everyday(&c)]
        ),
        Err(Ok(AccountError::LeadRequired))
    );
}

#[test]
fn calls_outside_lead_functions_need_the_co_signer() {
    let c = Coop::deploy(false);
    let env = &c.env;
    let lead = || approvals(env, &PAYLOAD, &c.by(&[Who::Lead]));

    // A cooperative call that is not on the list.
    let bind = context(
        &c,
        &c.target,
        "bind_member_wallet",
        (c.account.clone(),).into_val(env),
    );
    assert_eq!(
        c.check(&PAYLOAD, lead(), vec![env, bind]),
        Err(Ok(AccountError::CoSignerRequired))
    );
    assert!(c.call_as("bind_member_wallet", &c.by(&[Who::Lead, Who::CoSigner])));
    // Deploying a contract from the account.
    let deploy = Context::CreateContractHostFn(CreateContractHostFnContext {
        executable: ContractExecutable::Wasm(BytesN::from_array(env, &[0; 32])),
        salt: BytesN::from_array(env, &[0; 32]),
    });
    assert_eq!(
        c.check(&PAYLOAD, lead(), vec![env, deploy]),
        Err(Ok(AccountError::CoSignerRequired))
    );
    // Changing the policy.
    let set_policy = context(
        &c,
        &c.account,
        "set_policy",
        (c.client.policy(),).into_val(env),
    );
    assert_eq!(
        c.check(&PAYLOAD, lead(), vec![env, set_policy]),
        Err(Ok(AccountError::CoSignerRequired))
    );
}

#[test]
fn the_lead_alone_cannot_pay_outside_the_allowance() {
    let c = Coop::deploy(false);
    let env = &c.env;
    let lead = c.by(&[Who::Lead]);
    let stranger = Address::generate(env);

    // Not allow-listed: refused at any amount.
    assert!(!c.send_as(&stranger, 1, &lead));
    // Allow-listed: up to the daily limit, then refused.
    assert!(c.send_as(&c.payee.clone(), LEAD_LIMIT - 1, &lead));
    assert!(!c.send_as(&c.payee.clone(), 2, &lead));
    assert_eq!(c.client.spent_in_window(&c.token.address), LEAD_LIMIT - 1);
    // `approve` and `burn` from the account always need the co-signer, and
    // so does a negative transfer.
    for (name, args) in [
        (
            "approve",
            (c.account.clone(), stranger.clone(), 1_i128, 100_u32).into_val(env),
        ),
        ("burn", (c.account.clone(), 1_i128).into_val(env)),
        (
            "transfer",
            (c.account.clone(), c.payee.clone(), -1_i128).into_val(env),
        ),
    ] {
        let ctx = context(&c, &c.token.address, name, args);
        assert_eq!(
            c.check(&PAYLOAD, approvals(env, &PAYLOAD, &lead), vec![env, ctx]),
            Err(Ok(AccountError::CoSignerRequired)),
            "{name}"
        );
    }
    // With the co-signer, anywhere and any amount, without using the lead's
    // allowance.
    assert!(c.send_as(&stranger, 200_000, &c.by(&[Who::Lead, Who::CoSigner])));
    assert_eq!(c.client.spent_in_window(&c.token.address), LEAD_LIMIT - 1);
}

#[test]
fn the_window_is_rolling_and_capped() {
    let c = Coop::deploy(false);
    let lead = c.by(&[Who::Lead]);
    for _ in 0..MAX_WINDOW_SPENDS {
        assert!(c.send_as(&c.payee.clone(), 1, &lead));
    }
    // The next one needs the co-signer even though it is far under the limit.
    assert!(!c.send_as(&c.payee.clone(), 1, &lead));
    // A spend stops counting 24 h after it was made.
    c.days(1);
    assert_eq!(c.client.spent_in_window(&c.token.address), 0);
    assert!(c.send_as(&c.payee.clone(), LEAD_LIMIT, &lead));
}

#[test]
fn naming_transfer_in_lead_functions_does_not_bypass_the_outflow_rule() {
    let c = Coop::deploy(false);
    let env = &c.env;
    let mut policy: Policy = c.client.policy();
    policy
        .lead_functions
        .push_back(Symbol::new(env, "transfer"));
    let invoke = MockAuthInvoke {
        contract: &c.account,
        fn_name: "set_policy",
        args: (policy.clone(),).into_val(env),
        sub_invokes: &[],
    };
    env.set_auths(&[c.entry(&invoke, &c.by(&[Who::Lead, Who::CoSigner]))]);
    c.client.set_policy(&policy);
    assert!(!c.send_as(&Address::generate(env), 1, &c.by(&[Who::Lead])));
}

// ===========================================================================
// The doc's threat table stays honest
// ===========================================================================

/// Every row of the threat table in `docs/coop-account.md` §12 ends in either
/// a test reference `` `file.rs::test_name` `` or "accepted risk" / "open".
/// Each test reference must name a `fn` that exists in that file.
#[test]
fn every_threat_links_to_a_test_or_an_accepted_risk() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let doc = std::fs::read_to_string(root.join("docs/coop-account.md")).expect("doc exists");
    let section = doc
        .split("<!-- threat-table:begin -->")
        .nth(1)
        .and_then(|rest| rest.split("<!-- threat-table:end -->").next())
        .expect("the threat table is between its markers");
    let files = [
        (
            "threat_model.rs",
            "contracts/coop-account/tests/threat_model.rs",
        ),
        (
            "recovery_drill.rs",
            "contracts/coop-account/tests/recovery_drill.rs",
        ),
        (
            "passkey_costs.rs",
            "contracts/coop-account/tests/passkey_costs.rs",
        ),
        (
            "household.rs",
            "contracts/household-account/tests/household.rs",
        ),
    ];
    let mut rows = 0;
    for line in section.lines().filter(|l| l.starts_with("| T")) {
        rows += 1;
        let verdict = line.rsplit('|').nth(1).expect("a verdict column").trim();
        let lower = verdict.to_lowercase();
        if lower.starts_with("accepted risk") || lower.starts_with("open") {
            continue;
        }
        let mut linked = 0;
        for (short, path) in files {
            let marker = std::format!("{short}::");
            for piece in verdict.split(&marker).skip(1) {
                let name: std::string::String = piece
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                let source = std::fs::read_to_string(root.join(path)).expect("suite exists");
                assert!(
                    source.contains(&std::format!("fn {name}(")),
                    "threat row links {short}::{name}, which does not exist:\n{line}"
                );
                linked += 1;
            }
        }
        assert!(
            linked > 0,
            "threat row has neither a test nor a verdict:\n{line}"
        );
    }
    assert!(
        rows >= 20,
        "expected the full threat table, found {rows} rows"
    );
}
