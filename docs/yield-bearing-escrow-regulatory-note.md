# Regulatory note: yield-bearing escrow and HarvestLock's custody posture

**Status:** analysis for discussion and counsel review — **not legal advice**.
**Issues:** [#439](https://github.com/Agrisettle/HarvestLock-Contracts/issues/439) (this note), with the yield feature tracked in
[#429](https://github.com/Agrisettle/HarvestLock-Contracts/issues/429) (Blend supply), 
[#430](https://github.com/Agrisettle/HarvestLock-Contracts/issues/430) (distribution policy),
[#437](https://github.com/Agrisettle/HarvestLock-Contracts/issues/437) (principal conservation property),
[#438](https://github.com/Agrisettle/HarvestLock-Contracts/issues/438) (Blend testnet integration).
**PRD references:** §4.5 *Custody and regulatory posture*, PRD open questions 04 and 10, and the
"Idle capital cost" row in the risk table (Phase 4 names "Yield-bearing escrow via Blend").

This note writes down the question before the feature ships. It does not approve the feature.
It records the case that the current custody posture rests on, why a yield-bearing escrow may
change that case, what must be asked of Nigerian counsel, and which product guardrails must hold
unless counsel advises otherwise.

## 1. The current position in PRD §4.5

PRD §4.5 argues for the lower regulatory tier because HarvestLock is designed as
non-custodial software:

1. **HarvestLock holds no keys to escrowed funds.** Release requires buyer plus
   warehouse-operator attestation. HarvestLock operates software; it is not a signer.
2. **HarvestLock never converts to fiat.** The cooperative off-ramps through a licensed anchor
   under that anchor's licence and KYC.
3. **Escrow is non-custodial by construction.** Release conditions are fixed at lock-in, with no
   unilateral drain, pause, or redirect. Nobody — including HarvestLock — can decide where the
   money goes after the terms are fixed.
4. **Arbitration is separated from custody.** Where a human tiebreak is unavoidable, the key sits
   with a party that is not HarvestLock.

The contract matches that description today: there is no admin key, no owner, no pause, no upgrade
entry point, and no HarvestLock address anywhere in the contract (threat model entry 26). Every
fund movement is fixed by the commitment terms and an explicit party-authorized call.

PRD open question 04 already asks Nigerian counsel which capital tier a non-custodial escrow
platform falls under, the scope of VASP "facilitation", and whether the non-recoverable advance is
lending. Open question 10 asks for a comment on the SEC draft rules on how non-custodial escrow
software is categorised. The planned comment was framed around the current escrow design — before
any yield-bearing behaviour existed.

## 2. Why a yield-bearing escrow changes the facts

The proposed feature ([#429](https://github.com/Agrisettle/HarvestLock-Contracts/issues/429)) would
let an escrow supply idle escrowed funds to a Blend lending pool and earn yield. That adds
behaviour the current custody analysis does not cover:

- **The contract becomes an active participant in a lending market.** It is no longer only holding
  funds until fixed conditions occur. It supplies them to a third-party pool, tracks a position,
  withdraws just in time for claims and settlement, and accounts for accrued yield separately from
  principal.
- **Someone chooses the pool and the strategy.** Even if the contract enforces the choice, a
  regulator may ask who designed the strategy, who selected or listed the pool, who decides how
  much is supplied, and whether HarvestLock (through code or through the API) is arranging an
  investment.
- **The asset is at risk while supplied.** Pool failure, illiquidity, a bad debt event, an oracle
  or contract bug in the pool, or a depeg can reduce what is recoverable at the moment a tranche,
  refund, cancel, or settlement is due. "Principal is always returned" is an accounting promise
  that depends on the pool and on liquidity, not only on the escrow state machine.
- **Yield creates a return to a party.** Who receives it (buyer, cooperative, or a split) and how
  it is described ("yield", "interest", "return") raises disclosure, tax, consumer-protection, and
  possibly securities/collective-investment questions that principal-only escrow did not raise.

In short: supplying escrowed funds to a lending pool may look to a regulator like investment
management, lending facilitation, or custody of a yield-bearing asset rather than passive escrow
software. The answer is not obvious from §4.5 alone. It must be put to counsel in writing.

### 2.1 What does not change

- HarvestLock still holds no keys and is still not a signer if the contract has no HarvestLock
  address, no admin/upgrade/pause path, and no discretionary control over the pool position.
- Principal accounting can remain strictly separate from yield accounting.
- Buyers and cooperatives can retain the right to opt in or leave the feature off entirely.
- The Rung 1 behaviour (no yield strategy configured) remains byte-for-byte the current escrow.

Those points support the non-custodial argument. They do **not** by themselves answer whether
building a yield-bearing product changes the regulatory category of the product.

## 3. Questions to put to counsel

These are the questions this note asks Nigerian counsel to answer before mainnet use of any yield
feature. They should be reviewed alongside PRD open questions 04 and 10, and against the final SEC
rules rather than the August draft where the two differ.

1. **Custody category.** Does a contract that supplies escrowed funds to a third-party lending
   pool, with no HarvestLock key or discretion, change the custody analysis in PRD §4.5? Does it
   move HarvestLock out of the "non-custodial escrow software" description and into a custody,
   investment-management, fund-management, or platform-operator category? Which tier under SEC
   Circular 26-1 and the final digital-asset rules would apply?
2. **VASP facilitation and licensing.** If HarvestLock builds the yield strategy, selects or
   publishes a default pool, or exposes it in its API, does that amount to VASP facilitation,
   investment advice, collective investment scheme operation, deposit-taking, or lending?
3. **Party choice vs HarvestLock choice.** Does the answer change if the pool is chosen by the
   buyer and cooperative per commitment, the contract pins that pool with no rebalancing, and
   HarvestLock has no key, no discretion, and no default pool? What if the API offers a list of
   vetted pools or a default configuration?
4. **Legal nature of the pool position and yield.** Who owns the pool position and the accrued
   yield? Is the yield interest, a return on an investment, or something else? What disclosure,
   tax reporting, withholding, or consumer-protection duties follow? Can the product be marketed
   with the words "yield" or "interest"?
5. **Principal risk and liability.** What must be disclosed about pool failure, illiquidity, smart
   contract risk, and possible loss of principal? Can HarvestLock and the other parties disclaim
   liability for pool failure in the terms, and what happens if principal cannot be withdrawn when
   a tranche or settlement is due?
6. **Interaction with open question 04(b).** Does earning yield on escrowed advances change the
   analysis of whether the non-recoverable advance is lending, or create a second lending
   question?
7. **Open question 10 / SEC engagement.** The SEC draft comment window referenced in PRD open
   question 10 was framed around non-custodial escrow without yield. Does HarvestLock need to
   make a follow-up submission or notify the regulator if a yield-bearing version is piloted?
   What record of the design and of this note should be kept?
8. **AML/KYC, sanctions, and cross-border issues.** Does supplying to a pooled lending contract
   change the KYC/AML obligations on the parties or on HarvestLock, or create token/position
   reporting obligations?
9. **Operator and cooperative roles.** Does the warehouse operator's or cooperative's involvement
   in selecting or receiving yield change their regulatory position or the escrow's?
10. **Testnet vs mainnet.** Is a testnet-only pilot with the feature off by default acceptable
    while these questions are answered? What must be true before mainnet?

## 4. Product guardrails until counsel answers

These guardrails are proposed as non-negotiable defaults for the yield work. They preserve the
strongest parts of the current non-custodial design and keep the feature from becoming a
discretionary investment product by accident:

- **Off by default.** No `yield_strategy` means the current contract behaviour, unchanged. Rung 1
  deals must not depend on any pool.
- **Opt-in by the parties, not by HarvestLock.** Enabling yield requires explicit consent from the
  buyer and cooperative (and, if the terms require it, the warehouse operator), recorded in the
  commitment. HarvestLock cannot switch it on.
- **Parties choose the pool.** The pool address and maximum utilisation are fixed per commitment
  at the parties' direction. The contract does not rebalance between pools, chase rates, or accept
  a later pool change from HarvestLock. The API should not present a single default pool as advice
  without counsel's clearance.
- **No HarvestLock key, address, or privileged role.** No admin, pause, upgrade, or HarvestLock
  signer is added. Supplying and withdrawing are mechanical consequences of the fixed strategy
  and the deal's existing state transitions. Withdrawals only fund obligations the terms already
  define; no new destination or discretionary transfer is introduced.
- **Principal is ring-fenced from yield.** Principal accounting stays exact on every terminal path.
  Yield is tracked separately, never used to mask a principal shortfall, and distributed only
  according to the policy agreed at lock-in ([#430](https://github.com/Agrisettle/HarvestLock-Contracts/issues/430)).
  The property test in [#437](https://github.com/Agrisettle/HarvestLock-Contracts/issues/437)
  must prove principal conservation and no payout above available funds.
- **Bounded exposure and fail-closed behaviour.** A cap on utilisation, no leverage, and no
  rehypothecation beyond the named pool. If the pool is illiquid or a withdrawal fails, the
  contract must fail closed and keep the principal claim recorded rather than silently paying a
  wrong party.
- **Disclosure.** Terms shown to parties must state the pool, the risks (including loss of
  principal if the pool fails), who receives yield, and that HarvestLock does not custody or
  guarantee the pool position.
- **Counsel gate.** No mainnet yield deployment until counsel has answered §3 and the answers are
  recorded in this repository. A testnet pilot stays opt-in and off by default.

## 5. Conclusion and recommendation

The current escrow's custody posture is unusually strong because it is non-custodial by
construction, not merely by policy. A yield-bearing escrow adds a new activity — supplying
escrowed funds to a lending pool and distributing the return — that is not covered by PRD §4.5's
existing reasoning.

**Recommendation:** treat the yield feature as gated on counsel's written answer to §3. Keep it
off by default, party-selected, keyless, and bounded by the guardrails in §4 until then. Update
PRD §4.5 and open questions 04/10 with counsel's conclusions and with a link to this note before
any mainnet release.

## Related issues and documents

- PRD §4.5, open questions 04 and 10 —
  [HarvestLock PRD](https://github.com/Agrisettle/HarvestLock/blob/main/docs/PRD.md)
- [#429 — Yield-bearing escrow: supply the idle deposit to a Blend pool](https://github.com/Agrisettle/HarvestLock-Contracts/issues/429)
- [#430 — Yield distribution policy agreed at lock](https://github.com/Agrisettle/HarvestLock-Contracts/issues/430)
- [#437 — Property test: yield never touches principal on any terminal path](https://github.com/Agrisettle/HarvestLock-Contracts/issues/437)
- [#438 — Integration test against a real Blend testnet pool](https://github.com/Agrisettle/HarvestLock-Contracts/issues/438)
- [Threat model](./threat-model.md) and [authorization matrix](./authorization-matrix.md)
