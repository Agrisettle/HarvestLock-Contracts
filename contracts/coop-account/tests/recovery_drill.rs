//! #465 — the recovery drill, automated, against `harvestlock-coop-account`.
//!
//! HarvestLock's `docs/key-recovery-exercise.md` is a manual, one-off testnet
//! run of the happy path: two of three rotate a lost key. This suite proves
//! each scenario #465 names against the real contract:
//!
//! 1. the lead key is lost;
//! 2. the lead's phone is stolen and used by the thief during the recovery
//!    delay;
//! 3. the recovery set colludes without the lead;
//! 4. the lead vetoes a legitimate recovery, again and again.
//!
//! Each drill is a test that asserts its expected outcome. [`DRILLS`] holds
//! the same scenarios as data, and [`drill_table_in_docs_is_current`] checks
//! that the table in `docs/coop-account.md` §10 is exactly what that data
//! renders, so the doc cannot drift from what CI runs. To regenerate it after
//! changing a drill:
//!
//! ```text
//! BLESS_RECOVERY_DRILL=1 cargo test -p harvestlock-coop-account --test recovery_drill
//! ```
//!
//! Drills 2 and 4 pin a behaviour the contract's own docs call open: the
//! lead's veto cannot be overridden, so a lead key in the wrong hands can
//! block recovery for as long as it keeps vetoing (`docs/coop-account.md`
//! §8). The drills record what happens today; if the maintainers pick one of
//! the §8 options, these two tests are the ones to change.

mod support;

use harvestlock_coop_account::AccountError;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::Address;
use support::*;

struct Drill {
    scenario: &'static str,
    expected: &'static str,
    residual_risk: &'static str,
    test: &'static str,
}

const DRILLS: &[Drill] = &[
    Drill {
        scenario: "Lost lead key",
        expected: "Any two of the three recovery signers (here the co-signer's passkey and the \
                   warehouse operator's organisational key) start a recovery to a new passkey. \
                   Nobody can execute it before the 3-day delay; anyone can after it. The new \
                   key then works and the old one is refused.",
        residual_risk: "Nothing that needs the lead can happen during the delay, because the \
                        recovery set cannot act as the cooperative. Keep `recovery_delay_secs` \
                        shorter than the escrow windows the cooperative must meet (7-day claim \
                        windows today).",
        test: "drill_lost_lead_key",
    },
    Drill {
        scenario: "Stolen phone used during the recovery delay",
        expected: "The thief cannot pay themselves: the lead alone can only pay allow-listed \
                   destinations, within the daily limit, and calls outside `lead_functions` need \
                   the co-signer. But the thief can veto every recovery the set starts, and \
                   nothing overrides the veto.",
        residual_risk: "Open, for the maintainers (§8): a thief who keeps the phone and vetoes \
                        each attempt before `executable_at` keeps the lead key indefinitely, \
                        with the lead's everyday powers (`lead_functions`, the daily limit to \
                        allow-listed payees). A thief who misses one veto window loses it.",
        test: "drill_stolen_phone_during_recovery_delay",
    },
    Drill {
        scenario: "Recovery set colludes without the lead",
        expected: "Colluding recovery signers (two, or all three) can start a recovery to their \
                   own key, but the lead vetoes it within the delay and nothing changes. They \
                   cannot act as the cooperative meanwhile.",
        residual_risk: "The lead has to see `recovery_initiated` before `executable_at`. A lead \
                        who is offline for the whole delay loses the account to a colluding set.",
        test: "drill_recovery_set_colludes_without_the_lead",
    },
    Drill {
        scenario: "Lead vetoes a legitimate recovery repeatedly",
        expected: "Every veto inside the window cancels the attempt, round after round. A veto \
                   after `executable_at` is refused and the recovery executes. The recovery set \
                   can also withdraw its own attempt.",
        residual_risk: "Open, for the maintainers (§8): the veto that protects an honest lead \
                        in drill 3 is the same veto that lets a hostile lead block recovery \
                        here. The contract cannot tell the two apart.",
        test: "drill_lead_vetoes_a_legitimate_recovery_repeatedly",
    },
];

// ===========================================================================
// The four drills
// ===========================================================================

#[test]
fn drill_lost_lead_key() {
    let c = Coop::deploy(false);
    let new_lead = Passkey::new(10);

    // The lead key is gone. The co-signer and the warehouse operator (an
    // ed25519 organisational key) start the recovery.
    assert_eq!(
        c.initiate(&new_lead, &[Who::CoSigner, Who::Warehouse]),
        Ok(Ok(1))
    );
    let pending = c.client.pending_recovery().expect("pending");
    assert_eq!(pending.executable_at, pending.initiated_at + RECOVERY_DELAY);

    // A second attempt cannot replace it.
    assert_eq!(
        c.initiate(&Passkey::new(11), &[Who::Warehouse, Who::Officer]),
        Err(Ok(AccountError::RecoveryPending))
    );
    // The recovery set cannot act as the cooperative meanwhile.
    let set = [Who::CoSigner, Who::Warehouse, Who::Officer];
    assert!(!c.call_as("claim_advance_1", &c.by(&set)));
    assert!(!c.send_as(&c.payee.clone(), 1, &c.by(&set)));

    // Too early, then on time. No signature is needed to execute.
    c.days(2);
    assert_eq!(c.execute(), Err(AccountError::RecoveryNotReady));
    c.days(1);
    assert_eq!(c.execute(), Ok(()));
    assert!(c.lead_is(&new_lead));
    assert_eq!(c.client.pending_recovery(), None);

    // The new key runs the account; the old one is refused.
    let with_new = [By {
        role: c.role(Who::Lead),
        key: &new_lead,
        assertion: Assertion::default(),
    }];
    assert!(c.call_as("claim_advance_1", &with_new));
    assert!(!c.call_as("claim_advance_1", &c.by(&[Who::Lead])));
    assert_eq!(c.execute(), Err(AccountError::NoPendingRecovery));
}

#[test]
fn drill_stolen_phone_during_recovery_delay() {
    let c = Coop::deploy(false);
    let thief = Address::generate(&c.env);
    // The thief holds the lead's unlocked phone: in this model, the lead key.
    let stolen = [Who::Lead];

    // The thief cannot pay themselves, at any amount.
    assert!(!c.send_as(&thief, 1, &c.by(&stolen)));
    // They can pay the allow-listed payee, within the daily limit only.
    assert!(c.send_as(&c.payee.clone(), LEAD_LIMIT, &c.by(&stolen)));
    assert!(!c.send_as(&c.payee.clone(), 1, &c.by(&stolen)));
    // Calls outside `lead_functions` need the co-signer.
    assert!(!c.call_as("bind_member_wallet", &c.by(&stolen)));
    // Calls on the list still work for the thief.
    assert!(c.call_as("claim_advance_1", &c.by(&stolen)));

    // The recovery set reacts; the thief vetoes, three rounds running.
    let new_lead = Passkey::new(20);
    for round in 1..=3_u32 {
        assert_eq!(
            c.initiate(&new_lead, &[Who::CoSigner, Who::Officer]),
            Ok(Ok(round))
        );
        c.days(2);
        assert_eq!(c.veto(&stolen), Ok(Ok(())));
        assert_eq!(c.client.pending_recovery(), None);
        // A new day, a new allowance to the payee, never to the thief.
        assert!(c.send_as(&c.payee.clone(), LEAD_LIMIT, &c.by(&stolen)));
        assert!(!c.send_as(&thief, 1, &c.by(&stolen)));
    }
    assert!(c.lead_is(&c.lead));
    assert_eq!(c.token.balance(&thief), 0);

    // A thief who misses the window loses the account.
    assert_eq!(
        c.initiate(&new_lead, &[Who::CoSigner, Who::Officer]),
        Ok(Ok(4))
    );
    c.days(3);
    assert_eq!(c.veto(&stolen), Err(Ok(AccountError::VetoWindowClosed)));
    assert_eq!(c.execute(), Ok(()));
    assert!(!c.call_as("claim_advance_1", &c.by(&stolen)));
}

#[test]
fn drill_recovery_set_colludes_without_the_lead() {
    let c = Coop::deploy(false);
    let theirs = Passkey::new(30);
    let colluders = [Who::CoSigner, Who::Officer];

    // One colluder is not enough to start anything.
    assert!(c.initiate(&theirs, &[Who::Officer]).is_err());

    // Two start a recovery to their own key; the lead vetoes inside the delay.
    assert_eq!(c.initiate(&theirs, &colluders), Ok(Ok(1)));
    c.days(1);
    assert_eq!(c.veto(&[Who::Lead]), Ok(Ok(())));

    // All three together fare no better: the veto applies to any attempt.
    let all = [Who::CoSigner, Who::Warehouse, Who::Officer];
    assert_eq!(c.initiate(&theirs, &all), Ok(Ok(2)));
    assert_eq!(c.veto(&[Who::Lead]), Ok(Ok(())));
    c.days(3);
    assert_eq!(c.execute(), Err(AccountError::NoPendingRecovery));
    assert!(c.lead_is(&c.lead));

    // Meanwhile they cannot act as the cooperative, and only the lead can
    // veto: a recovery signer cannot cancel by "vetoing".
    assert!(!c.call_as("claim_advance_1", &c.by(&all)));
    assert!(!c.send_as(&c.payee.clone(), 1, &c.by(&all)));
    assert_eq!(c.initiate(&theirs, &colluders), Ok(Ok(3)));
    assert!(c.veto(&[Who::CoSigner]).is_err());
    assert!(c.client.pending_recovery().is_some());
}

#[test]
fn drill_lead_vetoes_a_legitimate_recovery_repeatedly() {
    let c = Coop::deploy(false);
    let new_lead = Passkey::new(40);
    let set = [Who::CoSigner, Who::Warehouse];

    // Five rounds: start, veto just before the window closes.
    for round in 1..=5_u32 {
        assert_eq!(c.initiate(&new_lead, &set), Ok(Ok(round)));
        c.days(2);
        assert_eq!(c.veto(&[Who::Lead]), Ok(Ok(())));
    }
    assert!(c.lead_is(&c.lead));
    // Nothing to veto now.
    assert_eq!(
        c.veto(&[Who::Lead]),
        Err(Ok(AccountError::NoPendingRecovery))
    );

    // The recovery set can withdraw its own attempt (for example a wrong key).
    assert_eq!(c.initiate(&new_lead, &set), Ok(Ok(6)));
    assert_eq!(c.cancel(&set), Ok(Ok(())));
    assert_eq!(c.client.pending_recovery(), None);

    // The veto only works before `executable_at`: one slow lead and the
    // recovery goes through.
    assert_eq!(c.initiate(&new_lead, &set), Ok(Ok(7)));
    c.days(3);
    assert_eq!(
        c.veto(&[Who::Lead]),
        Err(Ok(AccountError::VetoWindowClosed))
    );
    assert_eq!(c.execute(), Ok(()));
    assert!(c.lead_is(&new_lead));
}

// ===========================================================================
// The table in docs/coop-account.md §10 is generated from DRILLS
// ===========================================================================

const BEGIN: &str = "<!-- recovery-drills:begin -->";
const END: &str = "<!-- recovery-drills:end -->";

fn render() -> std::string::String {
    let squash = |s: &str| s.split_whitespace().collect::<std::vec::Vec<_>>().join(" ");
    let mut out = std::string::String::from(
        "| # | Scenario | Expected outcome | Residual risk | Test |\n|---|---|---|---|---|\n",
    );
    for (i, d) in DRILLS.iter().enumerate() {
        out.push_str(&std::format!(
            "| D{} | {} | {} | {} | `recovery_drill.rs::{}` |\n",
            i + 1,
            d.scenario,
            squash(d.expected),
            squash(d.residual_risk),
            d.test
        ));
    }
    out
}

#[test]
fn drill_table_in_docs_is_current() {
    let source = include_str!("recovery_drill.rs");
    for d in DRILLS {
        assert!(
            source.contains(&std::format!("fn {}()", d.test)),
            "DRILLS names {}, which is not a test here",
            d.test
        );
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/coop-account.md");
    let doc = std::fs::read_to_string(&path).expect("docs/coop-account.md exists");
    let start = doc.find(BEGIN).expect("begin marker") + BEGIN.len();
    let end = doc.find(END).expect("end marker");
    let table = render();
    if std::env::var("BLESS_RECOVERY_DRILL").is_ok() {
        let updated = std::format!("{}\n{}\n{}", &doc[..start], table.trim(), &doc[end..]);
        std::fs::write(&path, updated).expect("doc written");
        return;
    }
    assert_eq!(
        doc[start..end].trim(),
        table.trim(),
        "docs/coop-account.md §10 is out of date; regenerate it with \
         BLESS_RECOVERY_DRILL=1 cargo test -p harvestlock-coop-account --test recovery_drill"
    );
}
