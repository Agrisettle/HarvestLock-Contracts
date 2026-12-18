//! Arbiter rulings: the k-of-n commit-reveal panel (#442), and the bounds on
//! the single arbiter that #441 asks for (`SettleAsAttested`, no self-dealing
//! arbiter, nothing but deal principal at stake).
//!
//! The panel scenarios the issue names are the first four tests: honest
//! majority, split vote, non-reveal and late reveal.

#[path = "common/mod.rs"]
mod common;

use common::{World, CONTRACTED_QUANTITY, REMAINDER_WINDOW};
use harvestlock_escrow::{
    panel_commitment, ArbiterConfig, ArbitrationPhase, DisputeReason, Error, EscalationConfig,
    PanelConfig, PanelRuled, PanelVote, PanelVoteCommitted, PanelVoteRevealed, Payout,
    RulingOutcome, Status, MAX_PANEL_ARBITERS, MAX_PANEL_WINDOW_SECS,
};
use proptest::prelude::*;
use soroban_sdk::testutils::{
    Address as _, AuthorizedFunction, EnvTestConfig, Events as _, Ledger as _,
};
use soroban_sdk::{symbol_short, Address, BytesN, Env, Vec};

const NEGOTIATION: u64 = 3_600;
const COMMIT: u64 = 7_200;
const REVEAL: u64 = 10_800;
const DEPOSIT: i128 = 350_000; // 15 % + 20 % of 1 000 000

const CANCEL: PanelVote = PanelVote {
    outcome: RulingOutcome::CancelAndRefund,
    coop_bps: 0,
};
const RESUME: PanelVote = PanelVote {
    outcome: RulingOutcome::Resume,
    coop_bps: 0,
};

fn split(coop_bps: u32) -> PanelVote {
    PanelVote {
        outcome: RulingOutcome::SplitFunds,
        coop_bps,
    }
}

fn world(advance1_bps: u32, advance2_bps: u32) -> World {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    let party = || Address::generate(&env);
    common::world_in(
        &env,
        party(),
        party(),
        party(),
        advance1_bps,
        advance2_bps,
        common::WINDOW,
    )
}

struct Panel {
    w: World,
    arbiters: std::vec::Vec<Address>,
}

fn config(arbiters: &[Address], env: &Env, threshold: u32) -> PanelConfig {
    PanelConfig {
        arbiters: Vec::from_slice(env, arbiters),
        threshold,
        negotiation_window_secs: NEGOTIATION,
        commit_window_secs: COMMIT,
        reveal_window_secs: REVEAL,
    }
}

impl Panel {
    /// A `Draft` commitment with a `threshold`-of-`n` panel.
    fn draft(n: usize, threshold: u32) -> Self {
        let w = world(1_500, 2_000);
        let arbiters: std::vec::Vec<_> = (0..n).map(|_| Address::generate(&w.env)).collect();
        w.contract
            .configure_arbiter_panel(&config(&arbiters, &w.env, threshold));
        Panel { w, arbiters }
    }

    /// Locked and disputed by the buyer, negotiation window just over.
    fn voting(n: usize, threshold: u32) -> Self {
        let p = Self::draft(n, threshold);
        p.w.contract.lock();
        p.flag(DisputeReason::CounterpartyConduct);
        p
    }

    fn flag(&self, reason: DisputeReason) {
        self.w
            .contract
            .flag_dispute_with_reason(&self.w.buyer, &reason);
        self.w.advance(NEGOTIATION + 1);
    }

    fn salt(&self, i: usize) -> BytesN<32> {
        BytesN::from_array(&self.w.env, &[i as u8 + 1; 32])
    }

    fn hash(&self, i: usize, vote: PanelVote) -> BytesN<32> {
        panel_commitment(
            &self.w.env,
            &self.w.contract.address,
            &self.arbiters[i],
            self.w
                .contract
                .get_panel_state()
                .expect("panel state")
                .commit_deadline,
            vote,
            &self.salt(i),
        )
    }

    fn commit(&self, i: usize, vote: PanelVote) {
        self.w
            .contract
            .commit_panel_vote(&self.arbiters[i], &self.hash(i, vote));
    }

    fn reveal(&self, i: usize, vote: PanelVote) {
        self.w
            .contract
            .reveal_panel_vote(&self.arbiters[i], &vote, &self.salt(i));
    }

    fn to_reveal_phase(&self) {
        let s = self.w.contract.get_panel_state().unwrap();
        self.w.set_time(s.commit_deadline + 1);
    }

    fn past_reveal_phase(&self) {
        let s = self.w.contract.get_panel_state().unwrap();
        self.w.set_time(s.reveal_deadline + 1);
    }

    /// Commits and reveals `votes[i]` for arbiter `i`.
    fn vote_all(&self, votes: &[PanelVote]) {
        for (i, v) in votes.iter().enumerate() {
            self.commit(i, *v);
        }
        self.to_reveal_phase();
        for (i, v) in votes.iter().enumerate() {
            self.reveal(i, *v);
        }
    }

    fn escrowed(&self) -> i128 {
        self.w.token.balance(&self.w.contract.address)
    }

    /// No ruling: `tally_panel` refuses, and the ordinary timeout restores the
    /// pre-dispute status with no funds moved.
    fn assert_falls_back_to_the_timeout(&self) {
        self.past_reveal_phase();
        assert_eq!(
            self.w.contract.try_tally_panel(),
            Err(Ok(Error::PanelNoRuling))
        );
        let deadline = self.w.contract.get_commitment().dispute_deadline;
        self.w.set_time(deadline + 1);
        self.w.contract.expire_dispute_window();
        assert_eq!(self.w.status(), Status::Locked);
        assert_eq!(self.escrowed(), DEPOSIT);
        assert_eq!(self.w.contract.get_panel_state(), None);
        assert_eq!(self.w.contract.get_commitment().dispute_count, 1);
    }
}

fn emitted(w: &World, event: impl soroban_sdk::Event) -> bool {
    let want = event.to_xdr(&w.env, &w.contract.address);
    w.env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .contains(&want)
}

fn signers(w: &World) -> std::vec::Vec<Address> {
    w.env
        .auths()
        .into_iter()
        .filter(|(_, inv)| {
            matches!(&inv.function, AuthorizedFunction::Contract((id, _, _)) if id == &w.contract.address)
        })
        .map(|(signer, _)| signer)
        .collect()
}

// ---------------------------------------------------------------------------
// #442 — the four scenarios named in the issue
// ---------------------------------------------------------------------------

#[test]
fn honest_majority_outvotes_a_dissenter() {
    let p = Panel::voting(3, 2);
    p.vote_all(&[CANCEL, split(10_000), CANCEL]);

    // Every vote is open, so the tally need not wait for the reveal deadline.
    p.w.contract.tally_panel();
    assert!(emitted(
        &p.w,
        PanelRuled {
            reason: DisputeReason::CounterpartyConduct,
            outcome: RulingOutcome::CancelAndRefund,
            votes: 2,
            target_status: Status::Cancelled,
            coop_amount: 0,
            buyer_amount: DEPOSIT,
        }
    ));
    assert!(emitted(
        &p.w,
        Payout {
            reason: symbol_short!("ruling"),
            to: p.w.buyer.clone(),
            amount: DEPOSIT,
        }
    ));
    assert_eq!(p.w.status(), Status::Cancelled);
    assert_eq!(p.escrowed(), 0);
    assert_eq!(p.w.token.balance(&p.w.buyer), p.w.total_amount);
    for a in &p.arbiters {
        assert_eq!(
            p.w.token.balance(a),
            0,
            "an arbiter never receives escrow funds"
        );
    }
    assert_eq!(p.w.contract.get_panel_state(), None);
    assert_eq!(p.w.contract.get_dispute_context(), None);
}

#[test]
fn a_split_vote_falls_back_to_the_timeout_outcome() {
    // Three different outcomes: nobody reaches two.
    let p = Panel::voting(3, 2);
    p.vote_all(&[CANCEL, split(5_000), RESUME]);
    p.assert_falls_back_to_the_timeout();

    // The same outcome with different shares is not the same ruling.
    let p = Panel::voting(2, 2);
    p.vote_all(&[split(5_000), split(5_001)]);
    p.assert_falls_back_to_the_timeout();

    // A 2-2 tie where both sides reach the threshold is still no ruling.
    let p = Panel::voting(4, 2);
    p.vote_all(&[CANCEL, split(5_000), split(5_000), CANCEL]);
    p.assert_falls_back_to_the_timeout();
}

#[test]
fn a_non_revealed_vote_does_not_count() {
    // Two committed the same vote, only one opened it: 1 of 2 is no ruling.
    let p = Panel::voting(3, 2);
    p.commit(0, CANCEL);
    p.commit(1, CANCEL);
    p.to_reveal_phase();
    p.reveal(0, CANCEL);
    assert_eq!(
        p.w.contract.try_tally_panel(),
        Err(Ok(Error::PanelVotingOpen)),
        "the silent arbiter can still reveal"
    );
    p.assert_falls_back_to_the_timeout();

    // One silent arbiter cannot block the other two.
    let p = Panel::voting(3, 2);
    p.commit(0, CANCEL);
    p.commit(1, CANCEL);
    p.commit(2, RESUME);
    p.to_reveal_phase();
    p.reveal(0, CANCEL);
    p.reveal(1, CANCEL);
    p.past_reveal_phase();
    p.w.contract.tally_panel();
    assert_eq!(p.w.status(), Status::Cancelled);
}

#[test]
fn a_late_reveal_is_refused_and_does_not_count() {
    let p = Panel::voting(3, 2);
    p.commit(0, CANCEL);
    p.commit(1, CANCEL);
    let s = p.w.contract.get_panel_state().unwrap();
    p.w.set_time(s.reveal_deadline);
    p.reveal(0, CANCEL); // the deadline second itself is still in time
    p.w.set_time(s.reveal_deadline + 1);
    assert_eq!(
        p.w.contract
            .try_reveal_panel_vote(&p.arbiters[1], &CANCEL, &p.salt(1)),
        Err(Ok(Error::PanelRevealClosed))
    );
    p.assert_falls_back_to_the_timeout();
}

// ---------------------------------------------------------------------------
// #442 — phases, tally rules, commitment binding
// ---------------------------------------------------------------------------

#[test]
fn phase_boundaries_are_exact() {
    let p = Panel::draft(2, 1);
    p.w.contract.lock();
    let t0 = p.w.now();
    p.w.contract.flag_dispute(&p.w.buyer, &None, &None);
    let s = p.w.contract.get_panel_state().unwrap();
    assert_eq!(s.commit_opens, t0 + NEGOTIATION);
    assert_eq!(s.commit_deadline, t0 + NEGOTIATION + COMMIT);
    assert_eq!(s.reveal_deadline, t0 + NEGOTIATION + COMMIT + REVEAL);
    assert!(s.ballots.is_empty());

    let try_commit = |i: usize| {
        p.w.contract
            .try_commit_panel_vote(&p.arbiters[i], &p.hash(i, CANCEL))
    };
    let try_reveal = |i: usize| {
        p.w.contract
            .try_reveal_panel_vote(&p.arbiters[i], &CANCEL, &p.salt(i))
    };

    p.w.set_time(s.commit_opens);
    assert_eq!(try_commit(0), Err(Ok(Error::NegotiationWindowNotPassed)));
    p.w.set_time(s.commit_opens + 1);
    assert_eq!(try_commit(0), Ok(Ok(())));
    p.w.set_time(s.commit_deadline);
    assert_eq!(try_reveal(0), Err(Ok(Error::PanelRevealNotOpen)));
    assert_eq!(
        p.w.contract.try_tally_panel(),
        Err(Ok(Error::PanelVotingOpen))
    );
    p.w.set_time(s.commit_deadline + 1);
    assert_eq!(try_commit(1), Err(Ok(Error::PanelCommitClosed)));
    assert_eq!(try_reveal(1), Err(Ok(Error::PanelVoteNotCommitted)));
    assert_eq!(
        p.w.contract.try_tally_panel(),
        Err(Ok(Error::PanelVotingOpen))
    );
    assert_eq!(try_reveal(0), Ok(Ok(())));
    assert_eq!(try_reveal(0), Err(Ok(Error::PanelVoteAlreadyCast)));
    p.w.contract.tally_panel();
    assert_eq!(p.w.status(), Status::Cancelled);
}

#[test]
fn an_empty_commit_phase_leaves_only_the_timeout() {
    let p = Panel::voting(3, 1);
    p.to_reveal_phase();
    assert_eq!(
        p.w.contract
            .try_reveal_panel_vote(&p.arbiters[0], &CANCEL, &p.salt(0)),
        Err(Ok(Error::PanelVoteNotCommitted))
    );
    assert_eq!(
        p.w.contract.try_tally_panel(),
        Err(Ok(Error::PanelNoRuling))
    );
    p.assert_falls_back_to_the_timeout();
}

#[test]
fn the_most_votes_win_and_a_leader_can_be_overtaken() {
    // Threshold 1: plurality decides, whatever order the ballots came in.
    let p = Panel::voting(5, 1);
    p.vote_all(&[CANCEL, RESUME, split(2_500), split(2_500), split(2_500)]);
    p.w.contract.tally_panel();
    assert_eq!(p.w.status(), Status::Settled);
    assert_eq!(p.w.token.balance(&p.w.cooperative), DEPOSIT / 4);

    // A tie below the leader does not matter.
    let p = Panel::voting(6, 1);
    p.vote_all(&[
        CANCEL,
        split(2_500),
        split(2_500),
        split(2_500),
        RESUME,
        CANCEL,
    ]);
    p.w.contract.tally_panel();
    assert_eq!(p.w.status(), Status::Settled);

    // Exactly one vote short of the threshold is no ruling.
    let p = Panel::voting(3, 3);
    p.vote_all(&[CANCEL, CANCEL, RESUME]);
    p.assert_falls_back_to_the_timeout();
}

#[test]
fn a_copied_commitment_cannot_be_revealed_by_the_copier() {
    let p = Panel::voting(3, 2);
    let original = p.hash(0, CANCEL);
    p.w.contract.commit_panel_vote(&p.arbiters[0], &original);
    p.w.contract.commit_panel_vote(&p.arbiters[1], &original);
    p.to_reveal_phase();
    p.reveal(0, CANCEL);
    // The copier now knows vote and salt, and still cannot open its own ballot.
    assert_eq!(
        p.w.contract
            .try_reveal_panel_vote(&p.arbiters[1], &CANCEL, &p.salt(0)),
        Err(Ok(Error::PanelCommitmentMismatch))
    );
}

#[test]
fn a_reveal_must_match_vote_share_and_salt() {
    let p = Panel::voting(2, 1);
    p.commit(0, split(4_000));
    p.to_reveal_phase();
    for (vote, salt) in [
        (CANCEL, p.salt(0)),
        (split(4_001), p.salt(0)),
        (split(4_000), p.salt(1)),
    ] {
        assert_eq!(
            p.w.contract
                .try_reveal_panel_vote(&p.arbiters[0], &vote, &salt),
            Err(Ok(Error::PanelCommitmentMismatch))
        );
    }
    p.reveal(0, split(4_000));
}

/// The hash layout is an off-chain interface. This vector was computed outside
/// this crate from the documented layout, so a change to either side shows.
#[test]
fn the_commitment_layout_matches_an_independent_vector() {
    let env = Env::default();
    let contract = |b: u8| {
        use soroban_sdk::{xdr, TryFromVal};
        let sc = xdr::ScAddress::Contract(xdr::ContractId(xdr::Hash([b; 32])));
        Address::try_from_val(&env, &xdr::ScVal::Address(sc)).unwrap()
    };
    let got = panel_commitment(
        &env,
        &contract(0x11),
        &contract(0x22),
        1_700_000_000,
        split(2_500),
        &BytesN::from_array(&env, &[0x33; 32]),
    );
    let mut hex = std::string::String::new();
    for b in got.to_array() {
        hex.push_str(&std::format!("{b:02x}"));
    }
    assert_eq!(hex, include_str!("fixtures/panel_commitment.txt").trim());
}

#[test]
fn votes_the_dispute_does_not_allow_cannot_be_revealed() {
    let p = Panel::draft(3, 1);
    p.w.contract.lock();
    p.flag(DisputeReason::Quantity);
    let attested = PanelVote {
        outcome: RulingOutcome::SettleAsAttested,
        coop_bps: 0,
    };
    p.commit(0, CANCEL);
    p.commit(1, split(10_001));
    p.commit(2, attested);
    p.to_reveal_phase();
    for (i, vote, err) in [
        (0, CANCEL, Error::DisallowedDisputeOutcome),
        (1, split(10_001), Error::InvalidBps),
        (2, attested, Error::DeliveryNotAttested),
    ] {
        assert_eq!(
            p.w.contract
                .try_reveal_panel_vote(&p.arbiters[i], &vote, &p.salt(i)),
            Err(Ok(err))
        );
    }
    p.assert_falls_back_to_the_timeout();
}

#[test]
fn the_timeout_cannot_discard_a_ruling_the_panel_has_reached() {
    let p = Panel::voting(3, 2);
    p.vote_all(&[CANCEL, CANCEL, RESUME]);
    let c = p.w.contract.get_commitment();
    p.w.set_time(c.dispute_deadline);
    assert_eq!(
        p.w.contract.try_expire_dispute_window(),
        Err(Ok(Error::DisputeWindowNotPassed))
    );
    p.w.set_time(c.dispute_deadline + 1);
    assert_eq!(
        p.w.contract.try_expire_dispute_window(),
        Err(Ok(Error::PanelRulingPending))
    );
    p.w.contract.tally_panel();
    assert_eq!(p.w.status(), Status::Cancelled);
}

#[test]
fn the_dispute_window_always_outlasts_the_vote() {
    // The default remainder window is longer than the panel's windows ...
    let p = Panel::draft(3, 2);
    p.w.contract.lock();
    let t0 = p.w.now();
    p.w.contract.flag_dispute(&p.w.buyer, &None, &None);
    assert_eq!(
        p.w.contract.get_commitment().dispute_deadline,
        t0 + REMAINDER_WINDOW
    );

    // ... and when it is not, the panel's windows win.
    let w = world(1_500, 2_000);
    let a = Address::generate(&w.env);
    let mut cfg = config(&[a], &w.env, 1);
    cfg.reveal_window_secs = MAX_PANEL_WINDOW_SECS;
    w.contract.configure_arbiter_panel(&cfg);
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);
    assert_eq!(
        w.contract.get_commitment().dispute_deadline,
        w.contract.get_panel_state().unwrap().reveal_deadline
    );
}

#[test]
fn the_parties_can_still_settle_during_the_vote() {
    let p = Panel::voting(3, 2);
    p.vote_all(&[CANCEL, CANCEL, CANCEL]);
    p.w.contract.resolve_dispute();
    assert_eq!(p.w.status(), Status::Locked);
    assert_eq!(p.w.contract.get_panel_state(), None);
    assert_eq!(p.w.contract.try_tally_panel(), Err(Ok(Error::InvalidState)));

    let p = Panel::voting(3, 2);
    p.commit(0, CANCEL);
    p.w.contract.resolve_dispute_split(&5_000);
    assert_eq!(p.w.status(), Status::SettledBySplit);
    assert_eq!(p.w.contract.get_panel_state(), None);
}

#[test]
fn a_second_dispute_starts_a_fresh_vote() {
    let p = Panel::voting(1, 1);
    p.commit(0, RESUME);
    let first = p.hash(0, RESUME);
    p.to_reveal_phase();
    p.reveal(0, RESUME);
    p.w.contract.tally_panel();
    assert_eq!(p.w.status(), Status::Locked);
    assert_eq!(p.escrowed(), DEPOSIT);

    p.flag(DisputeReason::Other);
    assert!(p.w.contract.get_panel_state().unwrap().ballots.is_empty());
    // Same arbiter, vote and salt: the round still changes the hash.
    assert_ne!(first, p.hash(0, RESUME));
    p.w.contract.commit_panel_vote(&p.arbiters[0], &first);
    p.to_reveal_phase();
    assert_eq!(
        p.w.contract
            .try_reveal_panel_vote(&p.arbiters[0], &RESUME, &p.salt(0)),
        Err(Ok(Error::PanelCommitmentMismatch))
    );
}

// ---------------------------------------------------------------------------
// #442 — configuration and auth
// ---------------------------------------------------------------------------

#[test]
fn panel_configuration_is_validated() {
    // Literals, so a changed limit cannot pass by being compared with itself.
    assert_eq!(MAX_PANEL_ARBITERS, 7);
    assert_eq!(MAX_PANEL_WINDOW_SECS, 2_592_000); // 30 days
    let w = world(1_500, 2_000);
    let a = Address::generate(&w.env);
    let b = Address::generate(&w.env);
    let many: std::vec::Vec<_> = (0..=MAX_PANEL_ARBITERS)
        .map(|_| Address::generate(&w.env))
        .collect();
    let bad = |cfg: PanelConfig, err: Error| {
        assert_eq!(w.contract.try_configure_arbiter_panel(&cfg), Err(Ok(err)));
    };
    bad(config(&[], &w.env, 1), Error::InvalidArbiterConfig);
    bad(config(&many, &w.env, 2), Error::InvalidArbiterConfig);
    bad(
        config(&[a.clone(), b.clone()], &w.env, 0),
        Error::InvalidArbiterConfig,
    );
    bad(
        config(&[a.clone(), b.clone()], &w.env, 3),
        Error::InvalidArbiterConfig,
    );
    bad(
        config(&[a.clone(), b.clone(), a.clone()], &w.env, 2),
        Error::InvalidArbiterConfig,
    );
    for party in [&w.buyer, &w.cooperative, &w.warehouse] {
        bad(
            config(&[a.clone(), party.clone()], &w.env, 1),
            Error::InvalidArbiterConfig,
        );
    }
    for edit in [
        |c: &mut PanelConfig, v| c.negotiation_window_secs = v,
        |c: &mut PanelConfig, v| c.commit_window_secs = v,
        |c: &mut PanelConfig, v| c.reveal_window_secs = v,
    ] {
        for v in [0, MAX_PANEL_WINDOW_SECS + 1] {
            let mut cfg = config(core::slice::from_ref(&a), &w.env, 1);
            edit(&mut cfg, v);
            bad(cfg, Error::InvalidWindow);
        }
    }
    assert_eq!(w.contract.get_panel_config(), None);

    // The largest panel, unanimous, with the longest windows, is legal.
    let mut cfg = config(&many[1..], &w.env, MAX_PANEL_ARBITERS);
    cfg.negotiation_window_secs = MAX_PANEL_WINDOW_SECS;
    cfg.commit_window_secs = MAX_PANEL_WINDOW_SECS;
    cfg.reveal_window_secs = MAX_PANEL_WINDOW_SECS;
    w.contract.configure_arbiter_panel(&cfg);
    let mut signed = signers(&w);
    signed.sort();
    let mut want = std::vec![w.buyer.clone(), w.cooperative.clone()];
    want.sort();
    assert_eq!(signed, want);
    assert_eq!(w.contract.get_panel_config(), Some(cfg));
}

#[test]
fn a_panel_excludes_every_single_arbiter_mode_and_back() {
    let escalation = |w: &World| EscalationConfig {
        arbiter: Address::generate(&w.env),
        negotiation_window_secs: 60,
    };
    let arbitration = |w: &World| ArbiterConfig {
        arbiter: Address::generate(&w.env),
        fee_amount: 0,
        buyer_fee_bps: 5_000,
        bond_amount: 0,
        ruling_window_secs: 60,
    };
    let taken = Err(Ok(Error::ArbiterAlreadyConfigured));

    let p = Panel::draft(3, 2);
    let w = &p.w;
    assert_eq!(w.contract.try_configure_arbiter(&escalation(w)), taken);
    assert_eq!(
        w.contract.try_configure_arbitration(&arbitration(w)),
        Err(Ok(Error::ArbiterAlreadyConfigured))
    );
    let again = config(&p.arbiters, &w.env, 1);
    assert_eq!(
        w.contract.try_configure_arbiter_panel(&again),
        Err(Ok(Error::ArbiterAlreadyConfigured))
    );

    for setup in [0, 1] {
        let w = world(1_500, 2_000);
        if setup == 0 {
            w.contract.configure_arbiter(&escalation(&w));
        } else {
            w.contract.configure_arbitration(&arbitration(&w));
        }
        let cfg = config(&[Address::generate(&w.env)], &w.env, 1);
        assert_eq!(
            w.contract.try_configure_arbiter_panel(&cfg),
            Err(Ok(Error::ArbiterAlreadyConfigured))
        );
    }

    // Draft only.
    let w = world(1_500, 2_000);
    w.contract.lock();
    let cfg = config(&[Address::generate(&w.env)], &w.env, 1);
    assert_eq!(
        w.contract.try_configure_arbiter_panel(&cfg),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn voting_needs_the_panel_members_own_signature() {
    let p = Panel::voting(2, 2);
    let w = &p.w;
    let stranger = Address::generate(&w.env);
    for outsider in [&stranger, &w.buyer, &w.cooperative, &w.warehouse] {
        assert_eq!(
            w.contract.try_commit_panel_vote(outsider, &p.salt(0)),
            Err(Ok(Error::NotAPanelArbiter))
        );
    }
    w.contract
        .commit_panel_vote(&p.arbiters[0], &p.hash(0, CANCEL));
    assert!(
        emitted(
            w,
            PanelVoteCommitted {
                arbiter: p.arbiters[0].clone(),
                commitment: p.hash(0, CANCEL),
            }
        ) || w.contract.get_panel_state().unwrap().ballots.len() == 1
    );
    assert_eq!(
        w.contract.try_commit_panel_vote(&p.arbiters[0], &p.salt(0)),
        Err(Ok(Error::PanelVoteAlreadyCast))
    );

    // No signature, no ballot.
    w.env.mock_auths(&[]);
    assert!(w
        .contract
        .try_commit_panel_vote(&p.arbiters[1], &p.salt(1))
        .is_err());
    assert_eq!(w.contract.get_panel_state().unwrap().ballots.len(), 1);
    w.env.mock_all_auths();
    p.commit(1, CANCEL);
    assert_eq!(signers(w), std::vec![p.arbiters[1].clone()]);
    assert_eq!(
        w.contract.try_commit_panel_vote(&p.arbiters[1], &p.salt(1)),
        Err(Ok(Error::PanelVoteAlreadyCast)),
        "the whole panel has voted"
    );

    p.to_reveal_phase();
    assert_eq!(
        w.contract
            .try_reveal_panel_vote(&stranger, &CANCEL, &p.salt(0)),
        Err(Ok(Error::NotAPanelArbiter))
    );
    w.env.mock_auths(&[]);
    assert!(w
        .contract
        .try_reveal_panel_vote(&p.arbiters[0], &CANCEL, &p.salt(0))
        .is_err());
    w.env.mock_all_auths();
    p.reveal(0, CANCEL);
    assert_eq!(signers(w), std::vec![p.arbiters[0].clone()]);
    p.reveal(1, CANCEL);
    assert!(emitted(
        w,
        PanelVoteRevealed {
            arbiter: p.arbiters[1].clone(),
            outcome: RulingOutcome::CancelAndRefund,
            coop_bps: 0,
        }
    ));
    w.env.mock_auths(&[]);
    w.contract.tally_panel(); // permissionless
    assert!(signers(w).is_empty());
}

#[test]
fn panel_calls_need_an_open_dispute_and_a_panel() {
    let p = Panel::draft(1, 1);
    let w = world(1_500, 2_000);
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);
    for (contract, env, err) in [
        (&p.w.contract, &p.w.env, Error::InvalidState),
        (&w.contract, &w.env, Error::ArbiterNotConfigured),
    ] {
        let a = Address::generate(env);
        let h = BytesN::from_array(env, &[0; 32]);
        assert_eq!(contract.try_commit_panel_vote(&a, &h), Err(Ok(err)));
        assert_eq!(
            contract.try_reveal_panel_vote(&a, &CANCEL, &h),
            Err(Ok(err))
        );
        assert_eq!(contract.try_tally_panel(), Err(Ok(err)));
        assert_eq!(contract.get_panel_state(), None);
    }
}

#[test]
fn an_arbiter_cannot_become_a_party() {
    let refused = Err(Ok(Error::InvalidArbiterConfig));
    let p = Panel::draft(2, 1);
    assert_eq!(p.w.contract.try_reassign_buyer(&p.arbiters[1]), refused);
    assert_eq!(p.w.contract.try_reassign_operator(&p.arbiters[1]), refused);
    p.w.contract.reassign_buyer(&Address::generate(&p.w.env));
    p.w.contract.reassign_operator(&Address::generate(&p.w.env));

    let w = world(1_500, 2_000);
    let arbiter = Address::generate(&w.env);
    w.contract.configure_arbiter(&EscalationConfig {
        arbiter: arbiter.clone(),
        negotiation_window_secs: 60,
    });
    assert_eq!(w.contract.try_reassign_buyer(&arbiter), refused);

    let w = world(1_500, 2_000);
    let arbiter = Address::generate(&w.env);
    w.contract.configure_arbitration(&ArbiterConfig {
        arbiter: arbiter.clone(),
        fee_amount: 0,
        buyer_fee_bps: 0,
        bond_amount: 0,
        ruling_window_secs: 60,
    });
    assert_eq!(w.contract.try_reassign_buyer(&arbiter), refused);
    // The cooperative's standing approval (#434) does not lift the rule.
    w.contract.set_buyer_approval(&arbiter, &true);
    assert_eq!(w.contract.try_transfer_buyer(&arbiter), refused);
}

/// `get_receivable_view` (#433) must report what a ruling really paid.
#[test]
fn the_receivable_view_matches_the_balance_after_every_ruling() {
    for (outcome, bps) in [
        (RulingOutcome::CancelAndRefund, 0),
        (RulingOutcome::ForfeitToBuyer, 0),
        (RulingOutcome::DefaultToCooperative, 0),
        (RulingOutcome::SplitFunds, 2_500),
        (RulingOutcome::SettleAsAttested, 0),
    ] {
        let (w, _) = with_arbiter();
        w.drive_to_remainder_funded();
        w.contract.confirm_delivery(&(CONTRACTED_QUANTITY / 2), &1);
        dispute(&w, DisputeReason::CounterpartyConduct);
        w.contract.arbiter_rule(&outcome, &bps);
        let view = w.contract.get_receivable_view();
        let paid = w.token.balance(&w.cooperative);
        assert_eq!(view.settled, paid, "{outcome:?}");
        assert_eq!((view.min, view.max), (0, Some(0)), "{outcome:?}");
    }
}

// ---------------------------------------------------------------------------
// #441 — the single arbiter's bounds
// ---------------------------------------------------------------------------

/// Locked, with a single arbiter whose negotiation window is `NEGOTIATION`.
fn with_arbiter() -> (World, Address) {
    let w = world(1_500, 2_000);
    let arbiter = Address::generate(&w.env);
    w.contract.configure_arbiter(&EscalationConfig {
        arbiter: arbiter.clone(),
        negotiation_window_secs: NEGOTIATION,
    });
    (w, arbiter)
}

fn dispute(w: &World, reason: DisputeReason) {
    w.contract.flag_dispute_with_reason(&w.buyer, &reason);
    w.advance(NEGOTIATION + 1);
}

#[test]
fn neither_party_can_be_the_arbiter() {
    let w = world(1_500, 2_000);
    for party in [&w.buyer, &w.cooperative] {
        assert_eq!(
            w.contract.try_configure_arbiter(&EscalationConfig {
                arbiter: party.clone(),
                negotiation_window_secs: 60,
            }),
            Err(Ok(Error::InvalidArbiterConfig))
        );
    }
    assert_eq!(w.contract.get_escalation_config(), None);
}

#[test]
fn the_arbiter_cannot_act_outside_a_dispute() {
    let (w, _) = with_arbiter();
    let refused = |w: &World| {
        for outcome in [
            RulingOutcome::Resume,
            RulingOutcome::CancelAndRefund,
            RulingOutcome::SettleAsAttested,
        ] {
            assert_eq!(
                w.contract.try_arbiter_rule(&outcome, &0),
                Err(Ok(Error::InvalidState))
            );
        }
    };
    refused(&w);
    w.drive_to_delivered();
    refused(&w);
    w.contract.settle();
    refused(&w);
}

#[test]
fn settle_as_attested_pays_exactly_what_settle_would() {
    // Short delivery at the second grade, so the attestation matters.
    let deliver = |w: &World| {
        w.drive_to_remainder_funded();
        w.contract.confirm_delivery(&(CONTRACTED_QUANTITY / 2), &1);
    };
    let reference = world(1_500, 2_000);
    deliver(&reference);
    reference.contract.settle();

    let (ruled, _) = with_arbiter();
    deliver(&ruled);
    dispute(&ruled, DisputeReason::Quantity);
    ruled
        .contract
        .arbiter_rule(&RulingOutcome::SettleAsAttested, &0);

    let (by_panel, arbiter) = {
        let w = world(1_500, 2_000);
        let a = Address::generate(&w.env);
        w.contract
            .configure_arbiter_panel(&config(core::slice::from_ref(&a), &w.env, 1));
        (w, a)
    };
    deliver(&by_panel);
    let p = Panel {
        w: by_panel,
        arbiters: std::vec![arbiter],
    };
    p.flag(DisputeReason::Quantity);
    p.vote_all(&[PanelVote {
        outcome: RulingOutcome::SettleAsAttested,
        coop_bps: 0,
    }]);
    p.w.contract.tally_panel();

    let coop = reference.token.balance(&reference.cooperative);
    let buyer = reference.token.balance(&reference.buyer);
    assert!(buyer > 0, "a short delivery must refund something");
    for w in [&ruled, &p.w] {
        assert_eq!(w.status(), Status::Settled);
        assert_eq!(w.token.balance(&w.cooperative), coop);
        assert_eq!(w.token.balance(&w.buyer), buyer);
        assert_eq!(w.token.balance(&w.contract.address), 0);
    }
}

#[test]
fn settle_as_attested_needs_an_attestation_and_everything_settle_needs() {
    let (w, _) = with_arbiter();
    w.contract.lock();
    dispute(&w, DisputeReason::Quantity);
    assert_eq!(
        w.contract
            .try_arbiter_rule(&RulingOutcome::SettleAsAttested, &0),
        Err(Ok(Error::DeliveryNotAttested))
    );

    // Tranche 2 never claimed: `settle` would refuse, so the ruling does too.
    let drive = |w: &World| {
        w.contract.lock();
        w.contract.release_advance_1();
        w.contract.claim_advance_1();
        w.contract.mark_checkpoint();
        w.contract.release_advance_2();
        w.contract.ready_for_delivery();
        w.contract.fund_remainder();
        w.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    };
    let (w, _) = with_arbiter();
    drive(&w);
    dispute(&w, DisputeReason::Quantity);
    assert_eq!(
        w.contract
            .try_arbiter_rule(&RulingOutcome::SettleAsAttested, &0),
        Err(Ok(Error::TrancheUnresolved))
    );
    w.contract.claim_advance_2();
    w.contract
        .arbiter_rule(&RulingOutcome::SettleAsAttested, &0);
    assert_eq!(w.status(), Status::Settled);
    assert_eq!(w.token.balance(&w.cooperative), w.total_amount);

    // A panel ruling that cannot be applied must not freeze the deal.
    let p = Panel::draft(1, 1);
    drive(&p.w);
    p.flag(DisputeReason::Quantity);
    p.vote_all(&[PanelVote {
        outcome: RulingOutcome::SettleAsAttested,
        coop_bps: 0,
    }]);
    assert_eq!(
        p.w.contract.try_tally_panel(),
        Err(Ok(Error::PanelNoRuling))
    );
    let deadline = p.w.contract.get_commitment().dispute_deadline;
    p.w.set_time(deadline + 1);
    p.w.contract.expire_dispute_window();
    assert_eq!(p.w.status(), Status::Delivered);
}

/// Regression: `arbiter_rule` used to pay out the raw token balance, so fees
/// and bond held by `configure_arbitration` went to whoever won the ruling.
#[test]
fn a_ruling_returns_arbitration_money_to_whoever_paid_it() {
    for outcome in [
        RulingOutcome::Resume,
        RulingOutcome::CancelAndRefund,
        RulingOutcome::DefaultToCooperative,
    ] {
        let (w, _) = with_arbiter();
        let bonded = Address::generate(&w.env);
        w.contract.configure_arbitration(&ArbiterConfig {
            arbiter: bonded.clone(),
            fee_amount: 1_000,
            buyer_fee_bps: 5_000,
            bond_amount: 2_000,
            ruling_window_secs: 60,
        });
        w.token_admin.mint(&w.cooperative, &500);
        w.token_admin.mint(&bonded, &2_000);
        w.contract.lock();
        dispute(&w, DisputeReason::CounterpartyConduct);
        w.contract.fund_arbiter_fee(&w.buyer);
        w.contract.fund_arbiter_fee(&w.cooperative);
        w.contract.accept_arbitration();

        w.contract.arbiter_rule(&outcome, &0);

        let spent = w.total_amount - DEPOSIT;
        let (buyer, coop, held) = match outcome {
            RulingOutcome::Resume => (spent, 500, DEPOSIT),
            RulingOutcome::CancelAndRefund => (w.total_amount, 500, 0),
            _ => (spent, 500 + DEPOSIT, 0),
        };
        assert_eq!(w.token.balance(&bonded), 2_000, "{outcome:?}: bond");
        assert_eq!(w.token.balance(&w.buyer), buyer, "{outcome:?}: buyer");
        assert_eq!(w.token.balance(&w.cooperative), coop, "{outcome:?}: coop");
        assert_eq!(
            w.token.balance(&w.contract.address),
            held,
            "{outcome:?}: escrow"
        );
        assert_eq!(
            w.contract.get_arbitration_state().phase,
            ArbitrationPhase::None
        );
    }
}

// ---------------------------------------------------------------------------
// Property: any vote pattern
// ---------------------------------------------------------------------------

/// What an arbiter does: stay silent, commit and not reveal, or vote.
#[derive(Clone, Copy, Debug)]
enum Act {
    Silent,
    CommitOnly(PanelVote),
    Vote(PanelVote),
}

fn arb_vote() -> impl Strategy<Value = PanelVote> {
    prop_oneof![
        Just(CANCEL),
        Just(RESUME),
        Just(split(5_000)),
        Just(split(0))
    ]
}

fn arb_act() -> impl Strategy<Value = Act> {
    prop_oneof![
        1 => Just(Act::Silent),
        1 => arb_vote().prop_map(Act::CommitOnly),
        4 => arb_vote().prop_map(Act::Vote),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// For every panel size, threshold and behaviour: a ruling happens exactly
    /// when one vote has `threshold` supporters and more than any other,
    /// exactly one of tally and timeout can end the dispute, and no token
    /// leaves the buyer, the cooperative and the escrow.
    #[test]
    fn the_tally_matches_a_naive_count_and_conserves_funds(
        acts in prop::collection::vec(arb_act(), 1..=MAX_PANEL_ARBITERS as usize),
        threshold_seed in 0u32..100,
    ) {
        let n = acts.len();
        let threshold = threshold_seed % n as u32 + 1;
        let env = Env::new_with_config(EnvTestConfig { capture_snapshot_at_drop: false });
        env.mock_all_auths();
        env.ledger().set_timestamp(1_000);
        let w = common::world_in(
            &env,
            Address::generate(&env),
            Address::generate(&env),
            Address::generate(&env),
            1_500,
            2_000,
            3_600,
        );
        let arbiters: std::vec::Vec<_> = (0..n).map(|_| Address::generate(&env)).collect();
        w.contract.configure_arbiter_panel(&config(&arbiters, &env, threshold));
        let p = Panel { w, arbiters };
        p.w.contract.lock();
        p.flag(DisputeReason::CounterpartyConduct);

        for (i, act) in acts.iter().enumerate() {
            if let Act::CommitOnly(v) | Act::Vote(v) = act {
                p.commit(i, *v);
            }
        }
        p.to_reveal_phase();
        let mut votes = std::vec::Vec::new();
        for (i, act) in acts.iter().enumerate() {
            if let Act::Vote(v) = act {
                p.reveal(i, *v);
                votes.push(*v);
            }
        }

        let count = |v: &PanelVote| votes.iter().filter(|o| *o == v).count() as u32;
        let options = [CANCEL, RESUME, split(5_000), split(0)];
        let top = options.iter().map(&count).max().unwrap();
        let leaders: std::vec::Vec<_> = options.iter().filter(|v| count(v) == top).collect();
        let expected = (top >= threshold && leaders.len() == 1).then(|| *leaders[0]);

        let deadline = p.w.contract.get_commitment().dispute_deadline;
        p.w.set_time(deadline + 1);
        match expected {
            None => {
                prop_assert_eq!(p.w.contract.try_tally_panel(), Err(Ok(Error::PanelNoRuling)));
                p.w.contract.expire_dispute_window();
                prop_assert_eq!(p.w.status(), Status::Locked);
            }
            Some(v) => {
                prop_assert_eq!(
                    p.w.contract.try_expire_dispute_window(),
                    Err(Ok(Error::PanelRulingPending))
                );
                p.w.contract.tally_panel();
                let (status, coop) = match v.outcome {
                    RulingOutcome::Resume => (Status::Locked, 0),
                    RulingOutcome::CancelAndRefund => (Status::Cancelled, 0),
                    _ => (Status::Settled, DEPOSIT * i128::from(v.coop_bps) / 10_000),
                };
                prop_assert_eq!(p.w.status(), status);
                prop_assert_eq!(p.w.token.balance(&p.w.cooperative), coop);
            }
        }
        prop_assert_eq!(
            p.w.token.balance(&p.w.buyer) + p.w.token.balance(&p.w.cooperative) + p.escrowed(),
            p.w.total_amount
        );
    }
}
