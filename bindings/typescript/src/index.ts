import { Buffer } from "buffer";
import { Address } from "@stellar/stellar-sdk";
import {
  AssembledTransaction,
  Client as ContractClient,
  ClientOptions as ContractClientOptions,
  MethodOptions,
  Result,
  Spec as ContractSpec,
} from "@stellar/stellar-sdk/contract";
import type {
  u32,
  i32,
  u64,
  i64,
  u128,
  i128,
  u256,
  i256,
  Option,
  Timepoint,
  Duration,
} from "@stellar/stellar-sdk/contract";
export * from "@stellar/stellar-sdk";
export * as contract from "@stellar/stellar-sdk/contract";
export * as rpc from "@stellar/stellar-sdk/rpc";

if (typeof window !== "undefined") {
  //@ts-ignore Buffer exists
  window.Buffer = window.Buffer || Buffer;
}




/**
 * Errors returned by contract entry points. Each variant is encoded as a
 * fixed `u32` discriminant (`#[contracterror]`) so the generated host value
 * is stable across builds and can be matched by off-chain clients without
 * inspecting source.
 */
export const Errors = {
  1: {message:"AlreadyInitialized"},
  2: {message:"NotInitialized"},
  3: {message:"InvalidState"},
  4: {message:"InvalidBps"},
  5: {message:"ZeroAmount"},
  6: {message:"InvalidWindow"},
  7: {message:"NotYetOpened"},
  8: {message:"AlreadyClaimed"},
  9: {message:"AlreadyExpired"},
  10: {message:"ClaimWindowPassed"},
  11: {message:"ClaimWindowNotPassed"},
  /**
   * A tranche is neither claimed nor expired yet — `settle` refuses to
   * run until someone resolves it via `claim_advance_*` or
   * `reclaim_advance_*`. See `settle`'s doc comment for why this is a
   * hard requirement, not just a nicety.
   */
  12: {message:"TrancheUnresolved"},
  13: {message:"RemainderAlreadyFunded"},
  /**
   * `fund_remainder` called after `remainder_deadline` has *strictly*
   * passed — the deadline second itself is still in time.
   */
  14: {message:"RemainderWindowPassed"},
  /**
   * `expire_remainder_window` called at or before
   * `remainder_deadline` — the deadline second itself still belongs to
   * the buyer's funding window, so expiry needs strictly more than the
   * deadline, not merely the deadline.
   */
  15: {message:"RemainderWindowNotPassed"},
  /**
   * `confirm_delivery` called while `ReadyForDelivery` but the buyer
   * hasn't funded the remainder yet.
   */
  16: {message:"RemainderNotFunded"},
  /**
   * `reclaim_on_nondelivery` called at or before `delivery_deadline` —
   * the deadline second itself still belongs to the cooperative.
   */
  17: {message:"DeliveryDeadlineNotPassed"},
  /**
   * `contracted_quantity` was zero at `initialize`.
   */
  18: {message:"InvalidQuantity"},
  /**
   * `grade_price_bps` was empty, or contained an entry over 10_000
   * (a grade worth more than the pre-agreed full unit price) at
   * `initialize`.
   */
  19: {message:"InvalidGradeSchedule"},
  /**
   * `confirm_delivery`'s `grade_index` didn't land inside
   * `grade_price_bps`.
   */
  20: {message:"InvalidGradeIndex"},
  /**
   * `set_allocation` called a second time — the allocation ledger is
   * one-time and immutable once recorded.
   */
  21: {message:"AllocationAlreadySet"},
  /**
   * `set_allocation`'s `members` was empty, or the sum of every
   * entry's `share_bps` exceeded 10_000.
   */
  22: {message:"InvalidAllocation"},
  /**
   * `get_allocation` called before `set_allocation` ever ran.
   */
  23: {message:"AllocationNotSet"},
  /**
   * The supplied oracle config has one of these problems:
   * - both asset fields are present or both are missing;
   * - `max_age_secs == 0`: a zero staleness bound would reject every
   * real quote, which is never what a caller actually wants (that's
   * what leaving `oracle_config` as `None` is for); or
   * - `denominated_amount <= 0` or `> MAX_DENOMINATED_AMOUNT` (#247):
   * a non-positive value would make `resolve_fx_shortfall` owe the
   * cooperative nothing after a full delivery, and an oversized one
   * would overflow `bps_amount` and trap at settlement.
   */
  24: {message:"InvalidOracleConfig"},
  /**
   * `oracle_rate` or `resolve_fx_shortfall` called but `initialize`
   * never set an `oracle_config` for this commitment — the only two
   * functions that read the oracle at all (#124).
   */
  25: {message:"OracleNotConfigured"},
  /**
   * The configured Reflector oracle returned `None` for
   * the configured asset — it doesn't quote that asset at all
   * (call the oracle's own `assets()` to check what it does quote).
   */
  26: {message:"OraclePriceUnavailable"},
  /**
   * The most recent quote is older than `oracle_config.max_age_secs`
   * allows (PRD §16.3's staleness bound) — refused rather than
   * returned, since a caller silently getting a too-old rate is worse
   * than getting no rate at all.
   */
  27: {message:"OracleStale"},
  /**
   * `resolve_fx_shortfall` called a second time — one-time and
   * immutable, same reasoning as `set_allocation`: re-resolving later
   * against a different rate would let either side game the number
   * by choosing when to call it.
   */
  28: {message:"FxAlreadyResolved"},
  /**
   * `fund_fx_shortfall`/`expire_fx_shortfall_window`/`settle` called
   * before `resolve_fx_shortfall` has run for an oracle-configured
   * commitment.
   */
  29: {message:"FxNotResolved"},
  /**
   * `settle` called while a resolved FX shortfall is still unfunded.
   */
  30: {message:"FxShortfallUnfunded"},
  /**
   * `fund_fx_shortfall`/`expire_fx_shortfall_window` called but
   * `resolve_fx_shortfall` found no shortfall at all (the escrowed
   * amount already covered the fresh-rate-converted obligation) —
   * there's nothing to fund or expire.
   */
  31: {message:"NoFxShortfall"},
  /**
   * `fund_fx_shortfall` called a second time.
   */
  32: {message:"FxShortfallAlreadyFunded"},
  /**
   * `fund_fx_shortfall` called after `fx_shortfall_deadline` has
   * *strictly* passed — too late to cure, though the deadline second
   * itself is still in time. `expire_fx_shortfall_window` is the only
   * path left from here.
   */
  33: {message:"FxShortfallWindowPassed"},
  /**
   * `expire_fx_shortfall_window` called at or before
   * `fx_shortfall_deadline` — the deadline second itself still belongs
   * to the buyer's funding window, matching `fund_fx_shortfall`'s own
   * inclusive cut-off (`now > deadline`).
   */
  34: {message:"FxShortfallWindowNotPassed"},
  /**
   * `flag_dispute`'s `flagger` argument wasn't the buyer, cooperative,
   * or warehouse operator — only a named party to the deal can flag
   * one, not an arbitrary third address.
   */
  35: {message:"NotAParty"},
  /**
   * `expire_dispute_window` called at or before `dispute_deadline` —
   * the deadline second itself is still inside the freeze. Only that
   * timeout path can produce this: `resolve_dispute` has no deadline
   * gate at all. (Either call made while `status` isn't `Disputed` is
   * covered by the same `InvalidState` every other status-gated call
   * already uses.)
   */
  36: {message:"DisputeWindowNotPassed"},
  /**
   * `initialize`'s `grade_price_bps` held more than
   * `MAX_GRADE_ENTRIES` entries — longer than any real grading
   * schedule needs, and unbounded work the contract shouldn't accept.
   */
  37: {message:"GradeScheduleTooLong"},
  /**
   * `set_allocation`'s `members` held more than
   * `MAX_ALLOCATION_MEMBERS` entries — beyond the PRD's specified
   * cooperative scale, and unbounded storage the contract shouldn't
   * accept.
   */
  38: {message:"AllocationTooLarge"},
  /**
   * `initialize`'s `total_amount` exceeded `MAX_TOTAL_AMOUNT`
   * (`i128::MAX / 10_000`) — a commitment whose `bps_amount` arithmetic
   * would overflow, and therefore one that could never be locked or
   * settled. Refused at the call that supplied the value (#249).
   */
  39: {message:"AmountTooLarge"},
  /**
   * The configured Reflector oracle returned a zero or negative price;
   * non-positive exchange rates cannot produce a valid settlement amount.
   */
  40: {message:"OraclePriceInvalid"},
  /**
   * `expire_delivery_window` called before `delivery_deadline +
   * remainder_window_secs` has strictly passed. The permissionless
   * fallback is intentionally delayed past the buyer's own reclaim
   * window to give the buyer time to act first.
   */
  41: {message:"DeliveryGraceWindowNotPassed"},
  /**
   * `flag_dispute` called after the per-commitment `MAX_DISPUTE_FLAGS`
   * cap has been reached. Only `expire_dispute_window` lapsals count
   * against the cap; `resolve_dispute` (unanimous consent) does not.
   */
  42: {message:"DisputeCapReached"},
  /**
   * `confirm_delivery` called after `delivery_deadline` has *strictly*
   * passed (`now > delivery_deadline`). The deadline second itself still
   * belongs to the operator's confirmation window; strictly after it, only
   * `reclaim_on_nondelivery` is legal (#199).
   */
  43: {message:"DeliveryDeadlinePassed"},
  /**
   * The oracle conversion's numerator or decimal divisor cannot be
   * represented as an `i128`; settlement must not trap on unusable oracle
   * values.
   */
  44: {message:"OracleConversionOutOfRange"},
  /**
   * The configured Reflector oracle returned a quote timestamp later than
   * the current ledger timestamp; future quotes cannot satisfy freshness.
   */
  45: {message:"OracleTimestampInFuture"},
  /**
   * The configured oracle contract could not answer at all (#245): the
   * cross-contract `lastprice` or `decimals` call failed in a way the
   * host lets the caller recover from. That covers an
   * `oracle_config.oracle_contract` with no contract deployed behind it,
   * a callee that panics or traps, and a callee whose reply doesn't
   * decode as the expected type. Distinct from `OraclePriceUnavailable`,
   * which means the oracle *did* answer and quotes no such asset.
   * 
   * Not every failure can become this error: the host still aborts the
   * whole invocation, with no contract error to return, when the
   * callee uses up the transaction's shared CPU/memory budget. See the
   * header of `tests/oracle_fault_injection.rs` for which failures are
   * recoverable and which still abort.
   */
  46: {message:"OracleUnavailable"},
  /**
   * `lock` called after `delivery_deadline` has *strictly* passed
   * (`now > delivery_deadline`) — the deadline second itself is still in
   * time, matching every other deadline here. The delivery window is the
   * cooperative's time to perform and it starts at `initialize` (see
   * `Commitment::delivery_deadline`), so a lock that lands after it would
   * hand the buyer an immediate `reclaim_on_nondelivery` — a `Forfeited`
   * strike against a cooperative that never had a window to deliver in
   * (#277).
   */
  47: {message:"LockAfterDeliveryDeadline"},
  /**
   * `extend_delivery_deadline` was asked to move the deadline backwards
   * or leave it unchanged.
   */
  48: {message:"DeliveryDeadlineNotExtended"},
  /**
   * `flag_dispute` (with an `evidence_hash`) or `add_evidence` would exceed
   * `MAX_DISPUTE_EVIDENCE` anchored hashes for this commitment (#445).
   */
  49: {message:"EvidenceCapReached"},
  /**
   * `configure_arbitration` called a second time — arbitration terms are
   * one-time and immutable once fixed in `Draft` (#446).
   */
  50: {message:"ArbiterAlreadyConfigured"},
  /**
   * An arbitration method was called on a commitment with no `ArbiterConfig`
   * set in `Draft` (#446).
   */
  51: {message:"ArbiterNotConfigured"},
  /**
   * `configure_arbitration` received invalid parameters: negative or
   * oversized `fee_amount` / `bond_amount` (`> MAX_TOTAL_AMOUNT`),
   * `buyer_fee_bps > 10_000`, `ruling_window_secs == 0`, or `arbiter`
   * equal to `buyer` or `cooperative` (#446).
   */
  52: {message:"InvalidArbiterConfig"},
  /**
   * `fund_arbiter_fee` called by a party whose share is already funded, or
   * after the full arbitration fee has already been escrowed (#446).
   */
  53: {message:"ArbiterFeeAlreadyFunded"},
  /**
   * `accept_arbitration` called before both parties' shares of the arbiter
   * fee have been funded (#446).
   */
  54: {message:"ArbiterFeeNotFunded"},
  /**
   * `accept_arbitration` called when the arbiter has already accepted and
   * posted the no-show bond (#446).
   */
  55: {message:"ArbitrationAlreadyAccepted"},
  /**
   * `arbiter_rule_split` or `forfeit_arbiter_bond` called when no arbiter
   * has accepted the dispute (#446).
   */
  56: {message:"ArbitrationNotAccepted"},
  /**
   * `arbiter_rule_split` called strictly after `ruling_deadline` — the
   * arbiter's ruling window has closed and the bond is subject to
   * `forfeit_arbiter_bond` (#446).
   */
  57: {message:"RulingWindowPassed"},
  /**
   * `forfeit_arbiter_bond` called at or before `ruling_deadline` — the
   * deadline second itself still belongs to the arbiter's ruling window (#446).
   */
  58: {message:"RulingWindowNotPassed"},
  /**
   * `expire_dispute_window` called while an accepted arbitration holds an
   * active arbiter bond — the arbitration must conclude via
   * `arbiter_rule_split`, party settlement (`resolve_dispute` /
   * `resolve_dispute_split`), or `forfeit_arbiter_bond` first (#446).
   */
  59: {message:"ArbitrationActive"}
}


/**
 * One state-changing call that the current commitment permits.
 */
export interface Action {
  /**
 * Which party (or parties) must authorize the call.
 */
auth: AuthParty;
  /**
 * The timestamp boundary that gates this action, if any.
 */
deadline: ActionDeadline;
  /**
 * The public entry-point to invoke, as a Soroban `Symbol` (e.g.
 * `"claim_advance_1"`).
 */
function: string;
}

/**
 * The lifecycle state of a commitment. Advances monotonically through the
 * main sequence; `Disputed` is a re-entrant pause; `Settled`, `Cancelled`,
 * `Defaulted`, and `Forfeited` are terminal states from which no further
 * state-changing call will succeed.
 */
export type Status = {tag: "Draft", values: void} | {tag: "Locked", values: void} | {tag: "Advance1Released", values: void} | {tag: "CheckpointPassed", values: void} | {tag: "Advance2Released", values: void} | {tag: "ReadyForDelivery", values: void} | {tag: "Delivered", values: void} | {tag: "Settled", values: void} | {tag: "Cancelled", values: void} | {tag: "Defaulted", values: void} | {tag: "Forfeited", values: void} | {tag: "Disputed", values: void} | {tag: "SettledBySplit", values: void};


/**
 * Whose authorization a callable action needs, as advertised by
 * [`Self::available_actions`].
 */
export type AuthParty = {tag: "Anyone", values: void} | {tag: "Buyer", values: void} | {tag: "Cooperative", values: void} | {tag: "WarehouseOperator", values: void} | {tag: "BuyerAndCooperative", values: void} | {tag: "AllParties", values: void} | {tag: "AnyNamedParty", values: void} | {tag: "BuyerCooperativeAndNewBuyer", values: void} | {tag: "BuyerCooperativeAndNewOperator", values: void} | {tag: "BuyerOrCooperative", values: void} | {tag: "Arbiter", values: void};


/**
 * On-chain state for a single escrow commitment instance.
 * 
 * **Footprint Audit & Storage Necessity Finding**:
 * A comprehensive review of every field in this struct confirmed that all 33
 * fields are genuinely necessary in on-chain instance storage and cannot be
 * moved off-chain or derived from events:
 * 1. **Auth & Token Routing** (`buyer`, `cooperative`, `warehouse_operator`, `token`):
 * Enforces `require_auth()` and routes token transfers across every lifecycle call.
 * 2. **Financial Terms & Schedules** (`total_amount`, `advance1_bps`, `advance2_bps`,
 * `claim_window_secs`, `remainder_window_secs`, `delivery_deadline`, `contracted_quantity`,
 * `grade_price_bps`):
 * Smart contracts cannot query historical event logs; every guard, deadline check,
 * and settlement payout equation requires these baseline terms on-chain.
 * 3. **State & Lifecycle Flags** (`status`, `created_at`, `advance1_deadline`,
 * `advance1_claimed`, `advance1_expired`, `advance2_deadline`, `advance2_claimed`,
 * `advance2_expired`, `remainder_deadline`, `remainder_funde
 */
export interface Commitment {
  /**
 * Basis points (of `total_amount`) released at lock-in. 0-10_000.
 */
advance1_bps: u32;
  /**
 * `true` once `claim_advance_1` has transferred tranche 1 to the
 * cooperative. Prevents double-claim; contributes to `settle`'s
 * `claimed_by_coop` calculation.
 */
advance1_claimed: boolean;
  /**
 * 0 = not yet opened. Once `release_advance_1` runs, this is set to
 * the ledger timestamp after which the cooperative can no longer
 * claim and the buyer becomes eligible to reclaim.
 */
advance1_deadline: u64;
  /**
 * `true` once `reclaim_advance_1` has returned tranche 1 to the buyer.
 * Prevents double-reclaim. `advance1_claimed || advance1_expired` is
 * the "resolved" predicate `settle` requires before running.
 */
advance1_expired: boolean;
  /**
 * Basis points released at the mid-season checkpoint. 0-10_000.
 * `advance1_bps + advance2_bps` must not exceed 10_000 — enforced at
 * `initialize`. Together these two define the *deposit* — the
 * portion `lock` actually escrows; see module docs.
 */
advance2_bps: u32;
  /**
 * `true` once `claim_advance_2` has transferred tranche 2 to the
 * cooperative. Same semantics as `advance1_claimed`.
 */
advance2_claimed: boolean;
  /**
 * 0 = not yet opened. Set by `release_advance_2` to
 * `ledger.timestamp() + claim_window_secs`. Same sentinel and
 * boundary convention as `advance1_deadline`.
 */
advance2_deadline: u64;
  /**
 * `true` once `reclaim_advance_2` has returned tranche 2 to the buyer.
 * Same semantics as `advance1_expired`.
 */
advance2_expired: boolean;
  /**
 * Account that funded the deposit and receives settlement shortfall
 * refunds. Set at `initialize`, rewritten only by `reassign_buyer`.
 */
buyer: string;
  /**
 * How long the cooperative has to claim an advance once it opens,
 * in seconds. Same window for both tranches — PRD doesn't call for
 * different windows per tranche, so one shared value is the simpler
 * choice until a reason to split them shows up.
 * 
 * Boundary convention (#111, pinned by `tests/deadline_boundary.rs`):
 * the deadline is `release time + claim_window_secs`, and *claiming* is
 * allowed up to **and including** that instant (`timestamp > deadline`
 * is the rejection guard) while *reclaiming* is allowed only **strictly
 * after** it (`timestamp <= deadline` is the rejection guard). The two
 * guards are exact complements, so every ledger timestamp belongs to
 * exactly one party. Consequence worth knowing: the cooperative's
 * effective window spans `claim_window_secs + 1` distinct timestamps
 * (the opening one and the deadline one), not `claim_window_secs`.
 */
claim_window_secs: u64;
  /**
 * The quantity (caller-defined unit, e.g. kg) the buyer is
 * contracting for. Set at `initialize`, never changes. The
 * denominator for `confirm_delivery`'s proportional shortfall
 * adjustment (PRD §7).
 */
contracted_quantity: u32;
  /**
 * Agricultural cooperative — receives advance payouts and the final
 * settlement amount at `settle`. Set at `initialize`.
 */
cooperative: string;
  /**
 * Ledger timestamp when `initialize` ran. Base for `delivery_deadline`.
 * 0 is never a real value — the network's ledger timestamp is always
 * positive.
 */
created_at: u64;
  /**
 * Set by `confirm_delivery`. 0 until then (also a legitimate real
 * value — total crop failure — but nothing reads this field before
 * `Status::Delivered`, so no separate sentinel is needed).
 */
delivered_quantity: u32;
  /**
 * Absolute deadline (`created_at + delivery_window_secs`), computed
 * once at `initialize` — unlike the tranche/remainder deadlines,
 * this one doesn't depend on some other call happening first, so
 * there's no "0 = unset" state for it.
 * 
 * **The delivery window starts at `initialize`, not at `lock`**: it is
 * the cooperative's time to reach `Delivered`, anchored to the moment
 * the deal was created (`created_at`), and it is therefore already
 * ticking while the commitment sits in `Draft`. That is deliberate —
 * the window is the buyer's protection against a cooperative that
 * never delivers, and re-anchoring it at `lock` would let a buyer
 * extend it by simply locking late. The complementary guard is on the
 * other side of that trade-off (#277): `lock` refuses once
 * `now > delivery_deadline` with
 * [`Error::LockAfterDeliveryDeadline`], so a buyer can never lock into
 * a window that has already closed and immediately forfeit the
 * cooperative's position via `reclaim_on_nondelivery`.
 */
delivery_deadline: u64;
  /**
 * Number of lapsed dispute windows accumulated so far. `flag_dispute`
 * refuses once this reaches `MAX_DISPUTE_FLAGS`. Only
 * `expire_dispute_window` lapsals increment it; `resolve_dispute`
 * (unanimous consent) does not — good-faith resolution should not
 * shorten the window for future disputes.
 */
dispute_count: u32;
  /**
 * 0 whenever `status` isn't `Disputed`. Reuses `remainder_window_secs`
 * as the window length, same reasoning as `fx_shortfall_deadline`
 * above — see `flag_dispute`'s doc comment for why a dispute freeze
 * needs a bound at all.
 */
dispute_deadline: u64;
  /**
 * Set by `flag_dispute`, the status to restore on `resolve_dispute`
 * or `expire_dispute_window`. `Status::Draft` whenever `status`
 * isn't `Disputed` — a safe "unset" sentinel, not a real possible
 * value, since `flag_dispute` never accepts `Draft` as a status to
 * dispute *from*. (Not `Option<Status>`: the `contracttype` macro's
 * generated `ScVal` conversion doesn't satisfy the blanket `Option`
 * impl for a unit-variant-only enum like `Status`, unlike a struct
 * such as `OracleConfig` — confirmed by trying it first.)
 */
dispute_pre_status: Status;
  /**
 * `oracle_config.denominated_amount`, adjusted by `settlement_bps`
 * and converted to the settlement token at the fresh rate
 * `resolve_fx_shortfall` read. 0 until resolved (also what it'd be
 * for a total write-off, which is why `fx_resolved` is the actual
 * "has this run" signal, not this field being nonzero).
 */
fx_adjusted_total: i128;
  /**
 * Set by `refresh_fx_quote_status` (#1): the most recent oracle-freshness
 * probe found a quote older than `oracle_config.max_age_secs`, i.e.
 * `resolve_fx_shortfall` is currently blocked on Reflector publishing a
 * fresh one. Cleared by the next probe that finds a fresh quote (and by
 * a successful `resolve_fx_shortfall`, so it can never linger once the
 * one-time resolution has run). **Informational only** — no guard reads
 * it; see `refresh_fx_quote_status`'s doc comment for why this is a
 * flag alongside `fx_resolved` rather than a distinct `Status`.
 */
fx_quote_stale: boolean;
  /**
 * The price and timestamp of the Reflector quote recorded at
 * `confirm_delivery` — if an oracle is configured, `resolve_fx_shortfall`
 * uses this recorded snapshot instead of reading a live quote, fixing
 * the rate at the moment the delivery was attested (PRD §4.2 option (b)
 * first-caller fix). Set only when `confirm_delivery` runs with an
 * oracle configured; zero-valued when no oracle was in effect.
 */
fx_recorded_price: i128;
  fx_recorded_timestamp: u64;
  /**
 * Set by `resolve_fx_shortfall`, only meaningful when `oracle_config`
 * is `Some`. `settle` uses this instead of re-deriving from
 * `total_amount` whenever an oracle is configured — see
 * `resolve_fx_shortfall`'s doc comment.
 */
fx_resolved: boolean;
  /**
 * How much more the buyer owes beyond what's already escrowed, per
 * `resolve_fx_shortfall`'s comparison. 0 means no top-up needed —
 * `settle` can run without waiting on `fund_fx_shortfall` at all.
 */
fx_shortfall_amount: i128;
  /**
 * 0 if `fx_shortfall_amount` is 0 (no deadline needed). Reuses
 * `remainder_window_secs` as the window length rather than adding
 * yet another `initialize` parameter for a second deadline serving
 * the same "give the buyer a fair chance to act" purpose.
 */
fx_shortfall_deadline: u64;
  /**
 * `true` once `fund_fx_shortfall` has paid the computed top-up, or
 * set immediately by `resolve_fx_shortfall` when no shortfall exists
 * (`fx_shortfall_amount == 0`). The sentinel that `settle` checks when
 * an oracle is configured — it refuses with `FxShortfallUnfunded`
 * while this is `false` and `fx_shortfall_amount > 0`.
 */
fx_shortfall_funded: boolean;
  /**
 * Set by `confirm_delivery` — which `grade_price_bps` entry the
 * warehouse operator attested.
 */
grade_index: u32;
  /**
 * Pre-agreed grade -> price-multiplier table, in basis points of
 * `total_amount`'s implied unit price (10_000 = full price), set at
 * `initialize` and never changed — "pre-agreed," per the PRD, means
 * agreed before delivery, not decided at settlement time. Ordered by
 * the caller; `confirm_delivery`'s `grade_index` selects an entry.
 * Each entry must be <= 10_000 (a grade can't be worth more than the
 * full agreed unit price) and there must be at least one entry.
 */
grade_price_bps: Array<u32>;
  /**
 * Set by `ready_for_delivery` when the remainder is non-zero and by
 * `fund_remainder` once the buyer's second deposit lands. **Also set by
 * `ready_for_delivery` itself when the remainder is zero** (#275): a
 * deposit covering all of `total_amount` (advance bps summing to 10 000)
 * leaves nothing to fund, so the window opens already satisfied and the
 * buyer can't be defaulted for skipping a call that moves no tokens.
 */
remainder_deadline: u64;
  /**
 * `true` once `fund_remainder` has transferred the second-phase payment
 * into escrow. Guards `confirm_delivery` (delivery cannot be confirmed
 * before the buyer has funded) and `expire_remainder_window` (cannot
 * default while already funded).
 */
remainder_funded: boolean;
  /**
 * How long the buyer has to fund the remainder once
 * `ready_for_delivery` opens the window. Independent of
 * `claim_window_secs` — this is a payment deadline, not a claim one.
 */
remainder_window_secs: u64;
  /**
 * Set by `confirm_delivery`: the combined quantity x grade
 * multiplier, in basis points of `total_amount`, that `settle` pays
 * out against. `min(delivered_quantity, contracted_quantity) /
 * contracted_quantity * grade_price_bps[grade_index]` — capped at
 * 10_000 by construction (over-delivery isn't paid extra in v1; see
 * `confirm_delivery`'s doc comment).
 */
settlement_bps: u32;
  /**
 * Current lifecycle state. Updated exclusively through `set_status`,
 * which also emits a `StatusChanged` event.
 */
status: Status;
  /**
 * SAC or native-XLM token contract used for all in-escrow transfers.
 * Set at `initialize`.
 */
token: string;
  /**
 * Full face value of the deal in the settlement token's smallest unit
 * (e.g. stroops for XLM). The deposit `lock` escrows is
 * `(advance1_bps + advance2_bps) * total_amount / 10_000`; the
 * remainder is funded later via `fund_remainder`. Set at `initialize`.
 */
total_amount: i128;
  /**
 * Attests crop progress via `mark_checkpoint` and `confirm_delivery`.
 * Set at `initialize`.
 */
warehouse_operator: string;
}


/**
 * A live rate read from the configured Reflector oracle, returned by
 * `oracle_rate`. Mirrors Reflector's own `PriceData` shape (see
 * `reflector.rs`) rather than reusing that type directly, since this is
 * this contract's own public interface, not a re-export of Reflector's.
 */
export interface OracleRate {
  /**
 * `price / 10^decimals` is the actual rate, where `decimals` comes
 * from the oracle contract's own `decimals()` (14, for Reflector's
 * fiat exchange rate oracle as of this writing) — not duplicated
 * into `OracleConfig`, since it's a property of the oracle, not of
 * this commitment, and callers can read it directly off the oracle
 * contract if they need it.
 */
price: i128;
  /**
 * The ledger timestamp the oracle recorded this quote at — already
 * checked against `max_age_secs` by the time this is returned, but
 * surfaced anyway so a caller can display "as of" freshness.
 */
timestamp: u64;
}



/**
 * One advance tranche's claim state. `deadline == 0` means not opened yet.
 */
export interface TrancheView {
  claimed: boolean;
  deadline: u64;
  expired: boolean;
}


/**
 * PRD §4.2 option (b)'s FX-resolution state. All fields are zero/false for a
 * commitment initialized without an `oracle_config`; `configured` tells the
 * two apart without a second storage read.
 */
export interface CommitmentFx {
  adjusted_total: i128;
  configured: boolean;
  quote_stale: boolean;
  resolved: boolean;
  shortfall_amount: i128;
  shortfall_deadline: u64;
  shortfall_funded: boolean;
}


/**
 * Which Reflector oracle instance and asset `oracle_rate` and
 * `resolve_fx_shortfall` read from, how old a quote they'll accept, and
 * what the deal is actually worth in that currency. Exactly one asset
 * field selects the feed. A legacy map with only `price_asset` still
 * decodes as a symbol quote on Protocol 30.
 */
export interface OracleConfig {
  /**
 * The deal's true value in the selected asset, in the same "smallest
 * unit, 7 decimal places" convention `total_amount` already uses
 * for the settlement token (so e.g. 1 NGN == 10_000_000 units here,
 * matching how 1 XLM == 10_000_000 stroops) — **not** the same
 * number as `total_amount`, which is `denominated_amount`'s value
 * *at whatever rate happened to hold when the deal was funded*.
 * `resolve_fx_shortfall` reprices this at a fresh rate; the gap
 * between that and what's actually escrowed is PRD §4.2's FX risk,
 * make concrete. This field always uses the 7-decimal convention;
 * `resolve_fx_shortfall` converts the result to the settlement token's
 * own `decimals()` (which is not necessarily 7 — see #258) before
 * comparing it with the escrowed balance. See that function's doc
 * comment for the worked example.
 * 
 * **Not** the oracle's `decimals()` — that is a property of the
 * oracle, read live at settlement and assumed immutable (see
 * `docs/reflector-decimals-assumption.md`, issue #63); this field is
 * the deal's value in the s
 */
denominated_amount: i128;
  /**
 * Maximum age, in seconds, a quote may have and still be accepted —
 * PRD §16.3's oracle staleness bound. Must be > 0.
 */
max_age_secs: u64;
  /**
 * The Reflector oracle contract to call — e.g. the testnet
 * "Fiat exchange rates" instance, `CCSSOHTBL3LEWUCBBEB5NJFC2OKFRC74OWEIJIZLRJBGAAU4VMU5NV4W`
 * (see `reflector.rs`).
 */
oracle_contract: string;
  /**
 * Fiat/CEX feed, e.g. `Other(EUR)`. Leave unset for a DEX quote.
 */
price_asset: Option<string>;
  /**
 * DEX feed, quoted as `Stellar(token_contract)`.
 */
stellar_asset: Option<string>;
}



/**
 * Pre-agreed arbitration parameters set once in `Draft` by buyer and
 * cooperative consent (#446).
 */
export interface ArbiterConfig {
  /**
 * Designated arbiter address authorized to accept and rule on a dispute.
 */
arbiter: string;
  /**
 * No-show bond posted by the arbiter upon calling `accept_arbitration`.
 * Must be in `0..=MAX_TOTAL_AMOUNT`.
 */
bond_amount: i128;
  /**
 * Buyer's share of `fee_amount`, in basis points (`0..=10_000`).
 * Buyer pays `fee_amount * buyer_fee_bps / 10_000`; cooperative pays
 * `fee_amount - buyer_fee` so both shares sum to `fee_amount` exactly.
 */
buyer_fee_bps: u32;
  /**
 * Total arbitration fee in the settlement token's smallest unit.
 * Must be in `0..=MAX_TOTAL_AMOUNT`.
 */
fee_amount: i128;
  /**
 * Duration (in seconds) after acceptance within which the arbiter must
 * issue a ruling before `forfeit_arbiter_bond` becomes callable. Must be > 0.
 */
ruling_window_secs: u64;
}



/**
 * The timestamp, if any, that bounds a callable action. The variant says
 * which side of the boundary the action lives on, so a client can tell
 * "claim closes at T" from "expiry opens just after T" without knowing
 * each function's guard by heart.
 */
export type ActionDeadline = {tag: "None", values: void} | {tag: "Inclusive", values: readonly [u64]} | {tag: "Exclusive", values: readonly [u64]};


/**
 * A stable, versioned read model for a commitment (#256).
 * 
 * [`Commitment`] is the storage struct: every field exists because some guard
 * or payout needs it on chain, and its shape is free to change for storage
 * reasons. Off-chain clients read this view instead, so a storage-layout
 * change does not rewrite their ABI.
 * 
 * **Stability promise.** Fields are only added, or their meaning changed, in
 * a release that increments [`COMMITMENT_VIEW_SCHEMA_VERSION`]; readers
 * should refuse a `schema_version` newer than they understand and may assume
 * that a `schema_version` they do understand keeps the same field meanings.
 * The storage struct can change without a version bump — only this view's
 * shape is contractual.
 * 
 * The grouping is semantic, not storage order: `parties` (who), `terms`
 * (agreed before funding), `tranches` (advance claim state), `funding`
 * (two-phase payment), `delivery` (the operator's attestation), `fx` (oracle
 * conversion), and `dispute` (the bounded freeze). `status` and `created_at`
 * stay top-level because they des
 */
export interface CommitmentView {
  created_at: u64;
  delivery: CommitmentDelivery;
  dispute: CommitmentDispute;
  funding: CommitmentFunding;
  fx: CommitmentFx;
  parties: CommitmentParties;
  schema_version: u32;
  status: Status;
  terms: CommitmentTerms;
  tranches: CommitmentTranches;
}

/**
 * How a dispute ended (#208, #443, #446).
 */
export type DisputeOutcome = {tag: "Resolved", values: void} | {tag: "Expired", values: void} | {tag: "Split", values: void} | {tag: "Arbitrated", values: void};




/**
 * The deal's agreed terms and windows, fixed at `initialize`.
 * 
 * **The one definition of "the terms" (#270).** `initialize` takes this
 * struct instead of a run of eight positional arguments, and
 * `get_commitment_view` returns the same struct as `terms` — so the
 * generated bindings, the read model, and `docs/0002-interface-spec.md`
 * all name the same fields. That is the whole point: `advance1_bps` and
 * `advance2_bps` are adjacent `u32`s, and `claim_window_secs`,
 * `remainder_window_secs` and `delivery_window_secs` are adjacent `u64`s,
 * so a positional swap type-checked and silently produced a different
 * deal. A named field cannot be swapped silently, and generated clients
 * carry the names through.
 * 
 * `delivery_window_secs` is the *window length*, not the absolute
 * deadline: `initialize` computes `delivery_deadline = created_at +
 * delivery_window_secs` once and stores that absolute value in
 * [`Commitment`]. The view reconstructs the window as
 * `delivery_deadline - created_at`, which is exactly the value passed
 * here, so the read 
 */
export interface CommitmentTerms {
  /**
 * Basis points of `total_amount` released at lock-in. 0-10_000, and
 * `advance1_bps + advance2_bps <= 10_000`.
 */
advance1_bps: u32;
  /**
 * Basis points released at the mid-season checkpoint. Together with
 * `advance1_bps` this defines the deposit `lock` escrows.
 */
advance2_bps: u32;
  /**
 * How long the cooperative has to claim an advance once it opens.
 */
claim_window_secs: u64;
  /**
 * The quantity the buyer is contracting for, in caller-defined units.
 */
contracted_quantity: u32;
  /**
 * How long after `created_at` the cooperative has to reach
 * `Delivered`. Must be > 0.
 */
delivery_window_secs: u64;
  /**
 * Pre-agreed grade -> price multiplier table, in basis points
 * (10_000 = full price). Non-empty, at most `MAX_GRADE_ENTRIES`
 * entries, every entry <= 10_000.
 */
grade_price_bps: Array<u32>;
  /**
 * How long the buyer has to fund the remainder once
 * `ready_for_delivery` opens the window.
 */
remainder_window_secs: u64;
  total_amount: i128;
}


/**
 * One on-chain anchored dispute evidence digest (#445).
 * 
 * Only the 32-byte digest (e.g. SHA-256 of an off-chain evidence bundle) is
 * stored on chain; raw documents stay off-chain so PII remains erasable per
 * NDPA without touching immutable ledger history.
 */
export interface DisputeEvidence {
  /**
 * Fixed 32-byte digest anchoring the off-chain evidence artifact.
 */
evidence_hash: Buffer;
  /**
 * Ledger timestamp when the digest was anchored.
 */
submitted_at: u64;
  /**
 * Named party (`buyer`, `cooperative`, or `warehouse_operator`) that
 * anchored this digest.
 */
submitter: string;
}





/**
 * One farmer member's recorded share of a commitment, captured by
 * `set_allocation`. `member_hash` is a per-member salted hash — never a
 * bare phone number or other PII — computed off-chain (API) as
 * `HMAC-SHA256(salt, phone_number)` with a fresh random salt per
 * member. The salt and the phone-number mapping live only in the API's
 * Postgres, which is what makes this genuinely erasable per NDPA s.34:
 * delete the off-chain row and this hash becomes permanently
 * unlinkable to a real person, since the salt is gone and brute-
 * forcing a random salt is infeasible regardless of how small the
 * phone-number keyspace is.
 */
export interface AllocationMember {
  /**
 * Off-chain farmer identity, stored as `HMAC-SHA256(salt,
 * phone_number)` — never bare PII. The random salt and plaintext map
 * live only in the API's Postgres; deleting that row makes this hash
 * permanently unlinkable to a real person (NDPA s.34 erasability).
 */
member_hash: Buffer;
  /**
 * Basis points of the commitment's total payout this member is
 * entitled to, off-chain. Record-only in v1 — see `set_allocation`'s
 * doc comment for why `settle` doesn't pro-rate against this.
 */
share_bps: u32;
}

/**
 * Lifecycle phase of an arbitration case inside `Status::Disputed` (#446).
 */
export type ArbitrationPhase = {tag: "None", values: void} | {tag: "Funding", values: void} | {tag: "FeeFunded", values: void} | {tag: "Accepted", values: void};


/**
 * Active arbitration accounting for the current dispute (#446).
 * 
 * Tracks every arbitration stroop separately from the underlying deal escrow
 * so arbitration fees and the arbiter's bond can never leak into escrow
 * sweeps or split calculations.
 */
export interface ArbitrationState {
  /**
 * Exact no-show bond currently escrowed by the arbiter.
 */
bond_held: i128;
  /**
 * `true` once the buyer's share of `fee_amount` has been satisfied.
 */
buyer_fee_funded: boolean;
  /**
 * Exact token amount funded by the buyer toward the arbiter fee.
 */
buyer_fee_paid: i128;
  /**
 * `true` once the cooperative's share of `fee_amount` has been satisfied.
 */
cooperative_fee_funded: boolean;
  /**
 * Exact token amount funded by the cooperative toward the arbiter fee.
 */
cooperative_fee_paid: i128;
  /**
 * Current phase of arbitration.
 */
phase: ArbitrationPhase;
  /**
 * Ledger timestamp by which the arbiter must issue a ruling (0 unless
 * `phase == ArbitrationPhase::Accepted`).
 */
ruling_deadline: u64;
}




/**
 * Dispute freeze state; `pre_status` is `Draft` when not disputed.
 */
export interface CommitmentDispute {
  deadline: u64;
  pre_status: Status;
}


/**
 * Two-phase funding state: the deposit is escrowed by `lock`, the remainder
 * by `fund_remainder` once `ready_for_delivery` opens its window.
 */
export interface CommitmentFunding {
  remainder_deadline: u64;
  remainder_funded: boolean;
}


/**
 * The three named parties plus the settlement token.
 */
export interface CommitmentParties {
  buyer: string;
  cooperative: string;
  token: string;
  warehouse_operator: string;
}





/**
 * The warehouse operator's delivery attestation, consumed by `settle`.
 */
export interface CommitmentDelivery {
  delivered_quantity: u32;
  grade_index: u32;
  settlement_bps: u32;
}


export interface CommitmentTranches {
  advance1: TrancheView;
  advance2: TrancheView;
}






export interface Client {
  /**
   * Construct and simulate a lock transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Draft -> Locked. Pulls the buyer's **deposit** into the contract —
   * `advance1_bps + advance2_bps` of `total_amount`, not the full
   * amount. See module docs for why this changed from earlier versions
   * of this contract, which escrowed everything here.
   * 
   * Requires buyer auth.
   * 
   * **Refused once `delivery_deadline` has strictly passed (#277)**: the
   * delivery window counts from `initialize`, not from this call (see
   * `Commitment::delivery_deadline` for why), so locking after it would
   * buy the buyer a same-second `reclaim_on_nondelivery` and a free
   * `Forfeited` against a cooperative that never had time to deliver.
   * The deadline second itself is still in time — `now > delivery_deadline`
   * is the only rejection (`RemainderWindowPassed`/`ClaimWindowPassed`
   * use the same inclusive cut-off), so
   * `lock_exactly_at_the_delivery_deadline_still_succeeds` pins the
   * boundary from both sides. Rejecting here is the guard half of the
   * fix; the alternative considered and not taken was re-anchoring
   * `delivery_deadline` to `max(delivery_deadline, loc
   */
  lock: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a cancel transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Mutual cancellation — PRD §7: "Defined unwind: advance settled per
   * agreed schedule, remaining escrow returned, no penalty, logged."
   * Allowed from any pre-delivery state (`Draft` through
   * `ReadyForDelivery`). Not from `Delivered` onward — at that point
   * `settle` is the correct path, an unwind doesn't apply anymore.
   * 
   * Requires **both** the buyer's and the cooperative's auth in the same
   * call, since this is mutual, not unilateral — unlike `reclaim_*`,
   * which is the buyer's unilateral right once a claim window lapses on
   * its own.
   * 
   * "Advance settled per agreed schedule, no penalty": whatever's
   * already been claimed stays with the cooperative — this doesn't claw
   * anything back. "Remaining escrow returned": whatever's still in the
   * contract (zero, if nothing was ever locked) goes back to the buyer,
   * via the same balance-based transfer `settle` uses, so it's correct
   * regardless of claim/reclaim history or how much of the deposit vs.
   * remainder had been funded. "Logged": the state transition and the
   * transfer both land on t
   */
  cancel: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a settle transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Delivered -> Settled. Splits the contract's remaining token balance
   * (the funded remainder — advances already left the contract via
   * `claim_tranche`/`reclaim_tranche` by this point) between the
   * cooperative and a shortfall refund to the buyer, per
   * `confirm_delivery`'s `settlement_bps`.
   * 
   * "Advance not clawed back" (PRD §7, partial delivery): whatever the
   * cooperative already claimed via `claim_advance_1`/`claim_advance_2`
   * stays theirs regardless of the final `settlement_bps` — this only
   * adjusts the *remainder* payment. `adjusted_total = total_amount *
   * settlement_bps / 10_000` is the full contract value the delivery
   * actually earned; subtracting what the cooperative already claimed
   * gives what's still owed to them from the remainder (floored at
   * zero, since claimed advances are never clawed back even if a severe
   * shortfall means they technically over-earned already). Whatever of
   * the remainder balance isn't owed goes back to the buyer as a
   * shortfall refund.
   * 
   * **Requires both advance tranches already resolved** (each 
   */
  settle: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, callable by anyone.
   */
  get_status: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Status>>>

  /**
   * Construct and simulate a initialize transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Creates the commitment in `Draft`. No funds move yet.
   * 
   * Requires the buyer's auth because they're the one committing to a
   * future deposit — the cooperative and warehouse operator don't need
   * to co-sign contract creation itself, only the state transitions
   * that matter to them (`mark_checkpoint`, `confirm_delivery`).
   * 
   * The three party addresses are *not* required to be distinct, on
   * purpose. Role separation is enforced where it matters — at each
   * state transition, by that role's own `require_auth()` — rather than
   * by a distinctness check here. Collapsing buyer, cooperative and
   * warehouse onto one principal is a legitimate deployment choice (a
   * cooperative that also runs the warehouse, or a minimal single-signer
   * validation deployment); `initialize` records the parties it is handed
   * and does not second-guess them. The consequence is accepted, not
   * hidden: with one principal in all three roles every multi-party
   * consent gate reduces to that single signer. See the tests
   * `initialize_allows_buyer_cooperative_and_warehouse_t
   */
  initialize: ({buyer, cooperative, warehouse_operator, token, terms, oracle_config}: {buyer: string, cooperative: string, warehouse_operator: string, token: string, terms: CommitmentTerms, oracle_config: Option<OracleConfig>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a oracle_rate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Reads the current rate for this commitment's configured oracle
   * asset, enforcing the staleness bound. A pure read against
   * Reflector's own stored history, not a state transition — callable
   * in any status, including after `Settled`.
   * 
   * No auth required — permissionless read.
   */
  oracle_rate: (options?: MethodOptions) => Promise<AssembledTransaction<Result<OracleRate>>>

  /**
   * Construct and simulate a add_evidence transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Anchors an additional 32-byte evidence digest on chain while the
   * commitment is in `Status::Disputed` (#445).
   * 
   * Only the 32-byte hash (e.g. SHA-256 of an off-chain evidence bundle) is
   * recorded on chain; raw documents stay off-chain so PII remains erasable
   * under NDPA. Total anchored digests across the commitment are capped at
   * `MAX_DISPUTE_EVIDENCE`.
   * 
   * **Auth**: any one named party (`caller.require_auth()`; `caller` must
   * equal `buyer`, `cooperative`, or `warehouse_operator`).
   * **Precondition**: commitment must be in `Disputed`, `caller` must be a
   * named party, and fewer than `MAX_DISPUTE_EVIDENCE` digests anchored.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::NotAParty`] — `caller` is not the buyer, cooperative, or warehouse operator.
   * - [`Error::EvidenceCapReached`] — `MAX_DISPUTE_EVIDENCE` digests have already been anchored.
   */
  add_evidence: ({caller, evidence_hash}: {caller: string, evidence_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a flag_dispute transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Dispute flagging (PRD's must-have "dispute flagging with defined
   * escalation"). Any **one** of the three named parties — `flagger`
   * must equal `buyer`, `cooperative`, or `warehouse_operator` — can
   * freeze the commitment by moving it to `Status::Disputed`, which
   * blocks every other state-changing call by construction: every one
   * of them matches a specific required status (or set of statuses)
   * and `Disputed` is never among them.
   * 
   * This contract still doesn't arbitrate *what* the dispute is about
   * — see the module doc's explanation of why that's a deliberate
   * non-goal, not an oversight. What this buys is the "flagging" half
   * only: a unilateral pause, so a contested situation doesn't let
   * some other deadline-triggered function (e.g. `settle`,
   * `expire_remainder_window`) run to a conclusion while it's being
   * sorted out off-chain. Reachable from any state with funds already
   * at stake or a claim outstanding (`Locked` through `Delivered`) —
   * not `Draft` (nothing escrowed yet to freeze) and not any terminal
   * status or `Disput
   */
  flag_dispute: ({flagger, reason_code, evidence_hash}: {flagger: string, reason_code: Option<u32>, evidence_hash: Option<Buffer>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a fund_remainder transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer escrows `total_amount - deposit` — the second half of
   * two-phase funding. Must happen within the window
   * `ready_for_delivery` opened, or it's a default (see
   * `expire_remainder_window`). Requires buyer auth — this is new
   * money the buyer specifically owes.
   * 
   * The window's end is **inclusive of `remainder_deadline` itself**:
   * `now > remainder_deadline` is the only rejection, so a payment
   * landing in the deadline second still counts.
   * `expire_remainder_window` needs strictly more than the deadline,
   * which is what keeps the boundary from being ambiguous — the two
   * calls are never both legal at the same timestamp.
   * 
   * **A zero remainder is already funded (#275)**: when
   * `advance1_bps + advance2_bps == 10_000`, `lock` has escrowed the
   * whole `total_amount`, `ready_for_delivery` marked the remainder
   * funded on the buyer's behalf, and this call refuses with
   * `RemainderAlreadyFunded` instead of transferring zero tokens. The
   * deal can go straight to `confirm_delivery` — no no-op call is
   * required, and none can be held agains
   */
  fund_remainder: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_allocation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The recorded allocation ledger, if `set_allocation` has run.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_allocation: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<AllocationMember>>>>

  /**
   * Construct and simulate a get_commitment transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, returns the full commitment state.
   * 
   * Kept for backward compatibility: existing clients read this storage
   * struct directly, and it remains the canonical on-chain record. New
   * clients should prefer [`Self::get_commitment_view`], whose shape is
   * versioned independently of the storage layout.
   */
  get_commitment: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Commitment>>>

  /**
   * Construct and simulate a reassign_buyer transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer-position assignability (PRD §4.8): transfers `buyer` to
   * `new_buyer`. Deliberately **not** a market — there's no order book,
   * no listing, no on-chain price discovery here, just a novation of
   * who holds the position. No funds move; this only ever rewrites who
   * `buyer` refers to for every future `reclaim_*`/`cancel`/
   * `fund_remainder` auth check.
   * 
   * Requires **three** signatures in the same call, not two: the
   * current buyer's (they're giving up the position), the
   * cooperative's (PRD's explicit "with cooperative consent"), and the
   * new buyer's. That third one isn't named in the PRD line this
   * implements, but leaving it out would let the current buyer and
   * cooperative saddle a third party with a position — including its
   * obligations — without that party ever agreeing to take it on. Two
   * consents where the PRD asked for two would be the smaller change;
   * three is the safer one, and safety wins here.
   * 
   * Reachable from the same states as `cancel` (`Draft` through
   * `ReadyForDelivery`) and for the same reason: past `Deliver
   */
  reassign_buyer: ({new_buyer}: {new_buyer: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_allocation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cooperative-authored record of member farmers' entitlement shares
   * — PRD's "member allocation ledger capture at lock-in." **Record-
   * only in v1**: `settle` still pays the cooperative wallet a lump
   * sum; this doesn't pro-rate an on-chain payout across members. That
   * matches PRD §4.9's own stated v1 default (Transparency Ladder
   * Rung 1 — "Payment settles to the cooperative wallet. Each
   * member's entitlement is on chain and readable; members receive an
   * SMS stating their share") — not an open question this contract
   * deferred, but the documented default. Pro-rated on-chain payout
   * (Rung 2+) would need real design work (N token transfers instead
   * of one, rounding-remainder handling) and isn't built.
   * 
   * One-time and immutable once set — no amend function exists.
   * `members` must be non-empty, may hold at most
   * `MAX_ALLOCATION_MEMBERS` entries, and the shares must sum to at
   * most 10_000 bps.
   * Deliberately **not** required before `lock`: a solo-farmer
   * commitment with no cooperative pooling shouldn't be forced through
   * a ledge
   */
  set_allocation: ({members}: {members: Array<AllocationMember>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a claim_advance_1 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cooperative claims tranche 1, if within the window. Requires
   * cooperative auth.
   * 
   * Boundary (#111): "within" is inclusive of the deadline instant —
   * `claim_tranche` rejects only when `timestamp > advance1_deadline`, so
   * `advance1_deadline` itself is still claimable, and it is the last
   * instant that is. Pinned by `tests/deadline_boundary.rs`.
   * 
   * **What it changes**: sets `Commitment::advance1_claimed = true`,
   * transfers `advance1_bps * total_amount / 10_000` from escrow to
   * the cooperative. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_1` has not been called; the
   * window has never opened (`advance1_deadline == 0`).
   * - `AlreadyClaimed` — tranche 1 has already been claimed.
   * - `AlreadyExpired` — tranche 1 has already been reclaimed by the buyer.
   * - `ClaimWindowPassed` — `now > advance1_deadline`; the window has closed.
   */
  claim_advance_1: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a claim_advance_2 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cooperative claims tranche 2, if within the window. Requires
   * cooperative auth — same mechanics as `claim_advance_1`, including its
   * inclusive `advance2_deadline` boundary (#111).
   * 
   * **What it changes**: sets `Commitment::advance2_claimed = true`,
   * transfers `advance2_bps * total_amount / 10_000` from escrow to the
   * cooperative. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_2` has not been called.
   * - `AlreadyClaimed` — tranche 2 has already been claimed.
   * - `AlreadyExpired` — tranche 2 has already been reclaimed by the buyer.
   * - `ClaimWindowPassed` — `now > advance2_deadline`; the window has closed.
   */
  claim_advance_2: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a mark_checkpoint transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Advance1Released -> CheckpointPassed. Requires the warehouse
   * operator's attestation — this is a judgment call, not a mechanical
   * state advance, so unlike opening an advance tranche it *is*
   * auth-gated. Independent of whether tranche 1 has actually been
   * claimed yet — crop progress doesn't wait on paperwork.
   * 
   * **Auth**: warehouse operator (`warehouse_operator.require_auth()`).
   * **Precondition**: commitment must be in `Advance1Released`.
   * **State changes**: transitions to `CheckpointPassed`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Advance1Released`.
   */
  mark_checkpoint: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a resolve_dispute transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Resolves a dispute by unanimous consent — **all three** named
   * parties' auth, not a majority or any single one, since resuming
   * is the mirror of `flag_dispute`'s unilateral freeze and shouldn't
   * itself be unilateral. Restores `status` to exactly whatever it
   * was the moment `flag_dispute` ran. If arbitration was initiated or
   * accepted before this early settlement, escrowed arbitration fees are
   * refunded to the parties who paid them and any posted arbiter bond is
   * returned to the arbiter (#446).
   * 
   * **Deadline-free on purpose**: unlike `expire_dispute_window`, this
   * carries no `dispute_deadline` check at all, so it stays callable in
   * the deadline second itself and after it. Unanimous consent is the
   * only gate — the timeout exists to break a deadlock, never to take
   * the decision away from three parties who have already agreed.
   * 
   * **Auth**: all three named parties (`buyer`, `cooperative`, `warehouse_operator`),
   * deduplicated — a single address holding multiple roles only signs once.
   * **Precondition**: commitment must be in `
   */
  resolve_dispute: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a confirm_delivery transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * ReadyForDelivery -> Delivered. Warehouse-operator-attested, same
   * reasoning as `mark_checkpoint`. Requires the remainder to already
   * be funded — delivery shouldn't be confirmable while the buyer
   * still owes money on the deal.
   * 
   * Applies the PRD §7 shortfall/grade adjustment schedule: `delivered_quantity`
   * is compared against `contracted_quantity` (proportional, capped at
   * 100% — over-delivery isn't paid extra in v1, matching "excess
   * otherwise released to cooperative" off-chain), `grade_index` selects
   * an entry from the pre-agreed `grade_price_bps` table, and the two
   * multiply together into `settlement_bps`, which `settle` pays out
   * against. The warehouse operator's attestation is authoritative here
   * — a grade or quantity dispute is the operator's own appeals
   * process, not a HarvestLock dispute (PRD's edge-case table).
   * 
   * **Storage access pattern**:
   * Reads the `Commitment` struct exactly once from instance storage upon
   * entry via `Self::load`. All validation checks, shortfall scaling, and
   * `settlement_bps` multiplier ca
   */
  confirm_delivery: ({delivered_quantity, grade_index}: {delivered_quantity: u32, grade_index: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a fund_arbiter_fee transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Funds `payer`'s agreed share of the arbiter fee while `Disputed` (#446).
   * 
   * Buyer's share is `floor(fee_amount * buyer_fee_bps / 10_000)` and
   * cooperative's share is `fee_amount - buyer_share`, so the two shares
   * sum to `fee_amount` with zero rounding dust. If one party's share is 0,
   * funding the non-zero share satisfies the full fee immediately; if both
   * shares are 0, either party calling this opens the case for arbiter
   * acceptance. Once both shares are funded, `phase` transitions to
   * `ArbitrationPhase::FeeFunded`.
   * 
   * **Auth**: `payer.require_auth()` (`payer` must be `buyer` or `cooperative`).
   * **Precondition**: commitment must be in `Disputed`, `ArbiterConfig` set,
   * `payer` is `buyer` or `cooperative`, and `payer`'s share is not already funded.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Error::NotAParty`] — `payer` is neither `buyer` nor `cooperative`.
   * - [`
   */
  fund_arbiter_fee: ({payer}: {payer: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a available_actions transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, callable by anyone.
   * 
   * Returns every *state-changing* call the current commitment permits,
   * each with the auth it needs and the timestamp that bounds it (if
   * any). This is the contract's answer to the hand-written "who can
   * call what, when" table in `docs/griefing-and-inaction.md` §1: a
   * client can render exactly the legal buttons instead of rebuilding
   * the state machine.
   * 
   * Every entry is produced by the same private predicate the real
   * guard calls (`can_lock`, `can_claim_tranche`, `can_settle`, ...), so
   * the view cannot drift from the checks that actually authorize the
   * call. A predicate is `Ok` only when every state-derived guard would
   * pass; argument-specific validation (a valid `grade_index`, a
   * non-empty allocation list, a `new_buyer` address, a `flagger` that
   * is one of the named parties) remains at the call site because it
   * isn't knowable from the commitment.
   * 
   * Two deliberate exclusions: `initialize` (there is no commitment to
   * derive actions from before it runs — the view return
   */
  available_actions: (options?: MethodOptions) => Promise<AssembledTransaction<Array<Action>>>

  /**
   * Construct and simulate a fund_fx_shortfall transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer pays in the shortfall `resolve_fx_shortfall` computed.
   * Buyer-gated, matching `fund_remainder`'s own reasoning: this is
   * new money the buyer specifically owes, not a mechanical step
   * anyone could trigger.
   * 
   * Deadline-**inclusive**, exactly like `fund_remainder`:
   * `now > fx_shortfall_deadline` is the only rejection, so the
   * deadline second itself is still the buyer's to pay in.
   */
  fund_fx_shortfall: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_oracle_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The configured oracle, if `initialize` set one.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_oracle_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<OracleConfig>>>>

  /**
   * Construct and simulate a reassign_operator transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Transfers the `warehouse_operator` position to `new_operator`. The
   * current operator relinquishes all future `confirm_delivery` rights;
   * `new_operator` acquires them. No funds move.
   * 
   * auth: current buyer + cooperative + incoming operator (three-party
   * consent, `BuyerCooperativeAndNewOperator`). Requiring all three
   * prevents: the current buyer + cooperative from silently saddling an
   * unwilling third party with the attestation obligation (#203), and the
   * current operator from jumping ship without the buyer's knowledge.
   * 
   * Reachable from `Draft` through `ReadyForDelivery` (the same window as
   * `reassign_buyer`): past `Delivered`, `warehouse_operator` gates no
   * remaining action, so a novation there would be a no-op.
   */
  reassign_operator: ({new_operator}: {new_operator: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reclaim_advance_1 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer reclaims tranche 1, if the window has passed unclaimed.
   * Requires buyer auth.
   * 
   * Boundary (#111): the exact complement of `claim_advance_1` —
   * `reclaim_tranche` rejects while `timestamp <= advance1_deadline`, so
   * the deadline instant belongs to the cooperative's claim and the buyer's
   * reclaim first becomes possible at `advance1_deadline + 1`. No timestamp
   * ever admits both, and none admits neither.
   * 
   * **What it changes**: sets `Commitment::advance1_expired = true`,
   * transfers `advance1_bps * total_amount / 10_000` from escrow back to
   * the buyer. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_1` has not been called.
   * - `AlreadyClaimed` — tranche 1 has already been claimed by the cooperative.
   * - `AlreadyExpired` — `reclaim_advance_1` has already been called.
   * - `ClaimWindowNotPassed` — `now <= advance1_deadline`; the cooperative's
   * claim window is still open.
   */
  reclaim_advance_1: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reclaim_advance_2 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer reclaims tranche 2, if the window has passed unclaimed.
   * Requires buyer auth — same mechanics as `reclaim_advance_1`, including
   * the exclusive `advance2_deadline` boundary (#111).
   * 
   * **What it changes**: sets `Commitment::advance2_expired = true`,
   * transfers `advance2_bps * total_amount / 10_000` from escrow back to
   * the buyer. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_2` has not been called.
   * - `AlreadyClaimed` — tranche 2 has already been claimed by the cooperative.
   * - `AlreadyExpired` — `reclaim_advance_2` has already been called.
   * - `ClaimWindowNotPassed` — `now <= advance2_deadline`; the cooperative's
   * claim window is still open.
   */
  reclaim_advance_2: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a release_advance_1 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Locked -> Advance1Released. Opens tranche 1's claim window — does
   * **not** move funds. The cooperative claims via `claim_advance_1`,
   * or the buyer reclaims via `reclaim_advance_1` after the window
   * passes unclaimed.
   * 
   * Deliberately not auth-gated: it starts a clock, it doesn't move
   * money or grant anyone anything they weren't already entitled to
   * under the agreed terms.
   * 
   * Security-reviewed on the record (#2): that reasoning holds under
   * adversarial timing — a third party can pick the instant the window
   * opens but gains nothing by it (no funds move, the deadline is
   * written exactly once so the clock can never be restarted or
   * extended, the lapse beneficiary stays the buyer, and the
   * cooperative always gets the full `claim_window_secs` from whenever
   * the window opened). The full reader audit and the pinned scenarios
   * live in `docs/permissionless-release-review.md` and
   * `contracts/escrow/tests/permissionless_release_review.rs`.
   * Auth-gating would add a timing veto the non-custodial design
   * deliberately gives nobody (PRD §4.5
   */
  release_advance_1: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a release_advance_2 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * CheckpointPassed -> Advance2Released. Same mechanics as
   * `release_advance_1`, for tranche 2. Permissionless like
   * `release_advance_1` — deliberately not auth-gated, it only starts
   * a clock. The #2 security review covers both calls together (they
   * share `open_tranche`); see `release_advance_1`'s doc comment and
   * `docs/permissionless-release-review.md`. Note that tranche 2's
   * clock additionally cannot be pulled early at all: reaching
   * `CheckpointPassed` requires the warehouse operator's auth-gated
   * `mark_checkpoint` first.
   * 
   * **What it changes**: advances status to `Advance2Released`, sets
   * `Commitment::advance2_deadline` to `now + claim_window_secs`. No
   * token transfers.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `InvalidState` — status is not `CheckpointPassed`.
   */
  release_advance_2: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a accept_arbitration transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configured arbiter accepts a fee-funded dispute and posts the no-show
   * bond, opening `ruling_deadline = now + ruling_window_secs` (#446).
   * 
   * Also extends `Commitment::dispute_deadline` to at least `ruling_deadline`
   * so the dispute freeze cannot expire before the arbiter's ruling window
   * closes.
   * 
   * **Auth**: configured arbiter (`config.arbiter.require_auth()`).
   * **Precondition**: commitment must be in `Disputed`, `ArbiterConfig` set,
   * and `phase == ArbitrationPhase::FeeFunded`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Error::ArbiterFeeNotFunded`] — full arbiter fee has not yet been funded.
   * - [`Error::ArbitrationAlreadyAccepted`] — arbiter has already accepted.
   */
  accept_arbitration: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a arbiter_rule_split transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configured arbiter issues a binding partial-split ruling within
   * `ruling_deadline`, receiving the escrowed fee plus their returned
   * no-show bond and dividing the remaining escrow balance between the
   * cooperative and buyer (#443, #446).
   * 
   * Deadline-**inclusive**: `now <= ruling_deadline` is accepted; strictly
   * after `ruling_deadline` returns `Error::RulingWindowPassed` (the exact
   * complement of `forfeit_arbiter_bond`).
   * 
   * **Auth**: configured arbiter (`config.arbiter.require_auth()`).
   * **Precondition**: commitment must be in `Disputed`, arbitration
   * accepted (`ArbitrationPhase::Accepted`), `now <= ruling_deadline`, and
   * `cooperative_bps <= 10_000`.
   * **State changes**: transitions to terminal `Status::SettledBySplit`;
   * clears dispute and arbitration state; pays arbiter (`fee + bond`) and
   * splits remaining escrow balance.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Er
   */
  arbiter_rule_split: ({cooperative_bps}: {cooperative_bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_arbiter_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the configured [`ArbiterConfig`], if `configure_arbitration` has run (#446).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_arbiter_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<ArbiterConfig>>>>

  /**
   * Construct and simulate a ready_for_delivery transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Advance2Released -> ReadyForDelivery. The cooperative signaling
   * "setting out for delivery" — opens the remainder-payment window
   * (`remainder_window_secs` from now). Auth-gated, unlike
   * `release_advance_*`: this one has real stakes for the buyer (it
   * starts the clock that can end in `Defaulted`), so it shouldn't be
   * triggerable by just anyone.
   * 
   * **A zero remainder is funded here, not by a token transfer (#275).**
   * `lock` escrows `advance1_bps + advance2_bps` of `total_amount` and
   * `fund_remainder` escrows the rest; when an advance split sums to
   * exactly 10 000 bps the deposit *is* `total_amount`, so there is no
   * remainder to send. Requiring `fund_remainder` anyway would let a
   * fully-prepaid buyer be marked `Defaulted` — and lose the whole
   * deposit to the cooperative — by not making a call that moves zero
   * tokens before `remainder_deadline`. So when the remainder is zero,
   * this call sets `remainder_funded` itself, which keeps
   * `expire_remainder_window`'s buyer-default (`RemainderAlreadyFunded`)
   * and `confirm_delivery`'s
   */
  ready_for_delivery: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_commitment_view transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — the versioned read model (#256).
   * 
   * Same state as `get_commitment`, reshaped into [`CommitmentView`] with
   * an explicit `schema_version` and semantic sub-structs, so a field added
   * to `Commitment` for storage reasons does not change the client-facing
   * ABI. `fx.configured` is read from the same instance-storage entry that
   * gates settlement's FX path, so a caller can distinguish "no oracle"
   * from "oracle resolved with zeros" without a second call.
   */
  get_commitment_view: (options?: MethodOptions) => Promise<AssembledTransaction<Result<CommitmentView>>>

  /**
   * Construct and simulate a forfeit_arbiter_bond transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Forfeits an absent arbiter's no-show bond once `ruling_deadline` has
   * strictly passed (`now > ruling_deadline`) (#446).
   * 
   * Refunds each party's paid arbitration fee in full and splits the
   * arbiter's bond 50/50 between the buyer and cooperative
   * (`cooperative_bond = bond_held / 2`, `buyer_bond = bond_held - cooperative_bond`,
   * so every bond stroop is strictly conserved). Clears arbitration state
   * while leaving the commitment in `Status::Disputed` so the parties can
   * settle via `resolve_dispute_split`, unanimously resume via
   * `resolve_dispute`, or let `expire_dispute_window` restore the
   * pre-dispute status.
   * 
   * **Auth**: none — permissionless.
   * **Precondition**: commitment must be in `Disputed`, arbitration
   * accepted (`ArbitrationPhase::Accepted`), and `now > ruling_deadline`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Error::ArbitrationNotAccepted`] — arbiter h
   */
  forfeit_arbiter_bond: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_dispute_evidence transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns all dispute evidence digests anchored on chain for this
   * commitment (#445). Returns an empty vector if none have been added yet.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_dispute_evidence: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<DisputeEvidence>>>>

  /**
   * Construct and simulate a resolve_fx_shortfall transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * PRD §4.2 option (b), the actual conversion step: reads a fresh
   * oracle rate, reprices `oracle_config.denominated_amount` (adjusted
   * by `settlement_bps`, same shortfall/grade math `settle` itself
   * uses) into the settlement token, and compares that against what's
   * actually escrowed. Whatever gap remains — the buyer's FX risk,
   * made concrete — becomes `fx_shortfall_amount` for `fund_fx_shortfall`
   * to collect.
   * 
   * Worked example, using this session's live-tested numbers: a deal
   * worth 1,000,000 NGN (`denominated_amount = 10_000_000_000_000` at
   * the 7-decimal convention), fully delivered at full grade
   * (`settlement_bps = 10_000`), Reflector quoting `price =
   * 66_700_000_000` at `decimals = 14` (≈1 NGN = 0.000667 USD, i.e.
   * ≈1,500 NGN/USD): `ngn_owed = 10_000_000_000_000` (unchanged, full
   * bps), `fx_adjusted_total = 10_000_000_000_000 * 66_700_000_000 /
   * 10^14 = 6_670_000_000` — 667 USDC, matching ₦1,000,000 at
   * ≈1,500 NGN/USD by hand. If `total_amount` had been funded
   * assuming a slightly better rate, escrow might hol
   */
  resolve_fx_shortfall: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a configure_arbitration transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configures optional on-chain arbitration parameters (`arbiter`, fee,
   * buyer/cooperative fee split, no-show bond, and ruling window) once in
   * `Status::Draft` before funds are locked (#446).
   * 
   * One-time and immutable once recorded. Commitments that do not call
   * this operate without an arbiter and pay zero arbitration storage cost.
   * 
   * **Auth**: buyer and cooperative (`require_once_each(&[&c.buyer, &c.cooperative])`).
   * **Precondition**: commitment must be in `Draft`, arbitration not yet
   * configured, and all `ArbiterConfig` bounds valid.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Draft`.
   * - [`Error::ArbiterAlreadyConfigured`] — arbitration was already configured.
   * - [`Error::InvalidArbiterConfig`] — invalid fee/bond amount, `buyer_fee_bps > 10_000`, `ruling_window_secs == 0`, or `arbiter` equals `buyer` or `cooperative`.
   */
  configure_arbitration: ({config}: {config: ArbiterConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_dispute_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The dispute-side escape hatch, same shape as
   * `expire_remainder_window`/`expire_fx_shortfall_window`:
   * permissionless, deadline-gated. If the three parties can't reach
   * the unanimous consent `resolve_dispute` requires before
   * `dispute_deadline`, this restores the pre-dispute status so the freeze
   * can't become permanent. If arbitration fees were partially or fully
   * funded without an arbiter accepting before expiry, those fees are
   * refunded to the parties who paid them (#446). While an arbiter has
   * accepted and holds an active bond (`ArbitrationPhase::Accepted`), this
   * call refuses with `Error::ArbitrationActive` until the arbiter rules,
   * the parties settle, or `forfeit_arbiter_bond` runs after
   * `ruling_deadline`.
   * 
   * Deadline-**exclusive**: `now > dispute_deadline` is required, so in
   * the deadline second itself this still refuses with
   * `DisputeWindowNotPassed` while `resolve_dispute` remains available.
   * 
   * **Auth**: none — permissionless.
   * **Precondition**: commitment must be in `Disputed`, no accepted
   * arbitration active, and `
   */
  expire_dispute_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_arbitration_state transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the current [`ArbitrationState`] for this commitment (#446).
   * Returns an inactive state (`ArbitrationPhase::None`, zeroed amounts)
   * when no arbitration is active.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_arbitration_state: (options?: MethodOptions) => Promise<AssembledTransaction<Result<ArbitrationState>>>

  /**
   * Construct and simulate a replace_oracle_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Replaces a broken oracle configuration with a new one, with two-party
   * consent (issue #215). Addresses F1 (unreachable oracle) by letting the
   * buyer and cooperative substitute a working `oracle_config` before
   * `fx_resolved` is set.
   * 
   * Only legal in `Status::Delivered` while `fx_resolved` is false.
   * The new config is validated the same way `initialize` does
   * (one asset, positive age and bounded denomination). Requires buyer
   * and cooperative to co-sign. Switching provider or asset discards the
   * previous delivery quote so it cannot be priced in the new units.
   */
  replace_oracle_config: ({new_config}: {new_config: OracleConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a resolve_dispute_split transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Terminates a disputed commitment by dividing the remaining escrow
   * balance between the cooperative and the buyer according to an agreed
   * basis-point split (`cooperative_bps` out of `10_000`) (#443).
   * 
   * Rounding rule: the cooperative receives
   * `floor(escrow_balance * cooperative_bps / 10_000)` and the buyer
   * receives `escrow_balance - cooperative_amount`, so every remaining
   * escrow stroop is strictly conserved and any 1-stroop floor remainder
   * goes to the buyer (matching `settle`). Already-claimed advances are
   * never clawed back.
   * 
   * If arbitration fees or an arbiter no-show bond were escrowed before
   * the parties agreed to this split (#446), the fees are refunded to the
   * parties who paid them and the bond is returned to the arbiter — those
   * arbitration funds are segregated from `escrow_balance` and are never
   * folded into the split.
   * 
   * **Auth**: buyer and cooperative (`require_once_each(&[&c.buyer, &c.cooperative])`).
   * **Precondition**: commitment must be in `Disputed` and `cooperative_bps <= 10_000`.
   * **State changes**: transit
   */
  resolve_dispute_split: ({cooperative_bps}: {cooperative_bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_delivery_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless fallback that forfeits the escrowed funds to the buyer
   * when the cooperative never called `reclaim_on_nondelivery` and the
   * buyer's key is lost or inaccessible. Callable by anyone after
   * `delivery_deadline + remainder_window_secs` (the grace period).
   * Without this hatch, a lost buyer key would lock funds forever.
   */
  expire_delivery_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reclaim_on_nondelivery transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The seller-non-delivery path: `delivery_deadline` has *strictly*
   * passed (`now > delivery_deadline`; the deadline second itself still
   * refuses with `DeliveryDeadlineNotPassed`) without `confirm_delivery`
   * ever having run. Returns whatever's currently escrowed to the buyer
   * and sets `Forfeited`.
   * 
   * Buyer-gated, not permissionless — unlike `expire_remainder_window`,
   * the beneficiary here is a specific party (the buyer) reclaiming
   * what's rightfully theirs, the same reasoning `reclaim_tranche` uses.
   * 
   * Not reachable from `Draft`: nothing's ever been escrowed at that
   * point, so there's nothing to reclaim and no real event has
   * occurred worth recording as a forfeiture. Since `lock` refuses once
   * `delivery_deadline` has passed (#277), there is also no way to reach
   * `Locked` with the delivery window already closed, so this sweep can
   * only ever fire against a window the cooperative actually had.
   */
  reclaim_on_nondelivery: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_remainder_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The buyer-default path: `remainder_deadline` has *strictly* passed
   * (`now > remainder_deadline`) with the remainder never funded — in
   * the deadline second itself this refuses with
   * `RemainderWindowNotPassed`, so the buyer's own funding window is
   * never cut short by a second. Sweeps whatever's currently escrowed
   * (the deposit, or whatever of it the cooperative hasn't already
   * claimed) to the cooperative and sets `Defaulted` — uncontested by
   * construction, so unlike `cancel`/`reassign_buyer` this needs no
   * consent from anyone.
   * 
   * Permissionless, deliberately: the outcome (sweep to cooperative)
   * doesn't depend on who calls it, only on whether the deadline has
   * passed, the same reasoning `reclaim_tranche` would use if it
   * weren't already scoped to benefit the buyer specifically. Anyone —
   * including an off-chain watcher — can trigger it once the fact of
   * the matter (deadline passed, unfunded) is true.
   * 
   * **Unreachable for a fully-prepaid commitment (#275)**: when the
   * advance bps sum to 10 000 there is no remainder, `ready_
   */
  expire_remainder_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a refresh_fx_quote_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Records whether settlement's FX resolution is currently blocked
   * on a stale oracle quote (#1) — the "waiting on a fresh quote"
   * signal, made readable instead of inferable only from a failed
   * `resolve_fx_shortfall` call.
   * 
   * Why this exists as its own call: Soroban rolls back every state
   * write an invocation makes when it returns `Err`, so
   * `resolve_fx_shortfall`'s `OracleStale` refusal cannot persist any
   * marker of its own — by the time a caller sees that error, nothing
   * was recorded. This probe is the write that refusal can't be: it
   * runs the same staleness check and records the answer in
   * `Commitment::fx_quote_stale`, which `get_commitment` surfaces to
   * the API/indexers/UI.
   * 
   * Sets the flag when the quote is stale; clears it when a fresh
   * quote is read — so the flag self-corrects the moment Reflector
   * publishes a fresh one, with no reverse transition to learn. A
   * missing quote (`OraclePriceUnavailable`) propagates as an error
   * instead of setting anything: "the oracle doesn't quote this asset
   * at all" is a permanent confi
   */
  refresh_fx_quote_status: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a extend_delivery_deadline transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Extends the delivery window by mutual consent while the commitment is
   * still pre-delivery and the original deadline has not passed. The
   * deadline is monotonic: a consent call can only add time, never revoke
   * time that was already promised to the cooperative.
   */
  extend_delivery_deadline: ({new_deadline}: {new_deadline: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_fx_shortfall_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The FX-shortfall buyer-default path: `fx_shortfall_deadline` has
   * *strictly* passed (`now > fx_shortfall_deadline`; the deadline
   * second itself still refuses with `FxShortfallWindowNotPassed`) with
   * the top-up never funded. Sweeps whatever's currently
   * escrowed to the cooperative and sets `Status::Defaulted` — the
   * *same* status `expire_remainder_window`'s buyer-default already
   * uses, by explicit product decision (see module doc), which means
   * the API's existing reputation consequence (immediate permanent
   * bar) applies here with no changes needed there at all.
   * 
   * Permissionless, same reasoning as `expire_remainder_window`: the
   * outcome doesn't depend on who calls it, only on whether the
   * deadline has passed.
   */
  expire_fx_shortfall_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

}
export class Client extends ContractClient {
  static async deploy<T = Client>(
    /** Options for initializing a Client as well as for calling a method, with extras specific to deploying. */
    options: MethodOptions &
      Omit<ContractClientOptions, "contractId"> & {
        /** The hash of the Wasm blob, which must already be installed on-chain. */
        wasmHash: Buffer | string;
        /** Salt used to generate the contract's ID. Passed through to {@link Operation.createCustomContract}. Default: random. */
        salt?: Buffer | Uint8Array;
        /** The format used to decode `wasmHash`, if it's provided as a string. */
        format?: "hex" | "base64";
      }
  ): Promise<AssembledTransaction<T>> {
    return ContractClient.deploy(null, options)
  }
  constructor(public readonly options: ContractClientOptions) {
    super(
      new ContractSpec([ "AAAABAAAAOtFcnJvcnMgcmV0dXJuZWQgYnkgY29udHJhY3QgZW50cnkgcG9pbnRzLiBFYWNoIHZhcmlhbnQgaXMgZW5jb2RlZCBhcyBhCmZpeGVkIGB1MzJgIGRpc2NyaW1pbmFudCAoYCNbY29udHJhY3RlcnJvcl1gKSBzbyB0aGUgZ2VuZXJhdGVkIGhvc3QgdmFsdWUKaXMgc3RhYmxlIGFjcm9zcyBidWlsZHMgYW5kIGNhbiBiZSBtYXRjaGVkIGJ5IG9mZi1jaGFpbiBjbGllbnRzIHdpdGhvdXQKaW5zcGVjdGluZyBzb3VyY2UuAAAAAAAAAAAFRXJyb3IAAAAAAAA7AAAAAAAAABJBbHJlYWR5SW5pdGlhbGl6ZWQAAAAAAAEAAAAAAAAADk5vdEluaXRpYWxpemVkAAAAAAACAAAAAAAAAAxJbnZhbGlkU3RhdGUAAAADAAAAAAAAAApJbnZhbGlkQnBzAAAAAAAEAAAAAAAAAApaZXJvQW1vdW50AAAAAAAFAAAAAAAAAA1JbnZhbGlkV2luZG93AAAAAAAABgAAAAAAAAAMTm90WWV0T3BlbmVkAAAABwAAAAAAAAAOQWxyZWFkeUNsYWltZWQAAAAAAAgAAAAAAAAADkFscmVhZHlFeHBpcmVkAAAAAAAJAAAAAAAAABFDbGFpbVdpbmRvd1Bhc3NlZAAAAAAAAAoAAAAAAAAAFENsYWltV2luZG93Tm90UGFzc2VkAAAACwAAAOJBIHRyYW5jaGUgaXMgbmVpdGhlciBjbGFpbWVkIG5vciBleHBpcmVkIHlldCDigJQgYHNldHRsZWAgcmVmdXNlcyB0bwpydW4gdW50aWwgc29tZW9uZSByZXNvbHZlcyBpdCB2aWEgYGNsYWltX2FkdmFuY2VfKmAgb3IKYHJlY2xhaW1fYWR2YW5jZV8qYC4gU2VlIGBzZXR0bGVgJ3MgZG9jIGNvbW1lbnQgZm9yIHdoeSB0aGlzIGlzIGEKaGFyZCByZXF1aXJlbWVudCwgbm90IGp1c3QgYSBuaWNldHkuAAAAAAARVHJhbmNoZVVucmVzb2x2ZWQAAAAAAAAMAAAAAAAAABZSZW1haW5kZXJBbHJlYWR5RnVuZGVkAAAAAAANAAAAeWBmdW5kX3JlbWFpbmRlcmAgY2FsbGVkIGFmdGVyIGByZW1haW5kZXJfZGVhZGxpbmVgIGhhcyAqc3RyaWN0bHkqCnBhc3NlZCDigJQgdGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgaXMgc3RpbGwgaW4gdGltZS4AAAAAAAAVUmVtYWluZGVyV2luZG93UGFzc2VkAAAAAAAADgAAANhgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgIGNhbGxlZCBhdCBvciBiZWZvcmUKYHJlbWFpbmRlcl9kZWFkbGluZWAg4oCUIHRoZSBkZWFkbGluZSBzZWNvbmQgaXRzZWxmIHN0aWxsIGJlbG9uZ3MgdG8KdGhlIGJ1eWVyJ3MgZnVuZGluZyB3aW5kb3csIHNvIGV4cGlyeSBuZWVkcyBzdHJpY3RseSBtb3JlIHRoYW4gdGhlCmRlYWRsaW5lLCBub3QgbWVyZWx5IHRoZSBkZWFkbGluZS4AAAAYUmVtYWluZGVyV2luZG93Tm90UGFzc2VkAAAADwAAAGFgY29uZmlybV9kZWxpdmVyeWAgY2FsbGVkIHdoaWxlIGBSZWFkeUZvckRlbGl2ZXJ5YCBidXQgdGhlIGJ1eWVyCmhhc24ndCBmdW5kZWQgdGhlIHJlbWFpbmRlciB5ZXQuAAAAAAAAElJlbWFpbmRlck5vdEZ1bmRlZAAAAAAAEAAAAIFgcmVjbGFpbV9vbl9ub25kZWxpdmVyeWAgY2FsbGVkIGF0IG9yIGJlZm9yZSBgZGVsaXZlcnlfZGVhZGxpbmVgIOKAlAp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiBzdGlsbCBiZWxvbmdzIHRvIHRoZSBjb29wZXJhdGl2ZS4AAAAAAAAZRGVsaXZlcnlEZWFkbGluZU5vdFBhc3NlZAAAAAAAABEAAAAvYGNvbnRyYWN0ZWRfcXVhbnRpdHlgIHdhcyB6ZXJvIGF0IGBpbml0aWFsaXplYC4AAAAAD0ludmFsaWRRdWFudGl0eQAAAAASAAAAiGBncmFkZV9wcmljZV9icHNgIHdhcyBlbXB0eSwgb3IgY29udGFpbmVkIGFuIGVudHJ5IG92ZXIgMTBfMDAwCihhIGdyYWRlIHdvcnRoIG1vcmUgdGhhbiB0aGUgcHJlLWFncmVlZCBmdWxsIHVuaXQgcHJpY2UpIGF0CmBpbml0aWFsaXplYC4AAAAUSW52YWxpZEdyYWRlU2NoZWR1bGUAAAATAAAASGBjb25maXJtX2RlbGl2ZXJ5YCdzIGBncmFkZV9pbmRleGAgZGlkbid0IGxhbmQgaW5zaWRlCmBncmFkZV9wcmljZV9icHNgLgAAABFJbnZhbGlkR3JhZGVJbmRleAAAAAAAABQAAABoYHNldF9hbGxvY2F0aW9uYCBjYWxsZWQgYSBzZWNvbmQgdGltZSDigJQgdGhlIGFsbG9jYXRpb24gbGVkZ2VyIGlzCm9uZS10aW1lIGFuZCBpbW11dGFibGUgb25jZSByZWNvcmRlZC4AAAAUQWxsb2NhdGlvbkFscmVhZHlTZXQAAAAVAAAAYGBzZXRfYWxsb2NhdGlvbmAncyBgbWVtYmVyc2Agd2FzIGVtcHR5LCBvciB0aGUgc3VtIG9mIGV2ZXJ5CmVudHJ5J3MgYHNoYXJlX2Jwc2AgZXhjZWVkZWQgMTBfMDAwLgAAABFJbnZhbGlkQWxsb2NhdGlvbgAAAAAAABYAAAA5YGdldF9hbGxvY2F0aW9uYCBjYWxsZWQgYmVmb3JlIGBzZXRfYWxsb2NhdGlvbmAgZXZlciByYW4uAAAAAAAAEEFsbG9jYXRpb25Ob3RTZXQAAAAXAAACE1RoZSBzdXBwbGllZCBvcmFjbGUgY29uZmlnIGhhcyBvbmUgb2YgdGhlc2UgcHJvYmxlbXM6Ci0gYm90aCBhc3NldCBmaWVsZHMgYXJlIHByZXNlbnQgb3IgYm90aCBhcmUgbWlzc2luZzsKLSBgbWF4X2FnZV9zZWNzID09IDBgOiBhIHplcm8gc3RhbGVuZXNzIGJvdW5kIHdvdWxkIHJlamVjdCBldmVyeQpyZWFsIHF1b3RlLCB3aGljaCBpcyBuZXZlciB3aGF0IGEgY2FsbGVyIGFjdHVhbGx5IHdhbnRzICh0aGF0J3MKd2hhdCBsZWF2aW5nIGBvcmFjbGVfY29uZmlnYCBhcyBgTm9uZWAgaXMgZm9yKTsgb3IKLSBgZGVub21pbmF0ZWRfYW1vdW50IDw9IDBgIG9yIGA+IE1BWF9ERU5PTUlOQVRFRF9BTU9VTlRgICgjMjQ3KToKYSBub24tcG9zaXRpdmUgdmFsdWUgd291bGQgbWFrZSBgcmVzb2x2ZV9meF9zaG9ydGZhbGxgIG93ZSB0aGUKY29vcGVyYXRpdmUgbm90aGluZyBhZnRlciBhIGZ1bGwgZGVsaXZlcnksIGFuZCBhbiBvdmVyc2l6ZWQgb25lCndvdWxkIG92ZXJmbG93IGBicHNfYW1vdW50YCBhbmQgdHJhcCBhdCBzZXR0bGVtZW50LgAAAAATSW52YWxpZE9yYWNsZUNvbmZpZwAAAAAYAAAAr2BvcmFjbGVfcmF0ZWAgb3IgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjYWxsZWQgYnV0IGBpbml0aWFsaXplYApuZXZlciBzZXQgYW4gYG9yYWNsZV9jb25maWdgIGZvciB0aGlzIGNvbW1pdG1lbnQg4oCUIHRoZSBvbmx5IHR3bwpmdW5jdGlvbnMgdGhhdCByZWFkIHRoZSBvcmFjbGUgYXQgYWxsICgjMTI0KS4AAAAAE09yYWNsZU5vdENvbmZpZ3VyZWQAAAAAGQAAAK9UaGUgY29uZmlndXJlZCBSZWZsZWN0b3Igb3JhY2xlIHJldHVybmVkIGBOb25lYCBmb3IKdGhlIGNvbmZpZ3VyZWQgYXNzZXQg4oCUIGl0IGRvZXNuJ3QgcXVvdGUgdGhhdCBhc3NldCBhdCBhbGwKKGNhbGwgdGhlIG9yYWNsZSdzIG93biBgYXNzZXRzKClgIHRvIGNoZWNrIHdoYXQgaXQgZG9lcyBxdW90ZSkuAAAAABZPcmFjbGVQcmljZVVuYXZhaWxhYmxlAAAAAAAaAAAA3VRoZSBtb3N0IHJlY2VudCBxdW90ZSBpcyBvbGRlciB0aGFuIGBvcmFjbGVfY29uZmlnLm1heF9hZ2Vfc2Vjc2AKYWxsb3dzIChQUkQgwqcxNi4zJ3Mgc3RhbGVuZXNzIGJvdW5kKSDigJQgcmVmdXNlZCByYXRoZXIgdGhhbgpyZXR1cm5lZCwgc2luY2UgYSBjYWxsZXIgc2lsZW50bHkgZ2V0dGluZyBhIHRvby1vbGQgcmF0ZSBpcyB3b3JzZQp0aGFuIGdldHRpbmcgbm8gcmF0ZSBhdCBhbGwuAAAAAAAAC09yYWNsZVN0YWxlAAAAABsAAADaYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjYWxsZWQgYSBzZWNvbmQgdGltZSDigJQgb25lLXRpbWUgYW5kCmltbXV0YWJsZSwgc2FtZSByZWFzb25pbmcgYXMgYHNldF9hbGxvY2F0aW9uYDogcmUtcmVzb2x2aW5nIGxhdGVyCmFnYWluc3QgYSBkaWZmZXJlbnQgcmF0ZSB3b3VsZCBsZXQgZWl0aGVyIHNpZGUgZ2FtZSB0aGUgbnVtYmVyCmJ5IGNob29zaW5nIHdoZW4gdG8gY2FsbCBpdC4AAAAAABFGeEFscmVhZHlSZXNvbHZlZAAAAAAAABwAAACLYGZ1bmRfZnhfc2hvcnRmYWxsYC9gZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgL2BzZXR0bGVgIGNhbGxlZApiZWZvcmUgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBoYXMgcnVuIGZvciBhbiBvcmFjbGUtY29uZmlndXJlZApjb21taXRtZW50LgAAAAANRnhOb3RSZXNvbHZlZAAAAAAAAB0AAABAYHNldHRsZWAgY2FsbGVkIHdoaWxlIGEgcmVzb2x2ZWQgRlggc2hvcnRmYWxsIGlzIHN0aWxsIHVuZnVuZGVkLgAAABNGeFNob3J0ZmFsbFVuZnVuZGVkAAAAAB4AAADdYGZ1bmRfZnhfc2hvcnRmYWxsYC9gZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgIGNhbGxlZCBidXQKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBmb3VuZCBubyBzaG9ydGZhbGwgYXQgYWxsICh0aGUgZXNjcm93ZWQKYW1vdW50IGFscmVhZHkgY292ZXJlZCB0aGUgZnJlc2gtcmF0ZS1jb252ZXJ0ZWQgb2JsaWdhdGlvbikg4oCUCnRoZXJlJ3Mgbm90aGluZyB0byBmdW5kIG9yIGV4cGlyZS4AAAAAAAANTm9GeFNob3J0ZmFsbAAAAAAAAB8AAAApYGZ1bmRfZnhfc2hvcnRmYWxsYCBjYWxsZWQgYSBzZWNvbmQgdGltZS4AAAAAAAAYRnhTaG9ydGZhbGxBbHJlYWR5RnVuZGVkAAAAIAAAANZgZnVuZF9meF9zaG9ydGZhbGxgIGNhbGxlZCBhZnRlciBgZnhfc2hvcnRmYWxsX2RlYWRsaW5lYCBoYXMKKnN0cmljdGx5KiBwYXNzZWQg4oCUIHRvbyBsYXRlIHRvIGN1cmUsIHRob3VnaCB0aGUgZGVhZGxpbmUgc2Vjb25kCml0c2VsZiBpcyBzdGlsbCBpbiB0aW1lLiBgZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgIGlzIHRoZSBvbmx5CnBhdGggbGVmdCBmcm9tIGhlcmUuAAAAAAAXRnhTaG9ydGZhbGxXaW5kb3dQYXNzZWQAAAAAIQAAAN1gZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgIGNhbGxlZCBhdCBvciBiZWZvcmUKYGZ4X3Nob3J0ZmFsbF9kZWFkbGluZWAg4oCUIHRoZSBkZWFkbGluZSBzZWNvbmQgaXRzZWxmIHN0aWxsIGJlbG9uZ3MKdG8gdGhlIGJ1eWVyJ3MgZnVuZGluZyB3aW5kb3csIG1hdGNoaW5nIGBmdW5kX2Z4X3Nob3J0ZmFsbGAncyBvd24KaW5jbHVzaXZlIGN1dC1vZmYgKGBub3cgPiBkZWFkbGluZWApLgAAAAAAABpGeFNob3J0ZmFsbFdpbmRvd05vdFBhc3NlZAAAAAAAIgAAAKlgZmxhZ19kaXNwdXRlYCdzIGBmbGFnZ2VyYCBhcmd1bWVudCB3YXNuJ3QgdGhlIGJ1eWVyLCBjb29wZXJhdGl2ZSwKb3Igd2FyZWhvdXNlIG9wZXJhdG9yIOKAlCBvbmx5IGEgbmFtZWQgcGFydHkgdG8gdGhlIGRlYWwgY2FuIGZsYWcKb25lLCBub3QgYW4gYXJiaXRyYXJ5IHRoaXJkIGFkZHJlc3MuAAAAAAAACU5vdEFQYXJ0eQAAAAAAACMAAAFWYGV4cGlyZV9kaXNwdXRlX3dpbmRvd2AgY2FsbGVkIGF0IG9yIGJlZm9yZSBgZGlzcHV0ZV9kZWFkbGluZWAg4oCUCnRoZSBkZWFkbGluZSBzZWNvbmQgaXRzZWxmIGlzIHN0aWxsIGluc2lkZSB0aGUgZnJlZXplLiBPbmx5IHRoYXQKdGltZW91dCBwYXRoIGNhbiBwcm9kdWNlIHRoaXM6IGByZXNvbHZlX2Rpc3B1dGVgIGhhcyBubyBkZWFkbGluZQpnYXRlIGF0IGFsbC4gKEVpdGhlciBjYWxsIG1hZGUgd2hpbGUgYHN0YXR1c2AgaXNuJ3QgYERpc3B1dGVkYCBpcwpjb3ZlcmVkIGJ5IHRoZSBzYW1lIGBJbnZhbGlkU3RhdGVgIGV2ZXJ5IG90aGVyIHN0YXR1cy1nYXRlZCBjYWxsCmFscmVhZHkgdXNlcy4pAAAAAAAWRGlzcHV0ZVdpbmRvd05vdFBhc3NlZAAAAAAAJAAAAK5gaW5pdGlhbGl6ZWAncyBgZ3JhZGVfcHJpY2VfYnBzYCBoZWxkIG1vcmUgdGhhbgpgTUFYX0dSQURFX0VOVFJJRVNgIGVudHJpZXMg4oCUIGxvbmdlciB0aGFuIGFueSByZWFsIGdyYWRpbmcKc2NoZWR1bGUgbmVlZHMsIGFuZCB1bmJvdW5kZWQgd29yayB0aGUgY29udHJhY3Qgc2hvdWxkbid0IGFjY2VwdC4AAAAAABRHcmFkZVNjaGVkdWxlVG9vTG9uZwAAACUAAACzYHNldF9hbGxvY2F0aW9uYCdzIGBtZW1iZXJzYCBoZWxkIG1vcmUgdGhhbgpgTUFYX0FMTE9DQVRJT05fTUVNQkVSU2AgZW50cmllcyDigJQgYmV5b25kIHRoZSBQUkQncyBzcGVjaWZpZWQKY29vcGVyYXRpdmUgc2NhbGUsIGFuZCB1bmJvdW5kZWQgc3RvcmFnZSB0aGUgY29udHJhY3Qgc2hvdWxkbid0CmFjY2VwdC4AAAAAEkFsbG9jYXRpb25Ub29MYXJnZQAAAAAAJgAAAPxgaW5pdGlhbGl6ZWAncyBgdG90YWxfYW1vdW50YCBleGNlZWRlZCBgTUFYX1RPVEFMX0FNT1VOVGAKKGBpMTI4OjpNQVggLyAxMF8wMDBgKSDigJQgYSBjb21taXRtZW50IHdob3NlIGBicHNfYW1vdW50YCBhcml0aG1ldGljCndvdWxkIG92ZXJmbG93LCBhbmQgdGhlcmVmb3JlIG9uZSB0aGF0IGNvdWxkIG5ldmVyIGJlIGxvY2tlZCBvcgpzZXR0bGVkLiBSZWZ1c2VkIGF0IHRoZSBjYWxsIHRoYXQgc3VwcGxpZWQgdGhlIHZhbHVlICgjMjQ5KS4AAAAOQW1vdW50VG9vTGFyZ2UAAAAAACcAAACIVGhlIGNvbmZpZ3VyZWQgUmVmbGVjdG9yIG9yYWNsZSByZXR1cm5lZCBhIHplcm8gb3IgbmVnYXRpdmUgcHJpY2U7Cm5vbi1wb3NpdGl2ZSBleGNoYW5nZSByYXRlcyBjYW5ub3QgcHJvZHVjZSBhIHZhbGlkIHNldHRsZW1lbnQgYW1vdW50LgAAABJPcmFjbGVQcmljZUludmFsaWQAAAAAACgAAADlYGV4cGlyZV9kZWxpdmVyeV93aW5kb3dgIGNhbGxlZCBiZWZvcmUgYGRlbGl2ZXJ5X2RlYWRsaW5lICsKcmVtYWluZGVyX3dpbmRvd19zZWNzYCBoYXMgc3RyaWN0bHkgcGFzc2VkLiBUaGUgcGVybWlzc2lvbmxlc3MKZmFsbGJhY2sgaXMgaW50ZW50aW9uYWxseSBkZWxheWVkIHBhc3QgdGhlIGJ1eWVyJ3Mgb3duIHJlY2xhaW0Kd2luZG93IHRvIGdpdmUgdGhlIGJ1eWVyIHRpbWUgdG8gYWN0IGZpcnN0LgAAAAAAABxEZWxpdmVyeUdyYWNlV2luZG93Tm90UGFzc2VkAAAAKQAAAMRgZmxhZ19kaXNwdXRlYCBjYWxsZWQgYWZ0ZXIgdGhlIHBlci1jb21taXRtZW50IGBNQVhfRElTUFVURV9GTEFHU2AKY2FwIGhhcyBiZWVuIHJlYWNoZWQuIE9ubHkgYGV4cGlyZV9kaXNwdXRlX3dpbmRvd2AgbGFwc2FscyBjb3VudAphZ2FpbnN0IHRoZSBjYXA7IGByZXNvbHZlX2Rpc3B1dGVgICh1bmFuaW1vdXMgY29uc2VudCkgZG9lcyBub3QuAAAAEURpc3B1dGVDYXBSZWFjaGVkAAAAAAAAKgAAAPhgY29uZmlybV9kZWxpdmVyeWAgY2FsbGVkIGFmdGVyIGBkZWxpdmVyeV9kZWFkbGluZWAgaGFzICpzdHJpY3RseSoKcGFzc2VkIChgbm93ID4gZGVsaXZlcnlfZGVhZGxpbmVgKS4gVGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgc3RpbGwKYmVsb25ncyB0byB0aGUgb3BlcmF0b3IncyBjb25maXJtYXRpb24gd2luZG93OyBzdHJpY3RseSBhZnRlciBpdCwgb25seQpgcmVjbGFpbV9vbl9ub25kZWxpdmVyeWAgaXMgbGVnYWwgKCMxOTkpLgAAABZEZWxpdmVyeURlYWRsaW5lUGFzc2VkAAAAAAArAAAAjFRoZSBvcmFjbGUgY29udmVyc2lvbidzIG51bWVyYXRvciBvciBkZWNpbWFsIGRpdmlzb3IgY2Fubm90IGJlCnJlcHJlc2VudGVkIGFzIGFuIGBpMTI4YDsgc2V0dGxlbWVudCBtdXN0IG5vdCB0cmFwIG9uIHVudXNhYmxlIG9yYWNsZQp2YWx1ZXMuAAAAGk9yYWNsZUNvbnZlcnNpb25PdXRPZlJhbmdlAAAAAAAsAAAAi1RoZSBjb25maWd1cmVkIFJlZmxlY3RvciBvcmFjbGUgcmV0dXJuZWQgYSBxdW90ZSB0aW1lc3RhbXAgbGF0ZXIgdGhhbgp0aGUgY3VycmVudCBsZWRnZXIgdGltZXN0YW1wOyBmdXR1cmUgcXVvdGVzIGNhbm5vdCBzYXRpc2Z5IGZyZXNobmVzcy4AAAAAF09yYWNsZVRpbWVzdGFtcEluRnV0dXJlAAAAAC0AAALoVGhlIGNvbmZpZ3VyZWQgb3JhY2xlIGNvbnRyYWN0IGNvdWxkIG5vdCBhbnN3ZXIgYXQgYWxsICgjMjQ1KTogdGhlCmNyb3NzLWNvbnRyYWN0IGBsYXN0cHJpY2VgIG9yIGBkZWNpbWFsc2AgY2FsbCBmYWlsZWQgaW4gYSB3YXkgdGhlCmhvc3QgbGV0cyB0aGUgY2FsbGVyIHJlY292ZXIgZnJvbS4gVGhhdCBjb3ZlcnMgYW4KYG9yYWNsZV9jb25maWcub3JhY2xlX2NvbnRyYWN0YCB3aXRoIG5vIGNvbnRyYWN0IGRlcGxveWVkIGJlaGluZCBpdCwKYSBjYWxsZWUgdGhhdCBwYW5pY3Mgb3IgdHJhcHMsIGFuZCBhIGNhbGxlZSB3aG9zZSByZXBseSBkb2Vzbid0CmRlY29kZSBhcyB0aGUgZXhwZWN0ZWQgdHlwZS4gRGlzdGluY3QgZnJvbSBgT3JhY2xlUHJpY2VVbmF2YWlsYWJsZWAsCndoaWNoIG1lYW5zIHRoZSBvcmFjbGUgKmRpZCogYW5zd2VyIGFuZCBxdW90ZXMgbm8gc3VjaCBhc3NldC4KCk5vdCBldmVyeSBmYWlsdXJlIGNhbiBiZWNvbWUgdGhpcyBlcnJvcjogdGhlIGhvc3Qgc3RpbGwgYWJvcnRzIHRoZQp3aG9sZSBpbnZvY2F0aW9uLCB3aXRoIG5vIGNvbnRyYWN0IGVycm9yIHRvIHJldHVybiwgd2hlbiB0aGUKY2FsbGVlIHVzZXMgdXAgdGhlIHRyYW5zYWN0aW9uJ3Mgc2hhcmVkIENQVS9tZW1vcnkgYnVkZ2V0LiBTZWUgdGhlCmhlYWRlciBvZiBgdGVzdHMvb3JhY2xlX2ZhdWx0X2luamVjdGlvbi5yc2AgZm9yIHdoaWNoIGZhaWx1cmVzIGFyZQpyZWNvdmVyYWJsZSBhbmQgd2hpY2ggc3RpbGwgYWJvcnQuAAAAEU9yYWNsZVVuYXZhaWxhYmxlAAAAAAAALgAAAeJgbG9ja2AgY2FsbGVkIGFmdGVyIGBkZWxpdmVyeV9kZWFkbGluZWAgaGFzICpzdHJpY3RseSogcGFzc2VkCihgbm93ID4gZGVsaXZlcnlfZGVhZGxpbmVgKSDigJQgdGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgaXMgc3RpbGwgaW4KdGltZSwgbWF0Y2hpbmcgZXZlcnkgb3RoZXIgZGVhZGxpbmUgaGVyZS4gVGhlIGRlbGl2ZXJ5IHdpbmRvdyBpcyB0aGUKY29vcGVyYXRpdmUncyB0aW1lIHRvIHBlcmZvcm0gYW5kIGl0IHN0YXJ0cyBhdCBgaW5pdGlhbGl6ZWAgKHNlZQpgQ29tbWl0bWVudDo6ZGVsaXZlcnlfZGVhZGxpbmVgKSwgc28gYSBsb2NrIHRoYXQgbGFuZHMgYWZ0ZXIgaXQgd291bGQKaGFuZCB0aGUgYnV5ZXIgYW4gaW1tZWRpYXRlIGByZWNsYWltX29uX25vbmRlbGl2ZXJ5YCDigJQgYSBgRm9yZmVpdGVkYApzdHJpa2UgYWdhaW5zdCBhIGNvb3BlcmF0aXZlIHRoYXQgbmV2ZXIgaGFkIGEgd2luZG93IHRvIGRlbGl2ZXIgaW4KKCMyNzcpLgAAAAAAGUxvY2tBZnRlckRlbGl2ZXJ5RGVhZGxpbmUAAAAAAAAvAAAAWmBleHRlbmRfZGVsaXZlcnlfZGVhZGxpbmVgIHdhcyBhc2tlZCB0byBtb3ZlIHRoZSBkZWFkbGluZSBiYWNrd2FyZHMKb3IgbGVhdmUgaXQgdW5jaGFuZ2VkLgAAAAAAG0RlbGl2ZXJ5RGVhZGxpbmVOb3RFeHRlbmRlZAAAAAAwAAAAimBmbGFnX2Rpc3B1dGVgICh3aXRoIGFuIGBldmlkZW5jZV9oYXNoYCkgb3IgYGFkZF9ldmlkZW5jZWAgd291bGQgZXhjZWVkCmBNQVhfRElTUFVURV9FVklERU5DRWAgYW5jaG9yZWQgaGFzaGVzIGZvciB0aGlzIGNvbW1pdG1lbnQgKCM0NDUpLgAAAAAAEkV2aWRlbmNlQ2FwUmVhY2hlZAAAAAAAMQAAAHtgY29uZmlndXJlX2FyYml0cmF0aW9uYCBjYWxsZWQgYSBzZWNvbmQgdGltZSDigJQgYXJiaXRyYXRpb24gdGVybXMgYXJlCm9uZS10aW1lIGFuZCBpbW11dGFibGUgb25jZSBmaXhlZCBpbiBgRHJhZnRgICgjNDQ2KS4AAAAAGEFyYml0ZXJBbHJlYWR5Q29uZmlndXJlZAAAADIAAABfQW4gYXJiaXRyYXRpb24gbWV0aG9kIHdhcyBjYWxsZWQgb24gYSBjb21taXRtZW50IHdpdGggbm8gYEFyYml0ZXJDb25maWdgCnNldCBpbiBgRHJhZnRgICgjNDQ2KS4AAAAAFEFyYml0ZXJOb3RDb25maWd1cmVkAAAAMwAAAOtgY29uZmlndXJlX2FyYml0cmF0aW9uYCByZWNlaXZlZCBpbnZhbGlkIHBhcmFtZXRlcnM6IG5lZ2F0aXZlIG9yCm92ZXJzaXplZCBgZmVlX2Ftb3VudGAgLyBgYm9uZF9hbW91bnRgIChgPiBNQVhfVE9UQUxfQU1PVU5UYCksCmBidXllcl9mZWVfYnBzID4gMTBfMDAwYCwgYHJ1bGluZ193aW5kb3dfc2VjcyA9PSAwYCwgb3IgYGFyYml0ZXJgCmVxdWFsIHRvIGBidXllcmAgb3IgYGNvb3BlcmF0aXZlYCAoIzQ0NikuAAAAABRJbnZhbGlkQXJiaXRlckNvbmZpZwAAADQAAACHYGZ1bmRfYXJiaXRlcl9mZWVgIGNhbGxlZCBieSBhIHBhcnR5IHdob3NlIHNoYXJlIGlzIGFscmVhZHkgZnVuZGVkLCBvcgphZnRlciB0aGUgZnVsbCBhcmJpdHJhdGlvbiBmZWUgaGFzIGFscmVhZHkgYmVlbiBlc2Nyb3dlZCAoIzQ0NikuAAAAABdBcmJpdGVyRmVlQWxyZWFkeUZ1bmRlZAAAAAA1AAAAY2BhY2NlcHRfYXJiaXRyYXRpb25gIGNhbGxlZCBiZWZvcmUgYm90aCBwYXJ0aWVzJyBzaGFyZXMgb2YgdGhlIGFyYml0ZXIKZmVlIGhhdmUgYmVlbiBmdW5kZWQgKCM0NDYpLgAAAAATQXJiaXRlckZlZU5vdEZ1bmRlZAAAAAA2AAAAZWBhY2NlcHRfYXJiaXRyYXRpb25gIGNhbGxlZCB3aGVuIHRoZSBhcmJpdGVyIGhhcyBhbHJlYWR5IGFjY2VwdGVkIGFuZApwb3N0ZWQgdGhlIG5vLXNob3cgYm9uZCAoIzQ0NikuAAAAAAAAGkFyYml0cmF0aW9uQWxyZWFkeUFjY2VwdGVkAAAAAAA3AAAAZmBhcmJpdGVyX3J1bGVfc3BsaXRgIG9yIGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgY2FsbGVkIHdoZW4gbm8gYXJiaXRlcgpoYXMgYWNjZXB0ZWQgdGhlIGRpc3B1dGUgKCM0NDYpLgAAAAAAFkFyYml0cmF0aW9uTm90QWNjZXB0ZWQAAAAAADgAAAChYGFyYml0ZXJfcnVsZV9zcGxpdGAgY2FsbGVkIHN0cmljdGx5IGFmdGVyIGBydWxpbmdfZGVhZGxpbmVgIOKAlCB0aGUKYXJiaXRlcidzIHJ1bGluZyB3aW5kb3cgaGFzIGNsb3NlZCBhbmQgdGhlIGJvbmQgaXMgc3ViamVjdCB0bwpgZm9yZmVpdF9hcmJpdGVyX2JvbmRgICgjNDQ2KS4AAAAAAAASUnVsaW5nV2luZG93UGFzc2VkAAAAAAA5AAAAkGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgY2FsbGVkIGF0IG9yIGJlZm9yZSBgcnVsaW5nX2RlYWRsaW5lYCDigJQgdGhlCmRlYWRsaW5lIHNlY29uZCBpdHNlbGYgc3RpbGwgYmVsb25ncyB0byB0aGUgYXJiaXRlcidzIHJ1bGluZyB3aW5kb3cgKCM0NDYpLgAAABVSdWxpbmdXaW5kb3dOb3RQYXNzZWQAAAAAAAA6AAAA/WBleHBpcmVfZGlzcHV0ZV93aW5kb3dgIGNhbGxlZCB3aGlsZSBhbiBhY2NlcHRlZCBhcmJpdHJhdGlvbiBob2xkcyBhbgphY3RpdmUgYXJiaXRlciBib25kIOKAlCB0aGUgYXJiaXRyYXRpb24gbXVzdCBjb25jbHVkZSB2aWEKYGFyYml0ZXJfcnVsZV9zcGxpdGAsIHBhcnR5IHNldHRsZW1lbnQgKGByZXNvbHZlX2Rpc3B1dGVgIC8KYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGApLCBvciBgZm9yZmVpdF9hcmJpdGVyX2JvbmRgIGZpcnN0ICgjNDQ2KS4AAAAAAAARQXJiaXRyYXRpb25BY3RpdmUAAAAAAAA7",
        "AAAAAQAAADxPbmUgc3RhdGUtY2hhbmdpbmcgY2FsbCB0aGF0IHRoZSBjdXJyZW50IGNvbW1pdG1lbnQgcGVybWl0cy4AAAAAAAAABkFjdGlvbgAAAAAAAwAAADFXaGljaCBwYXJ0eSAob3IgcGFydGllcykgbXVzdCBhdXRob3JpemUgdGhlIGNhbGwuAAAAAAAABGF1dGgAAAfQAAAACUF1dGhQYXJ0eQAAAAAAADZUaGUgdGltZXN0YW1wIGJvdW5kYXJ5IHRoYXQgZ2F0ZXMgdGhpcyBhY3Rpb24sIGlmIGFueS4AAAAAAAhkZWFkbGluZQAAB9AAAAAOQWN0aW9uRGVhZGxpbmUAAAAAAFNUaGUgcHVibGljIGVudHJ5LXBvaW50IHRvIGludm9rZSwgYXMgYSBTb3JvYmFuIGBTeW1ib2xgIChlLmcuCmAiY2xhaW1fYWR2YW5jZV8xImApLgAAAAAIZnVuY3Rpb24AAAAR",
        "AAAAAgAAAPlUaGUgbGlmZWN5Y2xlIHN0YXRlIG9mIGEgY29tbWl0bWVudC4gQWR2YW5jZXMgbW9ub3RvbmljYWxseSB0aHJvdWdoIHRoZQptYWluIHNlcXVlbmNlOyBgRGlzcHV0ZWRgIGlzIGEgcmUtZW50cmFudCBwYXVzZTsgYFNldHRsZWRgLCBgQ2FuY2VsbGVkYCwKYERlZmF1bHRlZGAsIGFuZCBgRm9yZmVpdGVkYCBhcmUgdGVybWluYWwgc3RhdGVzIGZyb20gd2hpY2ggbm8gZnVydGhlcgpzdGF0ZS1jaGFuZ2luZyBjYWxsIHdpbGwgc3VjY2VlZC4AAAAAAAAAAAAABlN0YXR1cwAAAAAADQAAAAAAAABCSW5pdGlhbCBzdGF0ZSBhZnRlciBgaW5pdGlhbGl6ZWAuIE5vIGZ1bmRzIGhhdmUgYmVlbiBlc2Nyb3dlZCB5ZXQuAAAAAAAFRHJhZnQAAAAAAAAAAAAAUkRlcG9zaXQgKGBhZHZhbmNlMV9icHMgKyBhZHZhbmNlMl9icHNgIG9mIGB0b3RhbF9hbW91bnRgKSBlc2Nyb3dlZC4KU2V0IGJ5IGBsb2NrYC4AAAAAAAZMb2NrZWQAAAAAAAAAAAA4VHJhbmNoZSAxIGNsYWltIHdpbmRvdyBvcGVuLiBTZXQgYnkgYHJlbGVhc2VfYWR2YW5jZV8xYC4AAAAQQWR2YW5jZTFSZWxlYXNlZAAAAAAAAABTTWlkLXNlYXNvbiBjaGVja3BvaW50IGF0dGVzdGVkIGJ5IHRoZSB3YXJlaG91c2Ugb3BlcmF0b3IuIFNldCBieQpgbWFya19jaGVja3BvaW50YC4AAAAAEENoZWNrcG9pbnRQYXNzZWQAAAAAAAAAOFRyYW5jaGUgMiBjbGFpbSB3aW5kb3cgb3Blbi4gU2V0IGJ5IGByZWxlYXNlX2FkdmFuY2VfMmAuAAAAEEFkdmFuY2UyUmVsZWFzZWQAAAAAAAAAZ1RoZSBjb29wZXJhdGl2ZSBoYXMgc2lnbmFsZWQgaW50ZW50IHRvIGRlbGl2ZXIg4oCUIG9wZW5zIHRoZQpyZW1haW5kZXItcGF5bWVudCB3aW5kb3cuIFNlZSBtb2R1bGUgZG9jcy4AAAAAEFJlYWR5Rm9yRGVsaXZlcnkAAAAAAAAAikRlbGl2ZXJ5IGNvbmZpcm1lZCBieSB0aGUgd2FyZWhvdXNlIG9wZXJhdG9yLiBTZXQgYnkKYGNvbmZpcm1fZGVsaXZlcnlgLiBBZHZhbmNlIHRyYW5jaGVzIG11c3Qgc3RpbGwgYmUgcmVzb2x2ZWQgYmVmb3JlCmBzZXR0bGVgIHdpbGwgcnVuLgAAAAAACURlbGl2ZXJlZAAAAAAAAAAAAABDRmluYWwgc2V0dGxlbWVudCBwYWlkIG91dC4gVGVybWluYWwgc3VjY2VzcyBzdGF0ZS4gU2V0IGJ5IGBzZXR0bGVgLgAAAAAHU2V0dGxlZAAAAAAAAAAAa011dHVhbCBjYW5jZWxsYXRpb24gKGJ1eWVyICsgY29vcGVyYXRpdmUgY29uc2VudCkuIFJlbWFpbmluZyBlc2Nyb3cKcmV0dXJuZWQgdG8gdGhlIGJ1eWVyLiBTZXQgYnkgYGNhbmNlbGAuAAAAAAlDYW5jZWxsZWQAAAAAAAAAAAAAgEJ1eWVyIGZhaWxlZCB0byBmdW5kIHRoZSByZW1haW5kZXIgYmVmb3JlIGl0cyBkZWFkbGluZS4gVW5jb250ZXN0ZWQKYnkgY29uc3RydWN0aW9uIOKAlCB0aGUgZGVhZGxpbmUgZWl0aGVyIHBhc3NlZCBvciBpdCBkaWRuJ3QuAAAACURlZmF1bHRlZAAAAAAAAAAAAAFpQ29vcGVyYXRpdmUgbmV2ZXIgcmVhY2hlZCBgRGVsaXZlcmVkYCBiZWZvcmUgdGhlIG92ZXJhbGwgZGVsaXZlcnkKZGVhZGxpbmUuIEFsc28gdW5jb250ZXN0ZWQgYnkgY29uc3RydWN0aW9uLiBEZWxpYmVyYXRlbHkgYQpzZXBhcmF0ZSB2YXJpYW50IGZyb20gYERlZmF1bHRlZGAsIG5vdCBhIHJldXNlIG9mIGl0IOKAlCB0aGUgdHdvCnJlcHJlc2VudCBvcHBvc2l0ZSBwYXJ0aWVzJyBmYWlsdXJlLCBhbmQgY29sbGFwc2luZyB0aGVtIGludG8gb25lCnN0YXR1cyB3b3VsZCBtYWtlIGFuIGFscmVhZHktc2V0dGxlZCBjb21taXRtZW50J3MgaGlzdG9yeQphbWJpZ3VvdXMgYWJvdXQgd2hvIGFjdHVhbGx5IGZhaWxlZCB0byBwZXJmb3JtLgAAAAAAAAlGb3JmZWl0ZWQAAAAAAAAAAAABSUNvbW1pdG1lbnQgZnJvemVuIGJ5IGBmbGFnX2Rpc3B1dGVgLiBCbG9ja3MgZXZlcnkgb3RoZXIKc3RhdGUtY2hhbmdpbmcgY2FsbCBieSBjb25zdHJ1Y3Rpb24gKG5vbmUgb2YgdGhlbSBhY2NlcHQgYERpc3B1dGVkYAphcyBhIHJlcXVpcmVkIHN0YXR1cykuIExpZnRlZCBieSBgcmVzb2x2ZV9kaXNwdXRlYCAodW5hbmltb3VzCnRocmVlLXBhcnR5IGNvbnNlbnQpLCBgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCAodGltZW91dCksIG9yIHRlcm1pbmF0ZWQKYnkgYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGAgLyBgYXJiaXRlcl9ydWxlX3NwbGl0YCBpbnRvIGBTZXR0bGVkQnlTcGxpdGAuAAAAAAAACERpc3B1dGVkAAAAAAAAAQtEaXNwdXRlIHRlcm1pbmF0ZWQgYnkgYW4gYWdyZWVkIG9yIGFyYml0cmF0ZWQgcGFydGlhbCBzcGxpdCBvZiB0aGUKcmVtYWluaW5nIGVzY3JvdyBiYWxhbmNlICgjNDQzKS4gVGVybWluYWwgc3RhdGUg4oCUIG5vIGZ1cnRoZXIKc3RhdGUtY2hhbmdpbmcgY2FsbHMgYXJlIGFjY2VwdGVkLiBTZXQgYnkgYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGAKKGJ1eWVyICsgY29vcGVyYXRpdmUgY29uc2VudCkgb3IgYGFyYml0ZXJfcnVsZV9zcGxpdGAgKGFyYml0ZXIgcnVsaW5nKS4AAAAADlNldHRsZWRCeVNwbGl0AAA=",
        "AAAABQAAAUpFbWl0dGVkIGFmdGVyIGV2ZXJ5IGZ1bmQgdHJhbnNmZXIgaW4gYSB0ZXJtaW5hbCBvciBwYXlvdXQgcGF0aCDigJQKYHNldHRsZWAgKG9uY2UgcGVyIG5vbi16ZXJvIGxlZyksIGBjYW5jZWxgLCBgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgLApgcmVjbGFpbV9vbl9ub25kZWxpdmVyeWAsIGFuZCBgZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgLgpgcmVhc29uYCBpcyBhIHNob3J0IHN5bWJvbCBuYW1pbmcgdGhlIGNhbGwgc28gYW4gaW5kZXhlciBjYW4gcmVjb25zdHJ1Y3QKZWFjaCBwYXJ0eSdzIGZpbmFsIGJhbGFuY2UgZnJvbSBlc2Nyb3cgZXZlbnRzIGFsb25lICgjMjA0KS4AAAAAAAAAAAAGUGF5b3V0AAAAAAABAAAABnBheW91dAAAAAAAAwAAAAAAAAAGcmVhc29uAAAAAAARAAAAAQAAAAAAAAACdG8AAAAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAAAgAAAFpXaG9zZSBhdXRob3JpemF0aW9uIGEgY2FsbGFibGUgYWN0aW9uIG5lZWRzLCBhcyBhZHZlcnRpc2VkIGJ5CltgU2VsZjo6YXZhaWxhYmxlX2FjdGlvbnNgXS4AAAAAAAAAAAAJQXV0aFBhcnR5AAAAAAAACwAAAAAAAAA6Tm8gYHJlcXVpcmVfYXV0aCgpYCBhdCBhbGwg4oCUIGFueW9uZSBtYXkgc3VibWl0IHRoZSBjYWxsLgAAAAAABkFueW9uZQAAAAAAAAAAACFUaGUgY29tbWl0bWVudCdzIGN1cnJlbnQgYGJ1eWVyYC4AAAAAAAAFQnV5ZXIAAAAAAAAAAAAAH1RoZSBjb21taXRtZW50J3MgYGNvb3BlcmF0aXZlYC4AAAAAC0Nvb3BlcmF0aXZlAAAAAAAAAAAmVGhlIGNvbW1pdG1lbnQncyBgd2FyZWhvdXNlX29wZXJhdG9yYC4AAAAAABFXYXJlaG91c2VPcGVyYXRvcgAAAAAAAAAAAAA9Qm90aCB0aGUgYnV5ZXIgYW5kIHRoZSBjb29wZXJhdGl2ZSAoZGVkdXBsaWNhdGVkIGJ5IGFkZHJlc3MpLgAAAAAAABNCdXllckFuZENvb3BlcmF0aXZlAAAAAAAAAABaQWxsIHRocmVlIG5hbWVkIHBhcnRpZXMgKGJ1eWVyLCBjb29wZXJhdGl2ZSwgd2FyZWhvdXNlIG9wZXJhdG9yKSwKZGVkdXBsaWNhdGVkIGJ5IGFkZHJlc3MuAAAAAAAKQWxsUGFydGllcwAAAAAAAAAAAH1Bbnkgb25lIG9mIHRoZSB0aHJlZSBuYW1lZCBwYXJ0aWVzLCBhdXRoZW50aWNhdGluZyBhcyB0aGUgYGZsYWdnZXJgCml0IHBhc3Nlcy4gU3RyYW5nZXJzIGFyZSByZWZ1c2VkIHdpdGggYEVycm9yOjpOb3RBUGFydHlgLgAAAAAAAA1BbnlOYW1lZFBhcnR5AAAAAAAAAAAAAIJDdXJyZW50IGJ1eWVyLCBjb29wZXJhdGl2ZSwgKiphbmQqKiB0aGUgaW5jb21pbmcgYnV5ZXIgc3VwcGxpZWQgYXMKYG5ld19idXllcmAg4oCUIHRoZSB0aHJlZSBzaWduYXR1cmVzIGByZWFzc2lnbl9idXllcmAgcmVxdWlyZXMuAAAAAAAbQnV5ZXJDb29wZXJhdGl2ZUFuZE5ld0J1eWVyAAAAAAAAAACLQ3VycmVudCBidXllciwgY29vcGVyYXRpdmUsICoqYW5kKiogdGhlIGluY29taW5nIG9wZXJhdG9yIHN1cHBsaWVkIGFzCmBuZXdfb3BlcmF0b3JgIOKAlCB0aGUgdGhyZWUgc2lnbmF0dXJlcyBgcmVhc3NpZ25fb3BlcmF0b3JgIHJlcXVpcmVzLgAAAAAeQnV5ZXJDb29wZXJhdGl2ZUFuZE5ld09wZXJhdG9yAAAAAAAAAAAAkkVpdGhlciB0aGUgYnV5ZXIgb3IgdGhlIGNvb3BlcmF0aXZlLCBhdXRoZW50aWNhdGluZyBhcyB0aGUgYHBheWVyYCBpdApwYXNzZXMgdG8gYGZ1bmRfYXJiaXRlcl9mZWVgLiBTdHJhbmdlcnMgYXJlIHJlZnVzZWQgd2l0aCBgRXJyb3I6Ok5vdEFQYXJ0eWAuAAAAAAASQnV5ZXJPckNvb3BlcmF0aXZlAAAAAAAAAAAARlRoZSBjb21taXRtZW50J3MgY29uZmlndXJlZCBgYXJiaXRlcmAgKGZyb20gYERhdGFLZXk6OkFyYml0ZXJDb25maWdgKS4AAAAAAAdBcmJpdGVyAA==",
        "AAAAAQAABABPbi1jaGFpbiBzdGF0ZSBmb3IgYSBzaW5nbGUgZXNjcm93IGNvbW1pdG1lbnQgaW5zdGFuY2UuCgoqKkZvb3RwcmludCBBdWRpdCAmIFN0b3JhZ2UgTmVjZXNzaXR5IEZpbmRpbmcqKjoKQSBjb21wcmVoZW5zaXZlIHJldmlldyBvZiBldmVyeSBmaWVsZCBpbiB0aGlzIHN0cnVjdCBjb25maXJtZWQgdGhhdCBhbGwgMzMKZmllbGRzIGFyZSBnZW51aW5lbHkgbmVjZXNzYXJ5IGluIG9uLWNoYWluIGluc3RhbmNlIHN0b3JhZ2UgYW5kIGNhbm5vdCBiZQptb3ZlZCBvZmYtY2hhaW4gb3IgZGVyaXZlZCBmcm9tIGV2ZW50czoKMS4gKipBdXRoICYgVG9rZW4gUm91dGluZyoqIChgYnV5ZXJgLCBgY29vcGVyYXRpdmVgLCBgd2FyZWhvdXNlX29wZXJhdG9yYCwgYHRva2VuYCk6CkVuZm9yY2VzIGByZXF1aXJlX2F1dGgoKWAgYW5kIHJvdXRlcyB0b2tlbiB0cmFuc2ZlcnMgYWNyb3NzIGV2ZXJ5IGxpZmVjeWNsZSBjYWxsLgoyLiAqKkZpbmFuY2lhbCBUZXJtcyAmIFNjaGVkdWxlcyoqIChgdG90YWxfYW1vdW50YCwgYGFkdmFuY2UxX2Jwc2AsIGBhZHZhbmNlMl9icHNgLApgY2xhaW1fd2luZG93X3NlY3NgLCBgcmVtYWluZGVyX3dpbmRvd19zZWNzYCwgYGRlbGl2ZXJ5X2RlYWRsaW5lYCwgYGNvbnRyYWN0ZWRfcXVhbnRpdHlgLApgZ3JhZGVfcHJpY2VfYnBzYCk6ClNtYXJ0IGNvbnRyYWN0cyBjYW5ub3QgcXVlcnkgaGlzdG9yaWNhbCBldmVudCBsb2dzOyBldmVyeSBndWFyZCwgZGVhZGxpbmUgY2hlY2ssCmFuZCBzZXR0bGVtZW50IHBheW91dCBlcXVhdGlvbiByZXF1aXJlcyB0aGVzZSBiYXNlbGluZSB0ZXJtcyBvbi1jaGFpbi4KMy4gKipTdGF0ZSAmIExpZmVjeWNsZSBGbGFncyoqIChgc3RhdHVzYCwgYGNyZWF0ZWRfYXRgLCBgYWR2YW5jZTFfZGVhZGxpbmVgLApgYWR2YW5jZTFfY2xhaW1lZGAsIGBhZHZhbmNlMV9leHBpcmVkYCwgYGFkdmFuY2UyX2RlYWRsaW5lYCwgYGFkdmFuY2UyX2NsYWltZWRgLApgYWR2YW5jZTJfZXhwaXJlZGAsIGByZW1haW5kZXJfZGVhZGxpbmVgLCBgcmVtYWluZGVyX2Z1bmRlAAAAAAAAAApDb21taXRtZW50AAAAAAAkAAAAP0Jhc2lzIHBvaW50cyAob2YgYHRvdGFsX2Ftb3VudGApIHJlbGVhc2VkIGF0IGxvY2staW4uIDAtMTBfMDAwLgAAAAAMYWR2YW5jZTFfYnBzAAAABAAAAJtgdHJ1ZWAgb25jZSBgY2xhaW1fYWR2YW5jZV8xYCBoYXMgdHJhbnNmZXJyZWQgdHJhbmNoZSAxIHRvIHRoZQpjb29wZXJhdGl2ZS4gUHJldmVudHMgZG91YmxlLWNsYWltOyBjb250cmlidXRlcyB0byBgc2V0dGxlYCdzCmBjbGFpbWVkX2J5X2Nvb3BgIGNhbGN1bGF0aW9uLgAAAAAQYWR2YW5jZTFfY2xhaW1lZAAAAAEAAACxMCA9IG5vdCB5ZXQgb3BlbmVkLiBPbmNlIGByZWxlYXNlX2FkdmFuY2VfMWAgcnVucywgdGhpcyBpcyBzZXQgdG8KdGhlIGxlZGdlciB0aW1lc3RhbXAgYWZ0ZXIgd2hpY2ggdGhlIGNvb3BlcmF0aXZlIGNhbiBubyBsb25nZXIKY2xhaW0gYW5kIHRoZSBidXllciBiZWNvbWVzIGVsaWdpYmxlIHRvIHJlY2xhaW0uAAAAAAAAEWFkdmFuY2UxX2RlYWRsaW5lAAAAAAAABgAAAMJgdHJ1ZWAgb25jZSBgcmVjbGFpbV9hZHZhbmNlXzFgIGhhcyByZXR1cm5lZCB0cmFuY2hlIDEgdG8gdGhlIGJ1eWVyLgpQcmV2ZW50cyBkb3VibGUtcmVjbGFpbS4gYGFkdmFuY2UxX2NsYWltZWQgfHwgYWR2YW5jZTFfZXhwaXJlZGAgaXMKdGhlICJyZXNvbHZlZCIgcHJlZGljYXRlIGBzZXR0bGVgIHJlcXVpcmVzIGJlZm9yZSBydW5uaW5nLgAAAAAAEGFkdmFuY2UxX2V4cGlyZWQAAAABAAAA8kJhc2lzIHBvaW50cyByZWxlYXNlZCBhdCB0aGUgbWlkLXNlYXNvbiBjaGVja3BvaW50LiAwLTEwXzAwMC4KYGFkdmFuY2UxX2JwcyArIGFkdmFuY2UyX2Jwc2AgbXVzdCBub3QgZXhjZWVkIDEwXzAwMCDigJQgZW5mb3JjZWQgYXQKYGluaXRpYWxpemVgLiBUb2dldGhlciB0aGVzZSB0d28gZGVmaW5lIHRoZSAqZGVwb3NpdCog4oCUIHRoZQpwb3J0aW9uIGBsb2NrYCBhY3R1YWxseSBlc2Nyb3dzOyBzZWUgbW9kdWxlIGRvY3MuAAAAAAAMYWR2YW5jZTJfYnBzAAAABAAAAHFgdHJ1ZWAgb25jZSBgY2xhaW1fYWR2YW5jZV8yYCBoYXMgdHJhbnNmZXJyZWQgdHJhbmNoZSAyIHRvIHRoZQpjb29wZXJhdGl2ZS4gU2FtZSBzZW1hbnRpY3MgYXMgYGFkdmFuY2UxX2NsYWltZWRgLgAAAAAAABBhZHZhbmNlMl9jbGFpbWVkAAAAAQAAAJkwID0gbm90IHlldCBvcGVuZWQuIFNldCBieSBgcmVsZWFzZV9hZHZhbmNlXzJgIHRvCmBsZWRnZXIudGltZXN0YW1wKCkgKyBjbGFpbV93aW5kb3dfc2Vjc2AuIFNhbWUgc2VudGluZWwgYW5kCmJvdW5kYXJ5IGNvbnZlbnRpb24gYXMgYGFkdmFuY2UxX2RlYWRsaW5lYC4AAAAAAAARYWR2YW5jZTJfZGVhZGxpbmUAAAAAAAAGAAAAamB0cnVlYCBvbmNlIGByZWNsYWltX2FkdmFuY2VfMmAgaGFzIHJldHVybmVkIHRyYW5jaGUgMiB0byB0aGUgYnV5ZXIuClNhbWUgc2VtYW50aWNzIGFzIGBhZHZhbmNlMV9leHBpcmVkYC4AAAAAABBhZHZhbmNlMl9leHBpcmVkAAAAAQAAAINBY2NvdW50IHRoYXQgZnVuZGVkIHRoZSBkZXBvc2l0IGFuZCByZWNlaXZlcyBzZXR0bGVtZW50IHNob3J0ZmFsbApyZWZ1bmRzLiBTZXQgYXQgYGluaXRpYWxpemVgLCByZXdyaXR0ZW4gb25seSBieSBgcmVhc3NpZ25fYnV5ZXJgLgAAAAAFYnV5ZXIAAAAAAAATAAADVEhvdyBsb25nIHRoZSBjb29wZXJhdGl2ZSBoYXMgdG8gY2xhaW0gYW4gYWR2YW5jZSBvbmNlIGl0IG9wZW5zLAppbiBzZWNvbmRzLiBTYW1lIHdpbmRvdyBmb3IgYm90aCB0cmFuY2hlcyDigJQgUFJEIGRvZXNuJ3QgY2FsbCBmb3IKZGlmZmVyZW50IHdpbmRvd3MgcGVyIHRyYW5jaGUsIHNvIG9uZSBzaGFyZWQgdmFsdWUgaXMgdGhlIHNpbXBsZXIKY2hvaWNlIHVudGlsIGEgcmVhc29uIHRvIHNwbGl0IHRoZW0gc2hvd3MgdXAuCgpCb3VuZGFyeSBjb252ZW50aW9uICgjMTExLCBwaW5uZWQgYnkgYHRlc3RzL2RlYWRsaW5lX2JvdW5kYXJ5LnJzYCk6CnRoZSBkZWFkbGluZSBpcyBgcmVsZWFzZSB0aW1lICsgY2xhaW1fd2luZG93X3NlY3NgLCBhbmQgKmNsYWltaW5nKiBpcwphbGxvd2VkIHVwIHRvICoqYW5kIGluY2x1ZGluZyoqIHRoYXQgaW5zdGFudCAoYHRpbWVzdGFtcCA+IGRlYWRsaW5lYAppcyB0aGUgcmVqZWN0aW9uIGd1YXJkKSB3aGlsZSAqcmVjbGFpbWluZyogaXMgYWxsb3dlZCBvbmx5ICoqc3RyaWN0bHkKYWZ0ZXIqKiBpdCAoYHRpbWVzdGFtcCA8PSBkZWFkbGluZWAgaXMgdGhlIHJlamVjdGlvbiBndWFyZCkuIFRoZSB0d28KZ3VhcmRzIGFyZSBleGFjdCBjb21wbGVtZW50cywgc28gZXZlcnkgbGVkZ2VyIHRpbWVzdGFtcCBiZWxvbmdzIHRvCmV4YWN0bHkgb25lIHBhcnR5LiBDb25zZXF1ZW5jZSB3b3J0aCBrbm93aW5nOiB0aGUgY29vcGVyYXRpdmUncwplZmZlY3RpdmUgd2luZG93IHNwYW5zIGBjbGFpbV93aW5kb3dfc2VjcyArIDFgIGRpc3RpbmN0IHRpbWVzdGFtcHMKKHRoZSBvcGVuaW5nIG9uZSBhbmQgdGhlIGRlYWRsaW5lIG9uZSksIG5vdCBgY2xhaW1fd2luZG93X3NlY3NgLgAAABFjbGFpbV93aW5kb3dfc2VjcwAAAAAAAAYAAADDVGhlIHF1YW50aXR5IChjYWxsZXItZGVmaW5lZCB1bml0LCBlLmcuIGtnKSB0aGUgYnV5ZXIgaXMKY29udHJhY3RpbmcgZm9yLiBTZXQgYXQgYGluaXRpYWxpemVgLCBuZXZlciBjaGFuZ2VzLiBUaGUKZGVub21pbmF0b3IgZm9yIGBjb25maXJtX2RlbGl2ZXJ5YCdzIHByb3BvcnRpb25hbCBzaG9ydGZhbGwKYWRqdXN0bWVudCAoUFJEIMKnNykuAAAAABNjb250cmFjdGVkX3F1YW50aXR5AAAAAAQAAAB3QWdyaWN1bHR1cmFsIGNvb3BlcmF0aXZlIOKAlCByZWNlaXZlcyBhZHZhbmNlIHBheW91dHMgYW5kIHRoZSBmaW5hbApzZXR0bGVtZW50IGFtb3VudCBhdCBgc2V0dGxlYC4gU2V0IGF0IGBpbml0aWFsaXplYC4AAAAAC2Nvb3BlcmF0aXZlAAAAABMAAACUTGVkZ2VyIHRpbWVzdGFtcCB3aGVuIGBpbml0aWFsaXplYCByYW4uIEJhc2UgZm9yIGBkZWxpdmVyeV9kZWFkbGluZWAuCjAgaXMgbmV2ZXIgYSByZWFsIHZhbHVlIOKAlCB0aGUgbmV0d29yaydzIGxlZGdlciB0aW1lc3RhbXAgaXMgYWx3YXlzCnBvc2l0aXZlLgAAAApjcmVhdGVkX2F0AAAAAAAGAAAAvVNldCBieSBgY29uZmlybV9kZWxpdmVyeWAuIDAgdW50aWwgdGhlbiAoYWxzbyBhIGxlZ2l0aW1hdGUgcmVhbAp2YWx1ZSDigJQgdG90YWwgY3JvcCBmYWlsdXJlIOKAlCBidXQgbm90aGluZyByZWFkcyB0aGlzIGZpZWxkIGJlZm9yZQpgU3RhdHVzOjpEZWxpdmVyZWRgLCBzbyBubyBzZXBhcmF0ZSBzZW50aW5lbCBpcyBuZWVkZWQpLgAAAAAAABJkZWxpdmVyZWRfcXVhbnRpdHkAAAAAAAQAAAPJQWJzb2x1dGUgZGVhZGxpbmUgKGBjcmVhdGVkX2F0ICsgZGVsaXZlcnlfd2luZG93X3NlY3NgKSwgY29tcHV0ZWQKb25jZSBhdCBgaW5pdGlhbGl6ZWAg4oCUIHVubGlrZSB0aGUgdHJhbmNoZS9yZW1haW5kZXIgZGVhZGxpbmVzLAp0aGlzIG9uZSBkb2Vzbid0IGRlcGVuZCBvbiBzb21lIG90aGVyIGNhbGwgaGFwcGVuaW5nIGZpcnN0LCBzbwp0aGVyZSdzIG5vICIwID0gdW5zZXQiIHN0YXRlIGZvciBpdC4KCioqVGhlIGRlbGl2ZXJ5IHdpbmRvdyBzdGFydHMgYXQgYGluaXRpYWxpemVgLCBub3QgYXQgYGxvY2tgKio6IGl0IGlzCnRoZSBjb29wZXJhdGl2ZSdzIHRpbWUgdG8gcmVhY2ggYERlbGl2ZXJlZGAsIGFuY2hvcmVkIHRvIHRoZSBtb21lbnQKdGhlIGRlYWwgd2FzIGNyZWF0ZWQgKGBjcmVhdGVkX2F0YCksIGFuZCBpdCBpcyB0aGVyZWZvcmUgYWxyZWFkeQp0aWNraW5nIHdoaWxlIHRoZSBjb21taXRtZW50IHNpdHMgaW4gYERyYWZ0YC4gVGhhdCBpcyBkZWxpYmVyYXRlIOKAlAp0aGUgd2luZG93IGlzIHRoZSBidXllcidzIHByb3RlY3Rpb24gYWdhaW5zdCBhIGNvb3BlcmF0aXZlIHRoYXQKbmV2ZXIgZGVsaXZlcnMsIGFuZCByZS1hbmNob3JpbmcgaXQgYXQgYGxvY2tgIHdvdWxkIGxldCBhIGJ1eWVyCmV4dGVuZCBpdCBieSBzaW1wbHkgbG9ja2luZyBsYXRlLiBUaGUgY29tcGxlbWVudGFyeSBndWFyZCBpcyBvbiB0aGUKb3RoZXIgc2lkZSBvZiB0aGF0IHRyYWRlLW9mZiAoIzI3Nyk6IGBsb2NrYCByZWZ1c2VzIG9uY2UKYG5vdyA+IGRlbGl2ZXJ5X2RlYWRsaW5lYCB3aXRoCltgRXJyb3I6OkxvY2tBZnRlckRlbGl2ZXJ5RGVhZGxpbmVgXSwgc28gYSBidXllciBjYW4gbmV2ZXIgbG9jayBpbnRvCmEgd2luZG93IHRoYXQgaGFzIGFscmVhZHkgY2xvc2VkIGFuZCBpbW1lZGlhdGVseSBmb3JmZWl0IHRoZQpjb29wZXJhdGl2ZSdzIHBvc2l0aW9uIHZpYSBgcmVjbGFpbV9vbl9ub25kZWxpdmVyeWAuAAAAAAAAEWRlbGl2ZXJ5X2RlYWRsaW5lAAAAAAAABgAAASFOdW1iZXIgb2YgbGFwc2VkIGRpc3B1dGUgd2luZG93cyBhY2N1bXVsYXRlZCBzbyBmYXIuIGBmbGFnX2Rpc3B1dGVgCnJlZnVzZXMgb25jZSB0aGlzIHJlYWNoZXMgYE1BWF9ESVNQVVRFX0ZMQUdTYC4gT25seQpgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCBsYXBzYWxzIGluY3JlbWVudCBpdDsgYHJlc29sdmVfZGlzcHV0ZWAKKHVuYW5pbW91cyBjb25zZW50KSBkb2VzIG5vdCDigJQgZ29vZC1mYWl0aCByZXNvbHV0aW9uIHNob3VsZCBub3QKc2hvcnRlbiB0aGUgd2luZG93IGZvciBmdXR1cmUgZGlzcHV0ZXMuAAAAAAAADWRpc3B1dGVfY291bnQAAAAAAAAEAAAA3jAgd2hlbmV2ZXIgYHN0YXR1c2AgaXNuJ3QgYERpc3B1dGVkYC4gUmV1c2VzIGByZW1haW5kZXJfd2luZG93X3NlY3NgCmFzIHRoZSB3aW5kb3cgbGVuZ3RoLCBzYW1lIHJlYXNvbmluZyBhcyBgZnhfc2hvcnRmYWxsX2RlYWRsaW5lYAphYm92ZSDigJQgc2VlIGBmbGFnX2Rpc3B1dGVgJ3MgZG9jIGNvbW1lbnQgZm9yIHdoeSBhIGRpc3B1dGUgZnJlZXplCm5lZWRzIGEgYm91bmQgYXQgYWxsLgAAAAAAEGRpc3B1dGVfZGVhZGxpbmUAAAAGAAACAVNldCBieSBgZmxhZ19kaXNwdXRlYCwgdGhlIHN0YXR1cyB0byByZXN0b3JlIG9uIGByZXNvbHZlX2Rpc3B1dGVgCm9yIGBleHBpcmVfZGlzcHV0ZV93aW5kb3dgLiBgU3RhdHVzOjpEcmFmdGAgd2hlbmV2ZXIgYHN0YXR1c2AKaXNuJ3QgYERpc3B1dGVkYCDigJQgYSBzYWZlICJ1bnNldCIgc2VudGluZWwsIG5vdCBhIHJlYWwgcG9zc2libGUKdmFsdWUsIHNpbmNlIGBmbGFnX2Rpc3B1dGVgIG5ldmVyIGFjY2VwdHMgYERyYWZ0YCBhcyBhIHN0YXR1cyB0bwpkaXNwdXRlICpmcm9tKi4gKE5vdCBgT3B0aW9uPFN0YXR1cz5gOiB0aGUgYGNvbnRyYWN0dHlwZWAgbWFjcm8ncwpnZW5lcmF0ZWQgYFNjVmFsYCBjb252ZXJzaW9uIGRvZXNuJ3Qgc2F0aXNmeSB0aGUgYmxhbmtldCBgT3B0aW9uYAppbXBsIGZvciBhIHVuaXQtdmFyaWFudC1vbmx5IGVudW0gbGlrZSBgU3RhdHVzYCwgdW5saWtlIGEgc3RydWN0CnN1Y2ggYXMgYE9yYWNsZUNvbmZpZ2Ag4oCUIGNvbmZpcm1lZCBieSB0cnlpbmcgaXQgZmlyc3QuKQAAAAAAABJkaXNwdXRlX3ByZV9zdGF0dXMAAAAAB9AAAAAGU3RhdHVzAAAAAAEvYG9yYWNsZV9jb25maWcuZGVub21pbmF0ZWRfYW1vdW50YCwgYWRqdXN0ZWQgYnkgYHNldHRsZW1lbnRfYnBzYAphbmQgY29udmVydGVkIHRvIHRoZSBzZXR0bGVtZW50IHRva2VuIGF0IHRoZSBmcmVzaCByYXRlCmByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgcmVhZC4gMCB1bnRpbCByZXNvbHZlZCAoYWxzbyB3aGF0IGl0J2QgYmUKZm9yIGEgdG90YWwgd3JpdGUtb2ZmLCB3aGljaCBpcyB3aHkgYGZ4X3Jlc29sdmVkYCBpcyB0aGUgYWN0dWFsCiJoYXMgdGhpcyBydW4iIHNpZ25hbCwgbm90IHRoaXMgZmllbGQgYmVpbmcgbm9uemVybykuAAAAABFmeF9hZGp1c3RlZF90b3RhbAAAAAAAAAsAAAIiU2V0IGJ5IGByZWZyZXNoX2Z4X3F1b3RlX3N0YXR1c2AgKCMxKTogdGhlIG1vc3QgcmVjZW50IG9yYWNsZS1mcmVzaG5lc3MKcHJvYmUgZm91bmQgYSBxdW90ZSBvbGRlciB0aGFuIGBvcmFjbGVfY29uZmlnLm1heF9hZ2Vfc2Vjc2AsIGkuZS4KYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBpcyBjdXJyZW50bHkgYmxvY2tlZCBvbiBSZWZsZWN0b3IgcHVibGlzaGluZyBhCmZyZXNoIG9uZS4gQ2xlYXJlZCBieSB0aGUgbmV4dCBwcm9iZSB0aGF0IGZpbmRzIGEgZnJlc2ggcXVvdGUgKGFuZCBieQphIHN1Y2Nlc3NmdWwgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCwgc28gaXQgY2FuIG5ldmVyIGxpbmdlciBvbmNlIHRoZQpvbmUtdGltZSByZXNvbHV0aW9uIGhhcyBydW4pLiAqKkluZm9ybWF0aW9uYWwgb25seSoqIOKAlCBubyBndWFyZCByZWFkcwppdDsgc2VlIGByZWZyZXNoX2Z4X3F1b3RlX3N0YXR1c2AncyBkb2MgY29tbWVudCBmb3Igd2h5IHRoaXMgaXMgYQpmbGFnIGFsb25nc2lkZSBgZnhfcmVzb2x2ZWRgIHJhdGhlciB0aGFuIGEgZGlzdGluY3QgYFN0YXR1c2AuAAAAAAAOZnhfcXVvdGVfc3RhbGUAAAAAAAEAAAGNVGhlIHByaWNlIGFuZCB0aW1lc3RhbXAgb2YgdGhlIFJlZmxlY3RvciBxdW90ZSByZWNvcmRlZCBhdApgY29uZmlybV9kZWxpdmVyeWAg4oCUIGlmIGFuIG9yYWNsZSBpcyBjb25maWd1cmVkLCBgcmVzb2x2ZV9meF9zaG9ydGZhbGxgCnVzZXMgdGhpcyByZWNvcmRlZCBzbmFwc2hvdCBpbnN0ZWFkIG9mIHJlYWRpbmcgYSBsaXZlIHF1b3RlLCBmaXhpbmcKdGhlIHJhdGUgYXQgdGhlIG1vbWVudCB0aGUgZGVsaXZlcnkgd2FzIGF0dGVzdGVkIChQUkQgwqc0LjIgb3B0aW9uIChiKQpmaXJzdC1jYWxsZXIgZml4KS4gU2V0IG9ubHkgd2hlbiBgY29uZmlybV9kZWxpdmVyeWAgcnVucyB3aXRoIGFuCm9yYWNsZSBjb25maWd1cmVkOyB6ZXJvLXZhbHVlZCB3aGVuIG5vIG9yYWNsZSB3YXMgaW4gZWZmZWN0LgAAAAAAABFmeF9yZWNvcmRlZF9wcmljZQAAAAAAAAsAAAAAAAAAFWZ4X3JlY29yZGVkX3RpbWVzdGFtcAAAAAAAAAYAAADbU2V0IGJ5IGByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAsIG9ubHkgbWVhbmluZ2Z1bCB3aGVuIGBvcmFjbGVfY29uZmlnYAppcyBgU29tZWAuIGBzZXR0bGVgIHVzZXMgdGhpcyBpbnN0ZWFkIG9mIHJlLWRlcml2aW5nIGZyb20KYHRvdGFsX2Ftb3VudGAgd2hlbmV2ZXIgYW4gb3JhY2xlIGlzIGNvbmZpZ3VyZWQg4oCUIHNlZQpgcmVzb2x2ZV9meF9zaG9ydGZhbGxgJ3MgZG9jIGNvbW1lbnQuAAAAAAtmeF9yZXNvbHZlZAAAAAABAAAAwkhvdyBtdWNoIG1vcmUgdGhlIGJ1eWVyIG93ZXMgYmV5b25kIHdoYXQncyBhbHJlYWR5IGVzY3Jvd2VkLCBwZXIKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCdzIGNvbXBhcmlzb24uIDAgbWVhbnMgbm8gdG9wLXVwIG5lZWRlZCDigJQKYHNldHRsZWAgY2FuIHJ1biB3aXRob3V0IHdhaXRpbmcgb24gYGZ1bmRfZnhfc2hvcnRmYWxsYCBhdCBhbGwuAAAAAAATZnhfc2hvcnRmYWxsX2Ftb3VudAAAAAALAAAA9TAgaWYgYGZ4X3Nob3J0ZmFsbF9hbW91bnRgIGlzIDAgKG5vIGRlYWRsaW5lIG5lZWRlZCkuIFJldXNlcwpgcmVtYWluZGVyX3dpbmRvd19zZWNzYCBhcyB0aGUgd2luZG93IGxlbmd0aCByYXRoZXIgdGhhbiBhZGRpbmcKeWV0IGFub3RoZXIgYGluaXRpYWxpemVgIHBhcmFtZXRlciBmb3IgYSBzZWNvbmQgZGVhZGxpbmUgc2VydmluZwp0aGUgc2FtZSAiZ2l2ZSB0aGUgYnV5ZXIgYSBmYWlyIGNoYW5jZSB0byBhY3QiIHB1cnBvc2UuAAAAAAAAFWZ4X3Nob3J0ZmFsbF9kZWFkbGluZQAAAAAAAAYAAAE/YHRydWVgIG9uY2UgYGZ1bmRfZnhfc2hvcnRmYWxsYCBoYXMgcGFpZCB0aGUgY29tcHV0ZWQgdG9wLXVwLCBvcgpzZXQgaW1tZWRpYXRlbHkgYnkgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCB3aGVuIG5vIHNob3J0ZmFsbCBleGlzdHMKKGBmeF9zaG9ydGZhbGxfYW1vdW50ID09IDBgKS4gVGhlIHNlbnRpbmVsIHRoYXQgYHNldHRsZWAgY2hlY2tzIHdoZW4KYW4gb3JhY2xlIGlzIGNvbmZpZ3VyZWQg4oCUIGl0IHJlZnVzZXMgd2l0aCBgRnhTaG9ydGZhbGxVbmZ1bmRlZGAKd2hpbGUgdGhpcyBpcyBgZmFsc2VgIGFuZCBgZnhfc2hvcnRmYWxsX2Ftb3VudCA+IDBgLgAAAAATZnhfc2hvcnRmYWxsX2Z1bmRlZAAAAAABAAAAXFNldCBieSBgY29uZmlybV9kZWxpdmVyeWAg4oCUIHdoaWNoIGBncmFkZV9wcmljZV9icHNgIGVudHJ5IHRoZQp3YXJlaG91c2Ugb3BlcmF0b3IgYXR0ZXN0ZWQuAAAAC2dyYWRlX2luZGV4AAAAAAQAAAHJUHJlLWFncmVlZCBncmFkZSAtPiBwcmljZS1tdWx0aXBsaWVyIHRhYmxlLCBpbiBiYXNpcyBwb2ludHMgb2YKYHRvdGFsX2Ftb3VudGAncyBpbXBsaWVkIHVuaXQgcHJpY2UgKDEwXzAwMCA9IGZ1bGwgcHJpY2UpLCBzZXQgYXQKYGluaXRpYWxpemVgIGFuZCBuZXZlciBjaGFuZ2VkIOKAlCAicHJlLWFncmVlZCwiIHBlciB0aGUgUFJELCBtZWFucwphZ3JlZWQgYmVmb3JlIGRlbGl2ZXJ5LCBub3QgZGVjaWRlZCBhdCBzZXR0bGVtZW50IHRpbWUuIE9yZGVyZWQgYnkKdGhlIGNhbGxlcjsgYGNvbmZpcm1fZGVsaXZlcnlgJ3MgYGdyYWRlX2luZGV4YCBzZWxlY3RzIGFuIGVudHJ5LgpFYWNoIGVudHJ5IG11c3QgYmUgPD0gMTBfMDAwIChhIGdyYWRlIGNhbid0IGJlIHdvcnRoIG1vcmUgdGhhbiB0aGUKZnVsbCBhZ3JlZWQgdW5pdCBwcmljZSkgYW5kIHRoZXJlIG11c3QgYmUgYXQgbGVhc3Qgb25lIGVudHJ5LgAAAAAAAA9ncmFkZV9wcmljZV9icHMAAAAD6gAAAAQAAAGaU2V0IGJ5IGByZWFkeV9mb3JfZGVsaXZlcnlgIHdoZW4gdGhlIHJlbWFpbmRlciBpcyBub24temVybyBhbmQgYnkKYGZ1bmRfcmVtYWluZGVyYCBvbmNlIHRoZSBidXllcidzIHNlY29uZCBkZXBvc2l0IGxhbmRzLiAqKkFsc28gc2V0IGJ5CmByZWFkeV9mb3JfZGVsaXZlcnlgIGl0c2VsZiB3aGVuIHRoZSByZW1haW5kZXIgaXMgemVybyoqICgjMjc1KTogYQpkZXBvc2l0IGNvdmVyaW5nIGFsbCBvZiBgdG90YWxfYW1vdW50YCAoYWR2YW5jZSBicHMgc3VtbWluZyB0byAxMCAwMDApCmxlYXZlcyBub3RoaW5nIHRvIGZ1bmQsIHNvIHRoZSB3aW5kb3cgb3BlbnMgYWxyZWFkeSBzYXRpc2ZpZWQgYW5kIHRoZQpidXllciBjYW4ndCBiZSBkZWZhdWx0ZWQgZm9yIHNraXBwaW5nIGEgY2FsbCB0aGF0IG1vdmVzIG5vIHRva2Vucy4AAAAAABJyZW1haW5kZXJfZGVhZGxpbmUAAAAAAAYAAADsYHRydWVgIG9uY2UgYGZ1bmRfcmVtYWluZGVyYCBoYXMgdHJhbnNmZXJyZWQgdGhlIHNlY29uZC1waGFzZSBwYXltZW50CmludG8gZXNjcm93LiBHdWFyZHMgYGNvbmZpcm1fZGVsaXZlcnlgIChkZWxpdmVyeSBjYW5ub3QgYmUgY29uZmlybWVkCmJlZm9yZSB0aGUgYnV5ZXIgaGFzIGZ1bmRlZCkgYW5kIGBleHBpcmVfcmVtYWluZGVyX3dpbmRvd2AgKGNhbm5vdApkZWZhdWx0IHdoaWxlIGFscmVhZHkgZnVuZGVkKS4AAAAQcmVtYWluZGVyX2Z1bmRlZAAAAAEAAACsSG93IGxvbmcgdGhlIGJ1eWVyIGhhcyB0byBmdW5kIHRoZSByZW1haW5kZXIgb25jZQpgcmVhZHlfZm9yX2RlbGl2ZXJ5YCBvcGVucyB0aGUgd2luZG93LiBJbmRlcGVuZGVudCBvZgpgY2xhaW1fd2luZG93X3NlY3NgIOKAlCB0aGlzIGlzIGEgcGF5bWVudCBkZWFkbGluZSwgbm90IGEgY2xhaW0gb25lLgAAABVyZW1haW5kZXJfd2luZG93X3NlY3MAAAAAAAAGAAABXlNldCBieSBgY29uZmlybV9kZWxpdmVyeWA6IHRoZSBjb21iaW5lZCBxdWFudGl0eSB4IGdyYWRlCm11bHRpcGxpZXIsIGluIGJhc2lzIHBvaW50cyBvZiBgdG90YWxfYW1vdW50YCwgdGhhdCBgc2V0dGxlYCBwYXlzCm91dCBhZ2FpbnN0LiBgbWluKGRlbGl2ZXJlZF9xdWFudGl0eSwgY29udHJhY3RlZF9xdWFudGl0eSkgLwpjb250cmFjdGVkX3F1YW50aXR5ICogZ3JhZGVfcHJpY2VfYnBzW2dyYWRlX2luZGV4XWAg4oCUIGNhcHBlZCBhdAoxMF8wMDAgYnkgY29uc3RydWN0aW9uIChvdmVyLWRlbGl2ZXJ5IGlzbid0IHBhaWQgZXh0cmEgaW4gdjE7IHNlZQpgY29uZmlybV9kZWxpdmVyeWAncyBkb2MgY29tbWVudCkuAAAAAAAOc2V0dGxlbWVudF9icHMAAAAAAAQAAABsQ3VycmVudCBsaWZlY3ljbGUgc3RhdGUuIFVwZGF0ZWQgZXhjbHVzaXZlbHkgdGhyb3VnaCBgc2V0X3N0YXR1c2AsCndoaWNoIGFsc28gZW1pdHMgYSBgU3RhdHVzQ2hhbmdlZGAgZXZlbnQuAAAABnN0YXR1cwAAAAAH0AAAAAZTdGF0dXMAAAAAAFdTQUMgb3IgbmF0aXZlLVhMTSB0b2tlbiBjb250cmFjdCB1c2VkIGZvciBhbGwgaW4tZXNjcm93IHRyYW5zZmVycy4KU2V0IGF0IGBpbml0aWFsaXplYC4AAAAABXRva2VuAAAAAAAAEwAAAPtGdWxsIGZhY2UgdmFsdWUgb2YgdGhlIGRlYWwgaW4gdGhlIHNldHRsZW1lbnQgdG9rZW4ncyBzbWFsbGVzdCB1bml0CihlLmcuIHN0cm9vcHMgZm9yIFhMTSkuIFRoZSBkZXBvc2l0IGBsb2NrYCBlc2Nyb3dzIGlzCmAoYWR2YW5jZTFfYnBzICsgYWR2YW5jZTJfYnBzKSAqIHRvdGFsX2Ftb3VudCAvIDEwXzAwMGA7IHRoZQpyZW1haW5kZXIgaXMgZnVuZGVkIGxhdGVyIHZpYSBgZnVuZF9yZW1haW5kZXJgLiBTZXQgYXQgYGluaXRpYWxpemVgLgAAAAAMdG90YWxfYW1vdW50AAAACwAAAFhBdHRlc3RzIGNyb3AgcHJvZ3Jlc3MgdmlhIGBtYXJrX2NoZWNrcG9pbnRgIGFuZCBgY29uZmlybV9kZWxpdmVyeWAuClNldCBhdCBgaW5pdGlhbGl6ZWAuAAAAEndhcmVob3VzZV9vcGVyYXRvcgAAAAAAEw==",
        "AAAAAQAAAQxBIGxpdmUgcmF0ZSByZWFkIGZyb20gdGhlIGNvbmZpZ3VyZWQgUmVmbGVjdG9yIG9yYWNsZSwgcmV0dXJuZWQgYnkKYG9yYWNsZV9yYXRlYC4gTWlycm9ycyBSZWZsZWN0b3IncyBvd24gYFByaWNlRGF0YWAgc2hhcGUgKHNlZQpgcmVmbGVjdG9yLnJzYCkgcmF0aGVyIHRoYW4gcmV1c2luZyB0aGF0IHR5cGUgZGlyZWN0bHksIHNpbmNlIHRoaXMgaXMKdGhpcyBjb250cmFjdCdzIG93biBwdWJsaWMgaW50ZXJmYWNlLCBub3QgYSByZS1leHBvcnQgb2YgUmVmbGVjdG9yJ3MuAAAAAAAAAApPcmFjbGVSYXRlAAAAAAACAAABXmBwcmljZSAvIDEwXmRlY2ltYWxzYCBpcyB0aGUgYWN0dWFsIHJhdGUsIHdoZXJlIGBkZWNpbWFsc2AgY29tZXMKZnJvbSB0aGUgb3JhY2xlIGNvbnRyYWN0J3Mgb3duIGBkZWNpbWFscygpYCAoMTQsIGZvciBSZWZsZWN0b3IncwpmaWF0IGV4Y2hhbmdlIHJhdGUgb3JhY2xlIGFzIG9mIHRoaXMgd3JpdGluZykg4oCUIG5vdCBkdXBsaWNhdGVkCmludG8gYE9yYWNsZUNvbmZpZ2AsIHNpbmNlIGl0J3MgYSBwcm9wZXJ0eSBvZiB0aGUgb3JhY2xlLCBub3Qgb2YKdGhpcyBjb21taXRtZW50LCBhbmQgY2FsbGVycyBjYW4gcmVhZCBpdCBkaXJlY3RseSBvZmYgdGhlIG9yYWNsZQpjb250cmFjdCBpZiB0aGV5IG5lZWQgaXQuAAAAAAAFcHJpY2UAAAAAAAALAAAAvlRoZSBsZWRnZXIgdGltZXN0YW1wIHRoZSBvcmFjbGUgcmVjb3JkZWQgdGhpcyBxdW90ZSBhdCDigJQgYWxyZWFkeQpjaGVja2VkIGFnYWluc3QgYG1heF9hZ2Vfc2Vjc2AgYnkgdGhlIHRpbWUgdGhpcyBpcyByZXR1cm5lZCwgYnV0CnN1cmZhY2VkIGFueXdheSBzbyBhIGNhbGxlciBjYW4gZGlzcGxheSAiYXMgb2YiIGZyZXNobmVzcy4AAAAAAAl0aW1lc3RhbXAAAAAAAAAG",
        "AAAABQAAAJRFbWl0dGVkIGJ5IGByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgYWZ0ZXIgdGhlIEZYIHNob3J0ZmFsbCBhbW91bnQgaXMgY29tcHV0ZWQgKCMyMTApLgpgZGVhZGxpbmVgIGlzIDAgd2hlbiBgc2hvcnRmYWxsYCBpcyAwIChubyB0b3AtdXAgd2luZG93IG5lZWRlZCkuAAAAAAAAAApGeFJlc29sdmVkAAAAAAABAAAAC2Z4X3Jlc29sdmVkAAAAAAUAAAAAAAAABHJhdGUAAAALAAAAAAAAAAAAAAAOcmF0ZV90aW1lc3RhbXAAAAAAAAYAAAAAAAAAAAAAABFmeF9hZGp1c3RlZF90b3RhbAAAAAAAAAsAAAAAAAAAAAAAAAlzaG9ydGZhbGwAAAAAAAALAAAAAAAAAAAAAAAIZGVhZGxpbmUAAAAGAAAAAAAAAAI=",
        "AAAAAQAAAEhPbmUgYWR2YW5jZSB0cmFuY2hlJ3MgY2xhaW0gc3RhdGUuIGBkZWFkbGluZSA9PSAwYCBtZWFucyBub3Qgb3BlbmVkIHlldC4AAAAAAAAAC1RyYW5jaGVWaWV3AAAAAAMAAAAAAAAAB2NsYWltZWQAAAAAAQAAAAAAAAAIZGVhZGxpbmUAAAAGAAAAAAAAAAdleHBpcmVkAAAAAAE=",
        "AAAAAQAAAL5QUkQgwqc0LjIgb3B0aW9uIChiKSdzIEZYLXJlc29sdXRpb24gc3RhdGUuIEFsbCBmaWVsZHMgYXJlIHplcm8vZmFsc2UgZm9yIGEKY29tbWl0bWVudCBpbml0aWFsaXplZCB3aXRob3V0IGFuIGBvcmFjbGVfY29uZmlnYDsgYGNvbmZpZ3VyZWRgIHRlbGxzIHRoZQp0d28gYXBhcnQgd2l0aG91dCBhIHNlY29uZCBzdG9yYWdlIHJlYWQuAAAAAAAAAAAADENvbW1pdG1lbnRGeAAAAAcAAAAAAAAADmFkanVzdGVkX3RvdGFsAAAAAAALAAAAAAAAAApjb25maWd1cmVkAAAAAAABAAAAAAAAAAtxdW90ZV9zdGFsZQAAAAABAAAAAAAAAAhyZXNvbHZlZAAAAAEAAAAAAAAAEHNob3J0ZmFsbF9hbW91bnQAAAALAAAAAAAAABJzaG9ydGZhbGxfZGVhZGxpbmUAAAAAAAYAAAAAAAAAEHNob3J0ZmFsbF9mdW5kZWQAAAAB",
        "AAAAAQAAATJXaGljaCBSZWZsZWN0b3Igb3JhY2xlIGluc3RhbmNlIGFuZCBhc3NldCBgb3JhY2xlX3JhdGVgIGFuZApgcmVzb2x2ZV9meF9zaG9ydGZhbGxgIHJlYWQgZnJvbSwgaG93IG9sZCBhIHF1b3RlIHRoZXknbGwgYWNjZXB0LCBhbmQKd2hhdCB0aGUgZGVhbCBpcyBhY3R1YWxseSB3b3J0aCBpbiB0aGF0IGN1cnJlbmN5LiBFeGFjdGx5IG9uZSBhc3NldApmaWVsZCBzZWxlY3RzIHRoZSBmZWVkLiBBIGxlZ2FjeSBtYXAgd2l0aCBvbmx5IGBwcmljZV9hc3NldGAgc3RpbGwKZGVjb2RlcyBhcyBhIHN5bWJvbCBxdW90ZSBvbiBQcm90b2NvbCAzMC4AAAAAAAAAAAAMT3JhY2xlQ29uZmlnAAAABQAABABUaGUgZGVhbCdzIHRydWUgdmFsdWUgaW4gdGhlIHNlbGVjdGVkIGFzc2V0LCBpbiB0aGUgc2FtZSAic21hbGxlc3QKdW5pdCwgNyBkZWNpbWFsIHBsYWNlcyIgY29udmVudGlvbiBgdG90YWxfYW1vdW50YCBhbHJlYWR5IHVzZXMKZm9yIHRoZSBzZXR0bGVtZW50IHRva2VuIChzbyBlLmcuIDEgTkdOID09IDEwXzAwMF8wMDAgdW5pdHMgaGVyZSwKbWF0Y2hpbmcgaG93IDEgWExNID09IDEwXzAwMF8wMDAgc3Ryb29wcykg4oCUICoqbm90KiogdGhlIHNhbWUKbnVtYmVyIGFzIGB0b3RhbF9hbW91bnRgLCB3aGljaCBpcyBgZGVub21pbmF0ZWRfYW1vdW50YCdzIHZhbHVlCiphdCB3aGF0ZXZlciByYXRlIGhhcHBlbmVkIHRvIGhvbGQgd2hlbiB0aGUgZGVhbCB3YXMgZnVuZGVkKi4KYHJlc29sdmVfZnhfc2hvcnRmYWxsYCByZXByaWNlcyB0aGlzIGF0IGEgZnJlc2ggcmF0ZTsgdGhlIGdhcApiZXR3ZWVuIHRoYXQgYW5kIHdoYXQncyBhY3R1YWxseSBlc2Nyb3dlZCBpcyBQUkQgwqc0LjIncyBGWCByaXNrLAptYWtlIGNvbmNyZXRlLiBUaGlzIGZpZWxkIGFsd2F5cyB1c2VzIHRoZSA3LWRlY2ltYWwgY29udmVudGlvbjsKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjb252ZXJ0cyB0aGUgcmVzdWx0IHRvIHRoZSBzZXR0bGVtZW50IHRva2VuJ3MKb3duIGBkZWNpbWFscygpYCAod2hpY2ggaXMgbm90IG5lY2Vzc2FyaWx5IDcg4oCUIHNlZSAjMjU4KSBiZWZvcmUKY29tcGFyaW5nIGl0IHdpdGggdGhlIGVzY3Jvd2VkIGJhbGFuY2UuIFNlZSB0aGF0IGZ1bmN0aW9uJ3MgZG9jCmNvbW1lbnQgZm9yIHRoZSB3b3JrZWQgZXhhbXBsZS4KCioqTm90KiogdGhlIG9yYWNsZSdzIGBkZWNpbWFscygpYCDigJQgdGhhdCBpcyBhIHByb3BlcnR5IG9mIHRoZQpvcmFjbGUsIHJlYWQgbGl2ZSBhdCBzZXR0bGVtZW50IGFuZCBhc3N1bWVkIGltbXV0YWJsZSAoc2VlCmBkb2NzL3JlZmxlY3Rvci1kZWNpbWFscy1hc3N1bXB0aW9uLm1kYCwgaXNzdWUgIzYzKTsgdGhpcyBmaWVsZCBpcwp0aGUgZGVhbCdzIHZhbHVlIGluIHRoZSBzAAAAEmRlbm9taW5hdGVkX2Ftb3VudAAAAAAACwAAAHVNYXhpbXVtIGFnZSwgaW4gc2Vjb25kcywgYSBxdW90ZSBtYXkgaGF2ZSBhbmQgc3RpbGwgYmUgYWNjZXB0ZWQg4oCUClBSRCDCpzE2LjMncyBvcmFjbGUgc3RhbGVuZXNzIGJvdW5kLiBNdXN0IGJlID4gMC4AAAAAAAAMbWF4X2FnZV9zZWNzAAAABgAAAKtUaGUgUmVmbGVjdG9yIG9yYWNsZSBjb250cmFjdCB0byBjYWxsIOKAlCBlLmcuIHRoZSB0ZXN0bmV0CiJGaWF0IGV4Y2hhbmdlIHJhdGVzIiBpbnN0YW5jZSwgYENDU1NPSFRCTDNMRVdVQ0JCRUI1TkpGQzJPS0ZSQzc0T1dFSUpJWkxSSkJHQUFVNFZNVTVOVjRXYAooc2VlIGByZWZsZWN0b3IucnNgKS4AAAAAD29yYWNsZV9jb250cmFjdAAAAAATAAAAPkZpYXQvQ0VYIGZlZWQsIGUuZy4gYE90aGVyKEVVUilgLiBMZWF2ZSB1bnNldCBmb3IgYSBERVggcXVvdGUuAAAAAAALcHJpY2VfYXNzZXQAAAAD6AAAABEAAAAuREVYIGZlZWQsIHF1b3RlZCBhcyBgU3RlbGxhcih0b2tlbl9jb250cmFjdClgLgAAAAAADXN0ZWxsYXJfYXNzZXQAAAAAAAPoAAAAEw==",
        "AAAABQAAAIpFbWl0dGVkIGJ5IGByZXNvbHZlX2Rpc3B1dGVgLCBgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCwgYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGAsCmFuZCBgYXJiaXRlcl9ydWxlX3NwbGl0YCB3aGVuIGEgZGlzcHV0ZSBlbmRzICgjMjA4LCAjNDQzKS4AAAAAAAAAAAAMRGlzcHV0ZUVuZGVkAAAAAQAAAA1kaXNwdXRlX2VuZGVkAAAAAAAAAgAAABpIb3cgdGhlIGRpc3B1dGUgY29uY2x1ZGVkLgAAAAAAB291dGNvbWUAAAAH0AAAAA5EaXNwdXRlT3V0Y29tZQAAAAAAAQAAAIZTdGF0dXMgdGhlIGNvbW1pdG1lbnQgdHJhbnNpdGlvbmVkIGludG8gKGBkaXNwdXRlX3ByZV9zdGF0dXNgIG9uIHJlc3VtZSwKb3IgYFN0YXR1czo6U2V0dGxlZEJ5U3BsaXRgIG9uIHNwbGl0L2FyYml0cmF0ZWQgdGVybWluYXRpb24pLgAAAAAACHJlc3RvcmVkAAAH0AAAAAZTdGF0dXMAAAAAAAAAAAAC",
        "AAAAAQAAAF5QcmUtYWdyZWVkIGFyYml0cmF0aW9uIHBhcmFtZXRlcnMgc2V0IG9uY2UgaW4gYERyYWZ0YCBieSBidXllciBhbmQKY29vcGVyYXRpdmUgY29uc2VudCAoIzQ0NikuAAAAAAAAAAAADUFyYml0ZXJDb25maWcAAAAAAAAFAAAARkRlc2lnbmF0ZWQgYXJiaXRlciBhZGRyZXNzIGF1dGhvcml6ZWQgdG8gYWNjZXB0IGFuZCBydWxlIG9uIGEgZGlzcHV0ZS4AAAAAAAdhcmJpdGVyAAAAABMAAABoTm8tc2hvdyBib25kIHBvc3RlZCBieSB0aGUgYXJiaXRlciB1cG9uIGNhbGxpbmcgYGFjY2VwdF9hcmJpdHJhdGlvbmAuCk11c3QgYmUgaW4gYDAuLj1NQVhfVE9UQUxfQU1PVU5UYC4AAAALYm9uZF9hbW91bnQAAAAACwAAAMZCdXllcidzIHNoYXJlIG9mIGBmZWVfYW1vdW50YCwgaW4gYmFzaXMgcG9pbnRzIChgMC4uPTEwXzAwMGApLgpCdXllciBwYXlzIGBmZWVfYW1vdW50ICogYnV5ZXJfZmVlX2JwcyAvIDEwXzAwMGA7IGNvb3BlcmF0aXZlIHBheXMKYGZlZV9hbW91bnQgLSBidXllcl9mZWVgIHNvIGJvdGggc2hhcmVzIHN1bSB0byBgZmVlX2Ftb3VudGAgZXhhY3RseS4AAAAAAA1idXllcl9mZWVfYnBzAAAAAAAABAAAAGFUb3RhbCBhcmJpdHJhdGlvbiBmZWUgaW4gdGhlIHNldHRsZW1lbnQgdG9rZW4ncyBzbWFsbGVzdCB1bml0LgpNdXN0IGJlIGluIGAwLi49TUFYX1RPVEFMX0FNT1VOVGAuAAAAAAAACmZlZV9hbW91bnQAAAAAAAsAAACQRHVyYXRpb24gKGluIHNlY29uZHMpIGFmdGVyIGFjY2VwdGFuY2Ugd2l0aGluIHdoaWNoIHRoZSBhcmJpdGVyIG11c3QKaXNzdWUgYSBydWxpbmcgYmVmb3JlIGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgYmVjb21lcyBjYWxsYWJsZS4gTXVzdCBiZSA+IDAuAAAAEnJ1bGluZ193aW5kb3dfc2VjcwAAAAAABg==",
        "AAAABQAAAJdFbWl0dGVkIGJ5IGBmbGFnX2Rpc3B1dGVgICh3aGVuIGBldmlkZW5jZV9oYXNoYCBpcyBgU29tZWApIGFuZCBgYWRkX2V2aWRlbmNlYAp3aGVuZXZlciBhIG5hbWVkIHBhcnR5IGFuY2hvcnMgYSBkaXNwdXRlIGV2aWRlbmNlIGRpZ2VzdCBvbiBjaGFpbiAoIzQ0NSkuAAAAAAAAAAANRXZpZGVuY2VBZGRlZAAAAAAAAAEAAAAOZXZpZGVuY2VfYWRkZWQAAAAAAAMAAAAvTmFtZWQgcGFydHkgdGhhdCBzdWJtaXR0ZWQgdGhlIGV2aWRlbmNlIGRpZ2VzdC4AAAAACXN1Ym1pdHRlcgAAAAAAABMAAAABAAAAP0ZpeGVkIDMyLWJ5dGUgZGlnZXN0IGFuY2hvcmluZyB0aGUgb2ZmLWNoYWluIGV2aWRlbmNlIGFydGlmYWN0LgAAAAANZXZpZGVuY2VfaGFzaAAAAAAAA+4AAAAgAAAAAAAAAEFaZXJvLWJhc2VkIGluZGV4IG9mIHRoaXMgZW50cnkgaW4gdGhlIGNvbW1pdG1lbnQncyBldmlkZW5jZSBsaXN0LgAAAAAAAAVpbmRleAAAAAAAAAQAAAAAAAAAAg==",
        "AAAABQAABABQdWJsaXNoZWQgb24gZXZlcnkgcmVhbCBzdGF0dXMgdHJhbnNpdGlvbiDigJQgYGxvY2tgLCBib3RoIGFkdmFuY2UKcmVsZWFzZXMsIGNoZWNrcG9pbnQsIGRlbGl2ZXJ5IGNvbmZpcm1hdGlvbiwgc2V0dGxlbWVudCwgY2FuY2VsbGF0aW9uLApib3RoIGRlZmF1bHQgcGF0aHMsIGFuZCB0aGUgZGlzcHV0ZSBmcmVlemUvcmVzdW1lIHBhaXIuIEV2ZXJ5IGVtaXNzaW9uCnBvaW50IGlzIGBzZXRfc3RhdHVzYCAodGhlIG9ubHkgcGxhY2UgYHN0YXR1c2AgaXMgYXNzaWduZWQgYWZ0ZXIKYGluaXRpYWxpemVgKSwgc28gYSBmdXR1cmUgdHJhbnNpdGlvbiBnZXRzIGFuIGV2ZW50IGJ5IGNvbnN0cnVjdGlvbgpyYXRoZXIgdGhhbiBieSByZW1lbWJlcmluZyB0byBhZGQgb25lLgoKQm90aCBzdGF0dXNlcyByaWRlIGFzIHRvcGljcywgaW4gdGhlIHNoYXBlIFNFUC00MSdzIGB0cmFuc2ZlcmAgdXNlcwooaW5kZXhlZCBkaW1lbnNpb25zIGZpcnN0LCBwYXlsb2FkIHNlY29uZCk6IGFuIG9mZi1jaGFpbiBjb25zdW1lciBjYW4KdG9waWMtZmlsdGVyIGZvciBhIHNwZWNpZmljIHRyYW5zaXRpb24g4oCUIGUuZy4gZXZlcnl0aGluZyB0aGF0IGp1c3QKYmVjYW1lIGBEZWZhdWx0ZWRgIOKAlCBpbnN0ZWFkIG9mIGZldGNoaW5nIGV2ZXJ5IGV2ZW50IGFuZCBkZWNvZGluZyBkYXRhLgpgaW5pdGlhbGl6ZWAgZGVsaWJlcmF0ZWx5IGRvZXNuJ3QgZW1pdDogYSBjb21taXRtZW50IGJlaW5nIGNyZWF0ZWQgaW4KYERyYWZ0YCBpcyBhbiBpbml0aWFsIHN0YXRlLCBub3QgYSB0cmFuc2l0aW9uIGludG8gb25lLgoKQWRkZWQgZm9yICM2OSwgd2hpY2ggYXNrZWQgd2hldGhlciBhbiBpbmRleGVyIHdvdWxkIGJlbmVmaXQ6IG5vbmUKZXhpc3RzIHlldCwgYnV0IHRoZSBBUEkncyBjYWNoZSBpcyByZWFkLXRyaWdnZXJlZCBwcmVjaXNlbHkgYmVjYXVzZQp0aGVyZSBpcyBubyBjaGVhcGVyIHdheSB0byBsZWFybiBhYm91dCBhIHN0YXRlIGNoYW5nZSAoc2VlCmBhcGkvSEFORE9GRi5tZGApLCBhbmQgdGhpcyBpcyB0aGUgcHJpbWl0AAAAAAAAAA1TdGF0dXNDaGFuZ2VkAAAAAAAAAQAAAA5zdGF0dXNfY2hhbmdlZAAAAAAAAgAAAIRQcmV2aW91cyBzdGF0dXMsIGluZGV4ZWQgYXMgYSBTb3JvYmFuIGV2ZW50IHRvcGljIHNvIG9mZi1jaGFpbgpjb25zdW1lcnMgY2FuIGZpbHRlciBieSB0cmFuc2l0aW9uIChlLmcuIGV2ZXJ5dGhpbmcg4oaSIGBEZWZhdWx0ZWRgKS4AAAAEZnJvbQAAB9AAAAAGU3RhdHVzAAAAAAABAAAALU5ldyBzdGF0dXMsIGluZGV4ZWQgYXMgYSBTb3JvYmFuIGV2ZW50IHRvcGljLgAAAAAAAAJ0bwAAAAAH0AAAAAZTdGF0dXMAAAAAAAEAAAAA",
        "AAAAAgAAAPBUaGUgdGltZXN0YW1wLCBpZiBhbnksIHRoYXQgYm91bmRzIGEgY2FsbGFibGUgYWN0aW9uLiBUaGUgdmFyaWFudCBzYXlzCndoaWNoIHNpZGUgb2YgdGhlIGJvdW5kYXJ5IHRoZSBhY3Rpb24gbGl2ZXMgb24sIHNvIGEgY2xpZW50IGNhbiB0ZWxsCiJjbGFpbSBjbG9zZXMgYXQgVCIgZnJvbSAiZXhwaXJ5IG9wZW5zIGp1c3QgYWZ0ZXIgVCIgd2l0aG91dCBrbm93aW5nCmVhY2ggZnVuY3Rpb24ncyBndWFyZCBieSBoZWFydC4AAAAAAAAADkFjdGlvbkRlYWRsaW5lAAAAAAADAAAAAAAAADNObyBkZWFkbGluZSBnYXRlcyB0aGlzIGFjdGlvbiBpbiB0aGUgY3VycmVudCBzdGF0ZS4AAAAABE5vbmUAAAABAAAALExlZ2FsIHdoaWxlIGBlbnYubGVkZ2VyKCkudGltZXN0YW1wKCkgPD0gVGAuAAAACUluY2x1c2l2ZQAAAAAAAAEAAAAGAAAAAQAAACpMZWdhbCBvbmNlIGBlbnYubGVkZ2VyKCkudGltZXN0YW1wKCkgPiBUYC4AAAAAAAlFeGNsdXNpdmUAAAAAAAABAAAABg==",
        "AAAAAQAABABBIHN0YWJsZSwgdmVyc2lvbmVkIHJlYWQgbW9kZWwgZm9yIGEgY29tbWl0bWVudCAoIzI1NikuCgpbYENvbW1pdG1lbnRgXSBpcyB0aGUgc3RvcmFnZSBzdHJ1Y3Q6IGV2ZXJ5IGZpZWxkIGV4aXN0cyBiZWNhdXNlIHNvbWUgZ3VhcmQKb3IgcGF5b3V0IG5lZWRzIGl0IG9uIGNoYWluLCBhbmQgaXRzIHNoYXBlIGlzIGZyZWUgdG8gY2hhbmdlIGZvciBzdG9yYWdlCnJlYXNvbnMuIE9mZi1jaGFpbiBjbGllbnRzIHJlYWQgdGhpcyB2aWV3IGluc3RlYWQsIHNvIGEgc3RvcmFnZS1sYXlvdXQKY2hhbmdlIGRvZXMgbm90IHJld3JpdGUgdGhlaXIgQUJJLgoKKipTdGFiaWxpdHkgcHJvbWlzZS4qKiBGaWVsZHMgYXJlIG9ubHkgYWRkZWQsIG9yIHRoZWlyIG1lYW5pbmcgY2hhbmdlZCwgaW4KYSByZWxlYXNlIHRoYXQgaW5jcmVtZW50cyBbYENPTU1JVE1FTlRfVklFV19TQ0hFTUFfVkVSU0lPTmBdOyByZWFkZXJzCnNob3VsZCByZWZ1c2UgYSBgc2NoZW1hX3ZlcnNpb25gIG5ld2VyIHRoYW4gdGhleSB1bmRlcnN0YW5kIGFuZCBtYXkgYXNzdW1lCnRoYXQgYSBgc2NoZW1hX3ZlcnNpb25gIHRoZXkgZG8gdW5kZXJzdGFuZCBrZWVwcyB0aGUgc2FtZSBmaWVsZCBtZWFuaW5ncy4KVGhlIHN0b3JhZ2Ugc3RydWN0IGNhbiBjaGFuZ2Ugd2l0aG91dCBhIHZlcnNpb24gYnVtcCDigJQgb25seSB0aGlzIHZpZXcncwpzaGFwZSBpcyBjb250cmFjdHVhbC4KClRoZSBncm91cGluZyBpcyBzZW1hbnRpYywgbm90IHN0b3JhZ2Ugb3JkZXI6IGBwYXJ0aWVzYCAod2hvKSwgYHRlcm1zYAooYWdyZWVkIGJlZm9yZSBmdW5kaW5nKSwgYHRyYW5jaGVzYCAoYWR2YW5jZSBjbGFpbSBzdGF0ZSksIGBmdW5kaW5nYAoodHdvLXBoYXNlIHBheW1lbnQpLCBgZGVsaXZlcnlgICh0aGUgb3BlcmF0b3IncyBhdHRlc3RhdGlvbiksIGBmeGAgKG9yYWNsZQpjb252ZXJzaW9uKSwgYW5kIGBkaXNwdXRlYCAodGhlIGJvdW5kZWQgZnJlZXplKS4gYHN0YXR1c2AgYW5kIGBjcmVhdGVkX2F0YApzdGF5IHRvcC1sZXZlbCBiZWNhdXNlIHRoZXkgZGVzAAAAAAAAAA5Db21taXRtZW50VmlldwAAAAAACgAAAAAAAAAKY3JlYXRlZF9hdAAAAAAABgAAAAAAAAAIZGVsaXZlcnkAAAfQAAAAEkNvbW1pdG1lbnREZWxpdmVyeQAAAAAAAAAAAAdkaXNwdXRlAAAAB9AAAAARQ29tbWl0bWVudERpc3B1dGUAAAAAAAAAAAAAB2Z1bmRpbmcAAAAH0AAAABFDb21taXRtZW50RnVuZGluZwAAAAAAAAAAAAACZngAAAAAB9AAAAAMQ29tbWl0bWVudEZ4AAAAAAAAAAdwYXJ0aWVzAAAAB9AAAAARQ29tbWl0bWVudFBhcnRpZXMAAAAAAAAAAAAADnNjaGVtYV92ZXJzaW9uAAAAAAAEAAAAAAAAAAZzdGF0dXMAAAAAB9AAAAAGU3RhdHVzAAAAAAAAAAAABXRlcm1zAAAAAAAH0AAAAA9Db21taXRtZW50VGVybXMAAAAAAAAAAAh0cmFuY2hlcwAAB9AAAAASQ29tbWl0bWVudFRyYW5jaGVzAAA=",
        "AAAAAgAAACdIb3cgYSBkaXNwdXRlIGVuZGVkICgjMjA4LCAjNDQzLCAjNDQ2KS4AAAAAAAAAAA5EaXNwdXRlT3V0Y29tZQAAAAAABAAAAAAAAABSVW5hbmltb3VzIHRocmVlLXBhcnR5IGNvbnNlbnQgcmVzdG9yZWQgdGhlIHByZS1kaXNwdXRlIHN0YXR1cyAoYHJlc29sdmVfZGlzcHV0ZWApLgAAAAAACFJlc29sdmVkAAAAAAAAAFVEaXNwdXRlIHdpbmRvdyBleHBpcmVkIGFuZCByZXN0b3JlZCB0aGUgcHJlLWRpc3B1dGUgc3RhdHVzIChgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCkuAAAAAAAAB0V4cGlyZWQAAAAAAAAAAEpCdXllciBhbmQgY29vcGVyYXRpdmUgYWdyZWVkIG9uIGEgcGFydGlhbCBzcGxpdCAoYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGApLgAAAAAABVNwbGl0AAAAAAAAAAAAAEBDb25maWd1cmVkIGFyYml0ZXIgcnVsZWQgYSBwYXJ0aWFsIHNwbGl0IChgYXJiaXRlcl9ydWxlX3NwbGl0YCkuAAAACkFyYml0cmF0ZWQAAA==",
        "AAAABQAAAFFFbWl0dGVkIGJ5IGBmbGFnX2Rpc3B1dGVgIHdoZW4gYSBuYW1lZCBwYXJ0eSBmcmVlemVzIHRoZSBjb21taXRtZW50ICgjMjA4LCAjNDQ1KS4AAAAAAAAAAAAADkRpc3B1dGVGbGFnZ2VkAAAAAAABAAAAD2Rpc3B1dGVfZmxhZ2dlZAAAAAAEAAAAJU5hbWVkIHBhcnR5IHRoYXQgZmxhZ2dlZCB0aGUgZGlzcHV0ZS4AAAAAAAAHZmxhZ2dlcgAAAAATAAAAAQAAACtTdGF0dXMgcmVjb3JkZWQgYmVmb3JlIGVudGVyaW5nIGBEaXNwdXRlZGAuAAAAAApwcmVfc3RhdHVzAAAAAAfQAAAABlN0YXR1cwAAAAAAAAAAADFMZWRnZXIgdGltZXN0YW1wIHdoZW4gdGhlIGRpc3B1dGUgd2luZG93IGV4cGlyZXMuAAAAAAAACGRlYWRsaW5lAAAABgAAAAAAAAA4T3B0aW9uYWwgYXBwbGljYXRpb24tZGVmaW5lZCBkaXNwdXRlIHJlYXNvbiBjb2RlICgjNDQ1KS4AAAALcmVhc29uX2NvZGUAAAAD6AAAAAQAAAAAAAAAAg==",
        "AAAABQAAAH9FbWl0dGVkIGJ5IGBjbGFpbV9hZHZhbmNlXzFgIC8gYGNsYWltX2FkdmFuY2VfMmAgYWZ0ZXIgYSB0cmFuY2hlIGlzCnRyYW5zZmVycmVkIHRvIHRoZSBjb29wZXJhdGl2ZS4gYHRyYW5jaGVgIGlzIDEgb3IgMiAoIzIwMikuAAAAAAAAAAAOVHJhbmNoZUNsYWltZWQAAAAAAAEAAAAPdHJhbmNoZV9jbGFpbWVkAAAAAAMAAAAAAAAAB3RyYW5jaGUAAAAABAAAAAEAAAAAAAAAAnRvAAAAAAATAAAAAAAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAI=",
        "AAAAAQAABABUaGUgZGVhbCdzIGFncmVlZCB0ZXJtcyBhbmQgd2luZG93cywgZml4ZWQgYXQgYGluaXRpYWxpemVgLgoKKipUaGUgb25lIGRlZmluaXRpb24gb2YgInRoZSB0ZXJtcyIgKCMyNzApLioqIGBpbml0aWFsaXplYCB0YWtlcyB0aGlzCnN0cnVjdCBpbnN0ZWFkIG9mIGEgcnVuIG9mIGVpZ2h0IHBvc2l0aW9uYWwgYXJndW1lbnRzLCBhbmQKYGdldF9jb21taXRtZW50X3ZpZXdgIHJldHVybnMgdGhlIHNhbWUgc3RydWN0IGFzIGB0ZXJtc2Ag4oCUIHNvIHRoZQpnZW5lcmF0ZWQgYmluZGluZ3MsIHRoZSByZWFkIG1vZGVsLCBhbmQgYGRvY3MvMDAwMi1pbnRlcmZhY2Utc3BlYy5tZGAKYWxsIG5hbWUgdGhlIHNhbWUgZmllbGRzLiBUaGF0IGlzIHRoZSB3aG9sZSBwb2ludDogYGFkdmFuY2UxX2Jwc2AgYW5kCmBhZHZhbmNlMl9icHNgIGFyZSBhZGphY2VudCBgdTMyYHMsIGFuZCBgY2xhaW1fd2luZG93X3NlY3NgLApgcmVtYWluZGVyX3dpbmRvd19zZWNzYCBhbmQgYGRlbGl2ZXJ5X3dpbmRvd19zZWNzYCBhcmUgYWRqYWNlbnQgYHU2NGBzLApzbyBhIHBvc2l0aW9uYWwgc3dhcCB0eXBlLWNoZWNrZWQgYW5kIHNpbGVudGx5IHByb2R1Y2VkIGEgZGlmZmVyZW50CmRlYWwuIEEgbmFtZWQgZmllbGQgY2Fubm90IGJlIHN3YXBwZWQgc2lsZW50bHksIGFuZCBnZW5lcmF0ZWQgY2xpZW50cwpjYXJyeSB0aGUgbmFtZXMgdGhyb3VnaC4KCmBkZWxpdmVyeV93aW5kb3dfc2Vjc2AgaXMgdGhlICp3aW5kb3cgbGVuZ3RoKiwgbm90IHRoZSBhYnNvbHV0ZQpkZWFkbGluZTogYGluaXRpYWxpemVgIGNvbXB1dGVzIGBkZWxpdmVyeV9kZWFkbGluZSA9IGNyZWF0ZWRfYXQgKwpkZWxpdmVyeV93aW5kb3dfc2Vjc2Agb25jZSBhbmQgc3RvcmVzIHRoYXQgYWJzb2x1dGUgdmFsdWUgaW4KW2BDb21taXRtZW50YF0uIFRoZSB2aWV3IHJlY29uc3RydWN0cyB0aGUgd2luZG93IGFzCmBkZWxpdmVyeV9kZWFkbGluZSAtIGNyZWF0ZWRfYXRgLCB3aGljaCBpcyBleGFjdGx5IHRoZSB2YWx1ZSBwYXNzZWQKaGVyZSwgc28gdGhlIHJlYWQgAAAAAAAAAA9Db21taXRtZW50VGVybXMAAAAACAAAAGpCYXNpcyBwb2ludHMgb2YgYHRvdGFsX2Ftb3VudGAgcmVsZWFzZWQgYXQgbG9jay1pbi4gMC0xMF8wMDAsIGFuZApgYWR2YW5jZTFfYnBzICsgYWR2YW5jZTJfYnBzIDw9IDEwXzAwMGAuAAAAAAAMYWR2YW5jZTFfYnBzAAAABAAAAHlCYXNpcyBwb2ludHMgcmVsZWFzZWQgYXQgdGhlIG1pZC1zZWFzb24gY2hlY2twb2ludC4gVG9nZXRoZXIgd2l0aApgYWR2YW5jZTFfYnBzYCB0aGlzIGRlZmluZXMgdGhlIGRlcG9zaXQgYGxvY2tgIGVzY3Jvd3MuAAAAAAAADGFkdmFuY2UyX2JwcwAAAAQAAAA/SG93IGxvbmcgdGhlIGNvb3BlcmF0aXZlIGhhcyB0byBjbGFpbSBhbiBhZHZhbmNlIG9uY2UgaXQgb3BlbnMuAAAAABFjbGFpbV93aW5kb3dfc2VjcwAAAAAAAAYAAABDVGhlIHF1YW50aXR5IHRoZSBidXllciBpcyBjb250cmFjdGluZyBmb3IsIGluIGNhbGxlci1kZWZpbmVkIHVuaXRzLgAAAAATY29udHJhY3RlZF9xdWFudGl0eQAAAAAEAAAAUkhvdyBsb25nIGFmdGVyIGBjcmVhdGVkX2F0YCB0aGUgY29vcGVyYXRpdmUgaGFzIHRvIHJlYWNoCmBEZWxpdmVyZWRgLiBNdXN0IGJlID4gMC4AAAAAABRkZWxpdmVyeV93aW5kb3dfc2VjcwAAAAYAAACZUHJlLWFncmVlZCBncmFkZSAtPiBwcmljZSBtdWx0aXBsaWVyIHRhYmxlLCBpbiBiYXNpcyBwb2ludHMKKDEwXzAwMCA9IGZ1bGwgcHJpY2UpLiBOb24tZW1wdHksIGF0IG1vc3QgYE1BWF9HUkFERV9FTlRSSUVTYAplbnRyaWVzLCBldmVyeSBlbnRyeSA8PSAxMF8wMDAuAAAAAAAAD2dyYWRlX3ByaWNlX2JwcwAAAAPqAAAABAAAAFhIb3cgbG9uZyB0aGUgYnV5ZXIgaGFzIHRvIGZ1bmQgdGhlIHJlbWFpbmRlciBvbmNlCmByZWFkeV9mb3JfZGVsaXZlcnlgIG9wZW5zIHRoZSB3aW5kb3cuAAAAFXJlbWFpbmRlcl93aW5kb3dfc2VjcwAAAAAAAAYAAAAAAAAADHRvdGFsX2Ftb3VudAAAAAs=",
        "AAAAAQAAAPpPbmUgb24tY2hhaW4gYW5jaG9yZWQgZGlzcHV0ZSBldmlkZW5jZSBkaWdlc3QgKCM0NDUpLgoKT25seSB0aGUgMzItYnl0ZSBkaWdlc3QgKGUuZy4gU0hBLTI1NiBvZiBhbiBvZmYtY2hhaW4gZXZpZGVuY2UgYnVuZGxlKSBpcwpzdG9yZWQgb24gY2hhaW47IHJhdyBkb2N1bWVudHMgc3RheSBvZmYtY2hhaW4gc28gUElJIHJlbWFpbnMgZXJhc2FibGUgcGVyCk5EUEEgd2l0aG91dCB0b3VjaGluZyBpbW11dGFibGUgbGVkZ2VyIGhpc3RvcnkuAAAAAAAAAAAAD0Rpc3B1dGVFdmlkZW5jZQAAAAADAAAAP0ZpeGVkIDMyLWJ5dGUgZGlnZXN0IGFuY2hvcmluZyB0aGUgb2ZmLWNoYWluIGV2aWRlbmNlIGFydGlmYWN0LgAAAAANZXZpZGVuY2VfaGFzaAAAAAAAA+4AAAAgAAAALkxlZGdlciB0aW1lc3RhbXAgd2hlbiB0aGUgZGlnZXN0IHdhcyBhbmNob3JlZC4AAAAAAAxzdWJtaXR0ZWRfYXQAAAAGAAAAWE5hbWVkIHBhcnR5IChgYnV5ZXJgLCBgY29vcGVyYXRpdmVgLCBvciBgd2FyZWhvdXNlX29wZXJhdG9yYCkgdGhhdAphbmNob3JlZCB0aGlzIGRpZ2VzdC4AAAAJc3VibWl0dGVyAAAAAAAAEw==",
        "AAAABQAAAGtFbWl0dGVkIGJ5IGBhY2NlcHRfYXJiaXRyYXRpb25gIHdoZW4gdGhlIGFyYml0ZXIgcG9zdHMgdGhlIG5vLXNob3cgYm9uZCBhbmQKb3BlbnMgdGhlIHJ1bGluZyB3aW5kb3cgKCM0NDYpLgAAAAAAAAAAD0FyYml0ZXJBY2NlcHRlZAAAAAABAAAAEGFyYml0ZXJfYWNjZXB0ZWQAAAADAAAAJ0FyYml0ZXIgYWRkcmVzcyB0aGF0IGFjY2VwdGVkIHRoZSBjYXNlLgAAAAAHYXJiaXRlcgAAAAATAAAAAQAAACxOby1zaG93IGJvbmQgYW1vdW50IGVzY3Jvd2VkIGJ5IHRoZSBhcmJpdGVyLgAAAAtib25kX2Ftb3VudAAAAAALAAAAAAAAADpMZWRnZXIgdGltZXN0YW1wIGJ5IHdoaWNoIHRoZSBhcmJpdGVyIG11c3QgaXNzdWUgYSBydWxpbmcuAAAAAAAPcnVsaW5nX2RlYWRsaW5lAAAAAAYAAAAAAAAAAg==",
        "AAAABQAAAFZFbWl0dGVkIGJ5IGByZWFzc2lnbl9idXllcmAgYWZ0ZXIgdGhlIGJ1eWVyIHBvc2l0aW9uIGlzIG5vdmF0ZWQgdG8gYG5ld19idXllcmAgKCMyMDYpLgAAAAAAAAAAAA9CdXllclJlYXNzaWduZWQAAAAAAQAAABBidXllcl9yZWFzc2lnbmVkAAAAAgAAAAAAAAAIcHJldmlvdXMAAAATAAAAAQAAAAAAAAAJbmV3X2J1eWVyAAAAAAAAEwAAAAEAAAAC",
        "AAAABQAAAEpFbWl0dGVkIGJ5IGBmdW5kX3JlbWFpbmRlcmAgYWZ0ZXIgdGhlIGJ1eWVyJ3Mgc2Vjb25kIGRlcG9zaXQgbGFuZHMgKCMyMDIpLgAAAAAAAAAAAA9SZW1haW5kZXJGdW5kZWQAAAAAAQAAABByZW1haW5kZXJfZnVuZGVkAAAAAgAAAAAAAAAEZnJvbQAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAAAQAAAmNPbmUgZmFybWVyIG1lbWJlcidzIHJlY29yZGVkIHNoYXJlIG9mIGEgY29tbWl0bWVudCwgY2FwdHVyZWQgYnkKYHNldF9hbGxvY2F0aW9uYC4gYG1lbWJlcl9oYXNoYCBpcyBhIHBlci1tZW1iZXIgc2FsdGVkIGhhc2gg4oCUIG5ldmVyIGEKYmFyZSBwaG9uZSBudW1iZXIgb3Igb3RoZXIgUElJIOKAlCBjb21wdXRlZCBvZmYtY2hhaW4gKEFQSSkgYXMKYEhNQUMtU0hBMjU2KHNhbHQsIHBob25lX251bWJlcilgIHdpdGggYSBmcmVzaCByYW5kb20gc2FsdCBwZXIKbWVtYmVyLiBUaGUgc2FsdCBhbmQgdGhlIHBob25lLW51bWJlciBtYXBwaW5nIGxpdmUgb25seSBpbiB0aGUgQVBJJ3MKUG9zdGdyZXMsIHdoaWNoIGlzIHdoYXQgbWFrZXMgdGhpcyBnZW51aW5lbHkgZXJhc2FibGUgcGVyIE5EUEEgcy4zNDoKZGVsZXRlIHRoZSBvZmYtY2hhaW4gcm93IGFuZCB0aGlzIGhhc2ggYmVjb21lcyBwZXJtYW5lbnRseQp1bmxpbmthYmxlIHRvIGEgcmVhbCBwZXJzb24sIHNpbmNlIHRoZSBzYWx0IGlzIGdvbmUgYW5kIGJydXRlLQpmb3JjaW5nIGEgcmFuZG9tIHNhbHQgaXMgaW5mZWFzaWJsZSByZWdhcmRsZXNzIG9mIGhvdyBzbWFsbCB0aGUKcGhvbmUtbnVtYmVyIGtleXNwYWNlIGlzLgAAAAAAAAAAEEFsbG9jYXRpb25NZW1iZXIAAAACAAABAE9mZi1jaGFpbiBmYXJtZXIgaWRlbnRpdHksIHN0b3JlZCBhcyBgSE1BQy1TSEEyNTYoc2FsdCwKcGhvbmVfbnVtYmVyKWAg4oCUIG5ldmVyIGJhcmUgUElJLiBUaGUgcmFuZG9tIHNhbHQgYW5kIHBsYWludGV4dCBtYXAKbGl2ZSBvbmx5IGluIHRoZSBBUEkncyBQb3N0Z3JlczsgZGVsZXRpbmcgdGhhdCByb3cgbWFrZXMgdGhpcyBoYXNoCnBlcm1hbmVudGx5IHVubGlua2FibGUgdG8gYSByZWFsIHBlcnNvbiAoTkRQQSBzLjM0IGVyYXNhYmlsaXR5KS4AAAALbWVtYmVyX2hhc2gAAAAD7gAAACAAAAC9QmFzaXMgcG9pbnRzIG9mIHRoZSBjb21taXRtZW50J3MgdG90YWwgcGF5b3V0IHRoaXMgbWVtYmVyIGlzCmVudGl0bGVkIHRvLCBvZmYtY2hhaW4uIFJlY29yZC1vbmx5IGluIHYxIOKAlCBzZWUgYHNldF9hbGxvY2F0aW9uYCdzCmRvYyBjb21tZW50IGZvciB3aHkgYHNldHRsZWAgZG9lc24ndCBwcm8tcmF0ZSBhZ2FpbnN0IHRoaXMuAAAAAAAACXNoYXJlX2JwcwAAAAAAAAQ=",
        "AAAAAgAAAEhMaWZlY3ljbGUgcGhhc2Ugb2YgYW4gYXJiaXRyYXRpb24gY2FzZSBpbnNpZGUgYFN0YXR1czo6RGlzcHV0ZWRgICgjNDQ2KS4AAAAAAAAAEEFyYml0cmF0aW9uUGhhc2UAAAAEAAAAAAAAADFObyBhcmJpdHJhdGlvbiBpcyBhY3RpdmUgZm9yIHRoZSBjdXJyZW50IGRpc3B1dGUuAAAAAAAABE5vbmUAAAAAAAAASU9uZSBwYXJ0eSBoYXMgZnVuZGVkIGl0cyBzaGFyZSBvZiB0aGUgYXJiaXRlciBmZWU7IHdhaXRpbmcgZm9yIHRoZSBvdGhlci4AAAAAAAAHRnVuZGluZwAAAAAAAAAATkZ1bGwgYXJiaXRlciBmZWUgaXMgZXNjcm93ZWQ7IHdhaXRpbmcgZm9yIHRoZSBhcmJpdGVyIHRvIGFjY2VwdCBhbmQgcG9zdCBib25kLgAAAAAACUZlZUZ1bmRlZAAAAAAAAAAAAABIQXJiaXRlciBoYXMgYWNjZXB0ZWQgYW5kIHBvc3RlZCB0aGUgbm8tc2hvdyBib25kOyBydWxpbmcgd2luZG93IGlzIG9wZW4uAAAACEFjY2VwdGVk",
        "AAAAAQAAAO1BY3RpdmUgYXJiaXRyYXRpb24gYWNjb3VudGluZyBmb3IgdGhlIGN1cnJlbnQgZGlzcHV0ZSAoIzQ0NikuCgpUcmFja3MgZXZlcnkgYXJiaXRyYXRpb24gc3Ryb29wIHNlcGFyYXRlbHkgZnJvbSB0aGUgdW5kZXJseWluZyBkZWFsIGVzY3JvdwpzbyBhcmJpdHJhdGlvbiBmZWVzIGFuZCB0aGUgYXJiaXRlcidzIGJvbmQgY2FuIG5ldmVyIGxlYWsgaW50byBlc2Nyb3cKc3dlZXBzIG9yIHNwbGl0IGNhbGN1bGF0aW9ucy4AAAAAAAAAAAAAEEFyYml0cmF0aW9uU3RhdGUAAAAHAAAANUV4YWN0IG5vLXNob3cgYm9uZCBjdXJyZW50bHkgZXNjcm93ZWQgYnkgdGhlIGFyYml0ZXIuAAAAAAAACWJvbmRfaGVsZAAAAAAAAAsAAABBYHRydWVgIG9uY2UgdGhlIGJ1eWVyJ3Mgc2hhcmUgb2YgYGZlZV9hbW91bnRgIGhhcyBiZWVuIHNhdGlzZmllZC4AAAAAAAAQYnV5ZXJfZmVlX2Z1bmRlZAAAAAEAAAA+RXhhY3QgdG9rZW4gYW1vdW50IGZ1bmRlZCBieSB0aGUgYnV5ZXIgdG93YXJkIHRoZSBhcmJpdGVyIGZlZS4AAAAAAA5idXllcl9mZWVfcGFpZAAAAAAACwAAAEdgdHJ1ZWAgb25jZSB0aGUgY29vcGVyYXRpdmUncyBzaGFyZSBvZiBgZmVlX2Ftb3VudGAgaGFzIGJlZW4gc2F0aXNmaWVkLgAAAAAWY29vcGVyYXRpdmVfZmVlX2Z1bmRlZAAAAAAAAQAAAERFeGFjdCB0b2tlbiBhbW91bnQgZnVuZGVkIGJ5IHRoZSBjb29wZXJhdGl2ZSB0b3dhcmQgdGhlIGFyYml0ZXIgZmVlLgAAABRjb29wZXJhdGl2ZV9mZWVfcGFpZAAAAAsAAAAdQ3VycmVudCBwaGFzZSBvZiBhcmJpdHJhdGlvbi4AAAAAAAAFcGhhc2UAAAAAAAfQAAAAEEFyYml0cmF0aW9uUGhhc2UAAABrTGVkZ2VyIHRpbWVzdGFtcCBieSB3aGljaCB0aGUgYXJiaXRlciBtdXN0IGlzc3VlIGEgcnVsaW5nICgwIHVubGVzcwpgcGhhc2UgPT0gQXJiaXRyYXRpb25QaGFzZTo6QWNjZXB0ZWRgKS4AAAAAD3J1bGluZ19kZWFkbGluZQAAAAAG",
        "AAAABQAAAFtFbWl0dGVkIGJ5IGBmdW5kX2FyYml0ZXJfZmVlYCB3aGVuIGEgcGFydHkgZXNjcm93cyBpdHMgc2hhcmUgb2YgdGhlCmFyYml0cmF0aW9uIGZlZSAoIzQ0NikuAAAAAAAAAAAQQXJiaXRlckZlZUZ1bmRlZAAAAAEAAAASYXJiaXRlcl9mZWVfZnVuZGVkAAAAAAADAAAAN1BhcnR5IChgYnV5ZXJgIG9yIGBjb29wZXJhdGl2ZWApIHRoYXQgZnVuZGVkIGl0cyBzaGFyZS4AAAAABXBheWVyAAAAAAAAEwAAAAEAAAAwVG9rZW4gYW1vdW50IHRyYW5zZmVycmVkIGludG8gZXNjcm93IGJ5IGBwYXllcmAuAAAABmFtb3VudAAAAAAACwAAAAAAAABKYHRydWVgIG9uY2UgYm90aCBwYXJ0aWVzJyBzaGFyZXMgYXJlIHNhdGlzZmllZCBhbmQgdGhlIGFyYml0ZXIgbWF5IGFjY2VwdC4AAAAAAAxmdWxseV9mdW5kZWQAAAABAAAAAAAAAAI=",
        "AAAABQAAAGxFbWl0dGVkIGJ5IGByZWNsYWltX2FkdmFuY2VfMWAgLyBgcmVjbGFpbV9hZHZhbmNlXzJgIGFmdGVyIGEgbGFwc2VkCnRyYW5jaGUgaXMgcmV0dXJuZWQgdG8gdGhlIGJ1eWVyICgjMjAyKS4AAAAAAAAAEFRyYW5jaGVSZWNsYWltZWQAAAABAAAAEXRyYW5jaGVfcmVjbGFpbWVkAAAAAAAAAwAAAAAAAAAHdHJhbmNoZQAAAAAEAAAAAQAAAAAAAAACdG8AAAAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAAAQAAAEBEaXNwdXRlIGZyZWV6ZSBzdGF0ZTsgYHByZV9zdGF0dXNgIGlzIGBEcmFmdGAgd2hlbiBub3QgZGlzcHV0ZWQuAAAAAAAAABFDb21taXRtZW50RGlzcHV0ZQAAAAAAAAIAAAAAAAAACGRlYWRsaW5lAAAABgAAAAAAAAAKcHJlX3N0YXR1cwAAAAAH0AAAAAZTdGF0dXMAAA==",
        "AAAAAQAAAIlUd28tcGhhc2UgZnVuZGluZyBzdGF0ZTogdGhlIGRlcG9zaXQgaXMgZXNjcm93ZWQgYnkgYGxvY2tgLCB0aGUgcmVtYWluZGVyCmJ5IGBmdW5kX3JlbWFpbmRlcmAgb25jZSBgcmVhZHlfZm9yX2RlbGl2ZXJ5YCBvcGVucyBpdHMgd2luZG93LgAAAAAAAAAAAAARQ29tbWl0bWVudEZ1bmRpbmcAAAAAAAACAAAAAAAAABJyZW1haW5kZXJfZGVhZGxpbmUAAAAAAAYAAAAAAAAAEHJlbWFpbmRlcl9mdW5kZWQAAAAB",
        "AAAAAQAAADJUaGUgdGhyZWUgbmFtZWQgcGFydGllcyBwbHVzIHRoZSBzZXR0bGVtZW50IHRva2VuLgAAAAAAAAAAABFDb21taXRtZW50UGFydGllcwAAAAAAAAQAAAAAAAAABWJ1eWVyAAAAAAAAEwAAAAAAAAALY29vcGVyYXRpdmUAAAAAEwAAAAAAAAAFdG9rZW4AAAAAAAATAAAAAAAAABJ3YXJlaG91c2Vfb3BlcmF0b3IAAAAAABM=",
        "AAAABQAAAHNFbWl0dGVkIGJ5IGBjb25maWd1cmVfYXJiaXRyYXRpb25gIHdoZW4gdGhlIGJ1eWVyIGFuZCBjb29wZXJhdGl2ZSBmaXggdGhlCmFyYml0cmF0aW9uIHBhcmFtZXRlcnMgaW4gYERyYWZ0YCAoIzQ0NikuAAAAAAAAAAARQXJiaXRlckNvbmZpZ3VyZWQAAAAAAAABAAAAEmFyYml0ZXJfY29uZmlndXJlZAAAAAAABQAAABtEZXNpZ25hdGVkIGFyYml0ZXIgYWRkcmVzcy4AAAAAB2FyYml0ZXIAAAAAEwAAAAEAAAAWVG90YWwgYXJiaXRyYXRpb24gZmVlLgAAAAAACmZlZV9hbW91bnQAAAAAAAsAAAAAAAAAOEJ1eWVyJ3Mgc2hhcmUgb2YgdGhlIGZlZSBpbiBiYXNpcyBwb2ludHMgKGAwLi49MTBfMDAwYCkuAAAADWJ1eWVyX2ZlZV9icHMAAAAAAAAEAAAAAAAAAB5BcmJpdGVyJ3Mgbm8tc2hvdyBib25kIGFtb3VudC4AAAAAAAtib25kX2Ftb3VudAAAAAALAAAAAAAAACNBcmJpdGVyJ3MgcnVsaW5nIHdpbmRvdyBpbiBzZWNvbmRzLgAAAAAScnVsaW5nX3dpbmRvd19zZWNzAAAAAAAGAAAAAAAAAAI=",
        "AAAABQAAAbdFbWl0dGVkIGJ5IGBjb25maXJtX2RlbGl2ZXJ5YCBhZnRlciB0aGUgb3BlcmF0b3IncyBhdHRlc3RhdGlvbiBpcyByZWNvcmRlZCAoIzIxMikuClRoZSB0aHJlZSBmaWVsZHMgdG9nZXRoZXIgYXJlIHRoZSB0cnVzdCBhbmNob3IgZm9yIGV2ZXJ5IGRvd25zdHJlYW0KY2FsY3VsYXRpb246IGBzZXR0bGVtZW50X2Jwc2AgaXMgZGVyaXZlZCBmcm9tIGBkZWxpdmVyZWRfcXVhbnRpdHlgIMOXCmBncmFkZV9wcmljZV9icHNbZ3JhZGVfaW5kZXhdYCAvIGBjb250cmFjdGVkX3F1YW50aXR5YCwgY29tcHV0ZWQgb25jZSBhbmQKbmV2ZXIgcmUtZGVyaXZlZC4gUGVyLW1lbWJlciBoYXNoZXMgc3RheSBvdXQgb2YgdGhpcyBldmVudCDigJQgc2VlCmBkb2NzL2FsbG9jYXRpb24tc2FsdC1hbmFseXNpcy5tZGAgZm9yIHdoeSBtZW1iZXIgaWRlbnRpdHkgYmVsb25ncwpvZmYtY2hhaW4uAAAAAAAAAAARRGVsaXZlcnlDb25maXJtZWQAAAAAAAABAAAAEmRlbGl2ZXJ5X2NvbmZpcm1lZAAAAAAAAwAAAAAAAAALZ3JhZGVfaW5kZXgAAAAABAAAAAEAAAAAAAAAEmRlbGl2ZXJlZF9xdWFudGl0eQAAAAAABAAAAAAAAAAAAAAADnNldHRsZW1lbnRfYnBzAAAAAAAEAAAAAAAAAAI=",
        "AAAABQAAAEhFbWl0dGVkIGJ5IGBmdW5kX2Z4X3Nob3J0ZmFsbGAgYWZ0ZXIgdGhlIGJ1eWVyJ3MgRlggdG9wLXVwIGxhbmRzICgjMjAyKS4AAAAAAAAAEUZ4U2hvcnRmYWxsRnVuZGVkAAAAAAAAAQAAABNmeF9zaG9ydGZhbGxfZnVuZGVkAAAAAAIAAAAAAAAABGZyb20AAAATAAAAAAAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAI=",
        "AAAAAQAAAERUaGUgd2FyZWhvdXNlIG9wZXJhdG9yJ3MgZGVsaXZlcnkgYXR0ZXN0YXRpb24sIGNvbnN1bWVkIGJ5IGBzZXR0bGVgLgAAAAAAAAASQ29tbWl0bWVudERlbGl2ZXJ5AAAAAAADAAAAAAAAABJkZWxpdmVyZWRfcXVhbnRpdHkAAAAAAAQAAAAAAAAAC2dyYWRlX2luZGV4AAAAAAQAAAAAAAAADnNldHRsZW1lbnRfYnBzAAAAAAAE",
        "AAAAAQAAAAAAAAAAAAAAEkNvbW1pdG1lbnRUcmFuY2hlcwAAAAAAAgAAAAAAAAAIYWR2YW5jZTEAAAfQAAAAC1RyYW5jaGVWaWV3AAAAAAAAAAAIYWR2YW5jZTIAAAfQAAAAC1RyYW5jaGVWaWV3AA==",
        "AAAABQAAARBFbWl0dGVkIGJ5IGBzZXRfYWxsb2NhdGlvbmAgYWZ0ZXIgdGhlIG1lbWJlciBlbnRpdGxlbWVudCBsZWRnZXIgaXMKcmVjb3JkZWQgKCMyMTIpLiBSZXBvcnRzIHRoZSBhZ2dyZWdhdGUgc2hhcGUgKG1lbWJlciBjb3VudCBhbmQgdG90YWwKc2hhcmUgYmFzaXMgcG9pbnRzKSB3aXRob3V0IGV4cG9zaW5nIGluZGl2aWR1YWwgaGFzaGVzLCBzbyBhbiBpbmRleGVyCmNhbiB2ZXJpZnkgY29tcGxldGVuZXNzIHdpdGhvdXQgZGVjb2RpbmcgdGhlIGZ1bGwgYWxsb2NhdGlvbiBsaXN0LgAAAAAAAAASQWxsb2NhdGlvblJlY29yZGVkAAAAAAABAAAAE2FsbG9jYXRpb25fcmVjb3JkZWQAAAAAAgAAAAAAAAAMbWVtYmVyX2NvdW50AAAABAAAAAAAAAAAAAAAD3RvdGFsX3NoYXJlX2JwcwAAAAAEAAAAAAAAAAI=",
        "AAAABQAAAJJFbWl0dGVkIGJ5IGByZXNvbHZlX2Rpc3B1dGVfc3BsaXRgIGFuZCBgYXJiaXRlcl9ydWxlX3NwbGl0YCB3aGVuIGEgZGlzcHV0ZWQKY29tbWl0bWVudCB0ZXJtaW5hdGVzIGJ5IGRpdmlkaW5nIHRoZSByZW1haW5pbmcgZXNjcm93IGJhbGFuY2UgKCM0NDMpLgAAAAAAAAAAABNEaXNwdXRlU3BsaXRTZXR0bGVkAAAAAAEAAAAVZGlzcHV0ZV9zcGxpdF9zZXR0bGVkAAAAAAAABAAAAFpXaGV0aGVyIHRoZSBzcGxpdCBjYW1lIGZyb20gcGFydHkgYWdyZWVtZW50IChgU3BsaXRgKSBvciBhbiBhcmJpdGVyIHJ1bGluZyAoYEFyYml0cmF0ZWRgKS4AAAAAAAdvdXRjb21lAAAAB9AAAAAORGlzcHV0ZU91dGNvbWUAAAAAAAEAAABDQ29vcGVyYXRpdmUncyBhZ3JlZWQgb3IgcnVsZWQgc2hhcmUgaW4gYmFzaXMgcG9pbnRzIChgMC4uPTEwXzAwMGApLgAAAAAPY29vcGVyYXRpdmVfYnBzAAAAAAQAAAAAAAAAW0Ftb3VudCB0cmFuc2ZlcnJlZCB0byB0aGUgY29vcGVyYXRpdmUgKGBmbG9vcihlc2Nyb3dfYmFsYW5jZSAqIGNvb3BlcmF0aXZlX2JwcyAvIDEwXzAwMClgKS4AAAAAEmNvb3BlcmF0aXZlX2Ftb3VudAAAAAAACwAAAAAAAABIQW1vdW50IHRyYW5zZmVycmVkIHRvIHRoZSBidXllciAoYGVzY3Jvd19iYWxhbmNlIC0gY29vcGVyYXRpdmVfYW1vdW50YCkuAAAADGJ1eWVyX2Ftb3VudAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAOtFbWl0dGVkIGJ5IGByZWZyZXNoX2Z4X3F1b3RlX3N0YXR1c2Agd2hlbiBgZnhfcXVvdGVfc3RhbGVgIGNoYW5nZXMgKCMyMTApLgpgc2luZ2xlLXZhbHVlYCBpcyB0aGUgbWVhc3VyZWQtY2hlYXBlc3QgZW5jb2RpbmcgZm9yIGEgb25lLWZpZWxkIGV2ZW50CihubyBmaWVsZC1uYW1lIGtleXMgdG8gY2FycnkpOyBzZWUgYGRvY3MvZ2FzLWNvc3RzLm1kYCDCpyJFdmVudCBlbWlzc2lvbiBieQpkYXRhX2Zvcm1hdCIuAAAAAAAAAAATRnhRdW90ZVN0YWxlQ2hhbmdlZAAAAAABAAAAFmZ4X3F1b3RlX3N0YWxlX2NoYW5nZWQAAAAAAAEAAAAAAAAABXN0YWxlAAAAAAAAAQAAAAAAAAAA",
        "AAAABQAAAKxFbWl0dGVkIGJ5IGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgd2hlbiB0aGUgYXJiaXRlciBmYWlscyB0byBydWxlIHdpdGhpbgpgcnVsaW5nX2RlYWRsaW5lYDogZmVlcyBhcmUgcmVmdW5kZWQgYW5kIHRoZSBib25kIGlzIHNwbGl0IGJldHdlZW4gdGhlCmJ1eWVyIGFuZCBjb29wZXJhdGl2ZSAoIzQ0NikuAAAAAAAAABRBcmJpdGVyQm9uZEZvcmZlaXRlZAAAAAEAAAAWYXJiaXRlcl9ib25kX2ZvcmZlaXRlZAAAAAAABQAAACFBcmJpdGVyIHdob3NlIGJvbmQgd2FzIGZvcmZlaXRlZC4AAAAAAAAHYXJiaXRlcgAAAAATAAAAAQAAADBQb3J0aW9uIG9mIHRoZSBmb3JmZWl0ZWQgYm9uZCBwYWlkIHRvIHRoZSBidXllci4AAAAKYnV5ZXJfYm9uZAAAAAAACwAAAAAAAAA2UG9ydGlvbiBvZiB0aGUgZm9yZmVpdGVkIGJvbmQgcGFpZCB0byB0aGUgY29vcGVyYXRpdmUuAAAAAAAQY29vcGVyYXRpdmVfYm9uZAAAAAsAAAAAAAAAIUZlZSBhbW91bnQgcmVmdW5kZWQgdG8gdGhlIGJ1eWVyLgAAAAAAABBidXllcl9mZWVfcmVmdW5kAAAACwAAAAAAAAAnRmVlIGFtb3VudCByZWZ1bmRlZCB0byB0aGUgY29vcGVyYXRpdmUuAAAAABZjb29wZXJhdGl2ZV9mZWVfcmVmdW5kAAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAQZFbWl0dGVkIGJ5IGByZXBsYWNlX29yYWNsZV9jb25maWdgIHdoZW4gYm90aCBwYXJ0aWVzIGNvbnNlbnQgdG8gc3dhcCB0aGUKb3JhY2xlIGFkZHJlc3MgKCMyMTUpLiBUaGUgb2xkIGNvbmZpZyBpcyBub3Qgc3RvcmVkIGFmdGVyIHJlcGxhY2VtZW50OwpzdWJzY3JpYmVycyB0aGF0IG5lZWQgaXQgY2FuIHJlYWQgaXQgZnJvbSB0aGlzIGV2ZW50J3MgY29udGV4dCwgdmlhIHRoZQpwcmV2aW91cyBgaW5pdGlhbGl6ZWAgdHJhbnNhY3Rpb24ncyBhcmd1bWVudHMuAAAAAAAAAAAAFE9yYWNsZUNvbmZpZ1JlcGxhY2VkAAAAAQAAABZvcmFjbGVfY29uZmlnX3JlcGxhY2VkAAAAAAABAAAAAAAAABNuZXdfb3JhY2xlX2NvbnRyYWN0AAAAABMAAAAAAAAAAg==",
        "AAAAAAAABABEcmFmdCAtPiBMb2NrZWQuIFB1bGxzIHRoZSBidXllcidzICoqZGVwb3NpdCoqIGludG8gdGhlIGNvbnRyYWN0IOKAlApgYWR2YW5jZTFfYnBzICsgYWR2YW5jZTJfYnBzYCBvZiBgdG90YWxfYW1vdW50YCwgbm90IHRoZSBmdWxsCmFtb3VudC4gU2VlIG1vZHVsZSBkb2NzIGZvciB3aHkgdGhpcyBjaGFuZ2VkIGZyb20gZWFybGllciB2ZXJzaW9ucwpvZiB0aGlzIGNvbnRyYWN0LCB3aGljaCBlc2Nyb3dlZCBldmVyeXRoaW5nIGhlcmUuCgpSZXF1aXJlcyBidXllciBhdXRoLgoKKipSZWZ1c2VkIG9uY2UgYGRlbGl2ZXJ5X2RlYWRsaW5lYCBoYXMgc3RyaWN0bHkgcGFzc2VkICgjMjc3KSoqOiB0aGUKZGVsaXZlcnkgd2luZG93IGNvdW50cyBmcm9tIGBpbml0aWFsaXplYCwgbm90IGZyb20gdGhpcyBjYWxsIChzZWUKYENvbW1pdG1lbnQ6OmRlbGl2ZXJ5X2RlYWRsaW5lYCBmb3Igd2h5KSwgc28gbG9ja2luZyBhZnRlciBpdCB3b3VsZApidXkgdGhlIGJ1eWVyIGEgc2FtZS1zZWNvbmQgYHJlY2xhaW1fb25fbm9uZGVsaXZlcnlgIGFuZCBhIGZyZWUKYEZvcmZlaXRlZGAgYWdhaW5zdCBhIGNvb3BlcmF0aXZlIHRoYXQgbmV2ZXIgaGFkIHRpbWUgdG8gZGVsaXZlci4KVGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgaXMgc3RpbGwgaW4gdGltZSDigJQgYG5vdyA+IGRlbGl2ZXJ5X2RlYWRsaW5lYAppcyB0aGUgb25seSByZWplY3Rpb24gKGBSZW1haW5kZXJXaW5kb3dQYXNzZWRgL2BDbGFpbVdpbmRvd1Bhc3NlZGAKdXNlIHRoZSBzYW1lIGluY2x1c2l2ZSBjdXQtb2ZmKSwgc28KYGxvY2tfZXhhY3RseV9hdF90aGVfZGVsaXZlcnlfZGVhZGxpbmVfc3RpbGxfc3VjY2VlZHNgIHBpbnMgdGhlCmJvdW5kYXJ5IGZyb20gYm90aCBzaWRlcy4gUmVqZWN0aW5nIGhlcmUgaXMgdGhlIGd1YXJkIGhhbGYgb2YgdGhlCmZpeDsgdGhlIGFsdGVybmF0aXZlIGNvbnNpZGVyZWQgYW5kIG5vdCB0YWtlbiB3YXMgcmUtYW5jaG9yaW5nCmBkZWxpdmVyeV9kZWFkbGluZWAgdG8gYG1heChkZWxpdmVyeV9kZWFkbGluZSwgbG9jAAAABGxvY2sAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABNdXR1YWwgY2FuY2VsbGF0aW9uIOKAlCBQUkQgwqc3OiAiRGVmaW5lZCB1bndpbmQ6IGFkdmFuY2Ugc2V0dGxlZCBwZXIKYWdyZWVkIHNjaGVkdWxlLCByZW1haW5pbmcgZXNjcm93IHJldHVybmVkLCBubyBwZW5hbHR5LCBsb2dnZWQuIgpBbGxvd2VkIGZyb20gYW55IHByZS1kZWxpdmVyeSBzdGF0ZSAoYERyYWZ0YCB0aHJvdWdoCmBSZWFkeUZvckRlbGl2ZXJ5YCkuIE5vdCBmcm9tIGBEZWxpdmVyZWRgIG9ud2FyZCDigJQgYXQgdGhhdCBwb2ludApgc2V0dGxlYCBpcyB0aGUgY29ycmVjdCBwYXRoLCBhbiB1bndpbmQgZG9lc24ndCBhcHBseSBhbnltb3JlLgoKUmVxdWlyZXMgKipib3RoKiogdGhlIGJ1eWVyJ3MgYW5kIHRoZSBjb29wZXJhdGl2ZSdzIGF1dGggaW4gdGhlIHNhbWUKY2FsbCwgc2luY2UgdGhpcyBpcyBtdXR1YWwsIG5vdCB1bmlsYXRlcmFsIOKAlCB1bmxpa2UgYHJlY2xhaW1fKmAsCndoaWNoIGlzIHRoZSBidXllcidzIHVuaWxhdGVyYWwgcmlnaHQgb25jZSBhIGNsYWltIHdpbmRvdyBsYXBzZXMgb24KaXRzIG93bi4KCiJBZHZhbmNlIHNldHRsZWQgcGVyIGFncmVlZCBzY2hlZHVsZSwgbm8gcGVuYWx0eSI6IHdoYXRldmVyJ3MKYWxyZWFkeSBiZWVuIGNsYWltZWQgc3RheXMgd2l0aCB0aGUgY29vcGVyYXRpdmUg4oCUIHRoaXMgZG9lc24ndCBjbGF3CmFueXRoaW5nIGJhY2suICJSZW1haW5pbmcgZXNjcm93IHJldHVybmVkIjogd2hhdGV2ZXIncyBzdGlsbCBpbiB0aGUKY29udHJhY3QgKHplcm8sIGlmIG5vdGhpbmcgd2FzIGV2ZXIgbG9ja2VkKSBnb2VzIGJhY2sgdG8gdGhlIGJ1eWVyLAp2aWEgdGhlIHNhbWUgYmFsYW5jZS1iYXNlZCB0cmFuc2ZlciBgc2V0dGxlYCB1c2VzLCBzbyBpdCdzIGNvcnJlY3QKcmVnYXJkbGVzcyBvZiBjbGFpbS9yZWNsYWltIGhpc3Rvcnkgb3IgaG93IG11Y2ggb2YgdGhlIGRlcG9zaXQgdnMuCnJlbWFpbmRlciBoYWQgYmVlbiBmdW5kZWQuICJMb2dnZWQiOiB0aGUgc3RhdGUgdHJhbnNpdGlvbiBhbmQgdGhlCnRyYW5zZmVyIGJvdGggbGFuZCBvbiB0AAAABmNhbmNlbAAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABEZWxpdmVyZWQgLT4gU2V0dGxlZC4gU3BsaXRzIHRoZSBjb250cmFjdCdzIHJlbWFpbmluZyB0b2tlbiBiYWxhbmNlCih0aGUgZnVuZGVkIHJlbWFpbmRlciDigJQgYWR2YW5jZXMgYWxyZWFkeSBsZWZ0IHRoZSBjb250cmFjdCB2aWEKYGNsYWltX3RyYW5jaGVgL2ByZWNsYWltX3RyYW5jaGVgIGJ5IHRoaXMgcG9pbnQpIGJldHdlZW4gdGhlCmNvb3BlcmF0aXZlIGFuZCBhIHNob3J0ZmFsbCByZWZ1bmQgdG8gdGhlIGJ1eWVyLCBwZXIKYGNvbmZpcm1fZGVsaXZlcnlgJ3MgYHNldHRsZW1lbnRfYnBzYC4KCiJBZHZhbmNlIG5vdCBjbGF3ZWQgYmFjayIgKFBSRCDCpzcsIHBhcnRpYWwgZGVsaXZlcnkpOiB3aGF0ZXZlciB0aGUKY29vcGVyYXRpdmUgYWxyZWFkeSBjbGFpbWVkIHZpYSBgY2xhaW1fYWR2YW5jZV8xYC9gY2xhaW1fYWR2YW5jZV8yYApzdGF5cyB0aGVpcnMgcmVnYXJkbGVzcyBvZiB0aGUgZmluYWwgYHNldHRsZW1lbnRfYnBzYCDigJQgdGhpcyBvbmx5CmFkanVzdHMgdGhlICpyZW1haW5kZXIqIHBheW1lbnQuIGBhZGp1c3RlZF90b3RhbCA9IHRvdGFsX2Ftb3VudCAqCnNldHRsZW1lbnRfYnBzIC8gMTBfMDAwYCBpcyB0aGUgZnVsbCBjb250cmFjdCB2YWx1ZSB0aGUgZGVsaXZlcnkKYWN0dWFsbHkgZWFybmVkOyBzdWJ0cmFjdGluZyB3aGF0IHRoZSBjb29wZXJhdGl2ZSBhbHJlYWR5IGNsYWltZWQKZ2l2ZXMgd2hhdCdzIHN0aWxsIG93ZWQgdG8gdGhlbSBmcm9tIHRoZSByZW1haW5kZXIgKGZsb29yZWQgYXQKemVybywgc2luY2UgY2xhaW1lZCBhZHZhbmNlcyBhcmUgbmV2ZXIgY2xhd2VkIGJhY2sgZXZlbiBpZiBhIHNldmVyZQpzaG9ydGZhbGwgbWVhbnMgdGhleSB0ZWNobmljYWxseSBvdmVyLWVhcm5lZCBhbHJlYWR5KS4gV2hhdGV2ZXIgb2YKdGhlIHJlbWFpbmRlciBiYWxhbmNlIGlzbid0IG93ZWQgZ29lcyBiYWNrIHRvIHRoZSBidXllciBhcyBhCnNob3J0ZmFsbCByZWZ1bmQuCgoqKlJlcXVpcmVzIGJvdGggYWR2YW5jZSB0cmFuY2hlcyBhbHJlYWR5IHJlc29sdmVkKiogKGVhY2ggAAAABnNldHRsZQAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAADhObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgAAAApnZXRfc3RhdHVzAAAAAAAAAAAAAQAAA+kAAAfQAAAABlN0YXR1cwAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABDcmVhdGVzIHRoZSBjb21taXRtZW50IGluIGBEcmFmdGAuIE5vIGZ1bmRzIG1vdmUgeWV0LgoKUmVxdWlyZXMgdGhlIGJ1eWVyJ3MgYXV0aCBiZWNhdXNlIHRoZXkncmUgdGhlIG9uZSBjb21taXR0aW5nIHRvIGEKZnV0dXJlIGRlcG9zaXQg4oCUIHRoZSBjb29wZXJhdGl2ZSBhbmQgd2FyZWhvdXNlIG9wZXJhdG9yIGRvbid0IG5lZWQKdG8gY28tc2lnbiBjb250cmFjdCBjcmVhdGlvbiBpdHNlbGYsIG9ubHkgdGhlIHN0YXRlIHRyYW5zaXRpb25zCnRoYXQgbWF0dGVyIHRvIHRoZW0gKGBtYXJrX2NoZWNrcG9pbnRgLCBgY29uZmlybV9kZWxpdmVyeWApLgoKVGhlIHRocmVlIHBhcnR5IGFkZHJlc3NlcyBhcmUgKm5vdCogcmVxdWlyZWQgdG8gYmUgZGlzdGluY3QsIG9uCnB1cnBvc2UuIFJvbGUgc2VwYXJhdGlvbiBpcyBlbmZvcmNlZCB3aGVyZSBpdCBtYXR0ZXJzIOKAlCBhdCBlYWNoCnN0YXRlIHRyYW5zaXRpb24sIGJ5IHRoYXQgcm9sZSdzIG93biBgcmVxdWlyZV9hdXRoKClgIOKAlCByYXRoZXIgdGhhbgpieSBhIGRpc3RpbmN0bmVzcyBjaGVjayBoZXJlLiBDb2xsYXBzaW5nIGJ1eWVyLCBjb29wZXJhdGl2ZSBhbmQKd2FyZWhvdXNlIG9udG8gb25lIHByaW5jaXBhbCBpcyBhIGxlZ2l0aW1hdGUgZGVwbG95bWVudCBjaG9pY2UgKGEKY29vcGVyYXRpdmUgdGhhdCBhbHNvIHJ1bnMgdGhlIHdhcmVob3VzZSwgb3IgYSBtaW5pbWFsIHNpbmdsZS1zaWduZXIKdmFsaWRhdGlvbiBkZXBsb3ltZW50KTsgYGluaXRpYWxpemVgIHJlY29yZHMgdGhlIHBhcnRpZXMgaXQgaXMgaGFuZGVkCmFuZCBkb2VzIG5vdCBzZWNvbmQtZ3Vlc3MgdGhlbS4gVGhlIGNvbnNlcXVlbmNlIGlzIGFjY2VwdGVkLCBub3QKaGlkZGVuOiB3aXRoIG9uZSBwcmluY2lwYWwgaW4gYWxsIHRocmVlIHJvbGVzIGV2ZXJ5IG11bHRpLXBhcnR5CmNvbnNlbnQgZ2F0ZSByZWR1Y2VzIHRvIHRoYXQgc2luZ2xlIHNpZ25lci4gU2VlIHRoZSB0ZXN0cwpgaW5pdGlhbGl6ZV9hbGxvd3NfYnV5ZXJfY29vcGVyYXRpdmVfYW5kX3dhcmVob3VzZV90AAAACmluaXRpYWxpemUAAAAAAAYAAAAAAAAABWJ1eWVyAAAAAAAAEwAAAAAAAAALY29vcGVyYXRpdmUAAAAAEwAAAAAAAAASd2FyZWhvdXNlX29wZXJhdG9yAAAAAAATAAAAAAAAAAV0b2tlbgAAAAAAABMAAAAAAAAABXRlcm1zAAAAAAAH0AAAAA9Db21taXRtZW50VGVybXMAAAAAAAAAAA1vcmFjbGVfY29uZmlnAAAAAAAD6AAAB9AAAAAMT3JhY2xlQ29uZmlnAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAARFSZWFkcyB0aGUgY3VycmVudCByYXRlIGZvciB0aGlzIGNvbW1pdG1lbnQncyBjb25maWd1cmVkIG9yYWNsZQphc3NldCwgZW5mb3JjaW5nIHRoZSBzdGFsZW5lc3MgYm91bmQuIEEgcHVyZSByZWFkIGFnYWluc3QKUmVmbGVjdG9yJ3Mgb3duIHN0b3JlZCBoaXN0b3J5LCBub3QgYSBzdGF0ZSB0cmFuc2l0aW9uIOKAlCBjYWxsYWJsZQppbiBhbnkgc3RhdHVzLCBpbmNsdWRpbmcgYWZ0ZXIgYFNldHRsZWRgLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcGVybWlzc2lvbmxlc3MgcmVhZC4AAAAAAAALb3JhY2xlX3JhdGUAAAAAAAAAAAEAAAPpAAAH0AAAAApPcmFjbGVSYXRlAAAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA6hBbmNob3JzIGFuIGFkZGl0aW9uYWwgMzItYnl0ZSBldmlkZW5jZSBkaWdlc3Qgb24gY2hhaW4gd2hpbGUgdGhlCmNvbW1pdG1lbnQgaXMgaW4gYFN0YXR1czo6RGlzcHV0ZWRgICgjNDQ1KS4KCk9ubHkgdGhlIDMyLWJ5dGUgaGFzaCAoZS5nLiBTSEEtMjU2IG9mIGFuIG9mZi1jaGFpbiBldmlkZW5jZSBidW5kbGUpIGlzCnJlY29yZGVkIG9uIGNoYWluOyByYXcgZG9jdW1lbnRzIHN0YXkgb2ZmLWNoYWluIHNvIFBJSSByZW1haW5zIGVyYXNhYmxlCnVuZGVyIE5EUEEuIFRvdGFsIGFuY2hvcmVkIGRpZ2VzdHMgYWNyb3NzIHRoZSBjb21taXRtZW50IGFyZSBjYXBwZWQgYXQKYE1BWF9ESVNQVVRFX0VWSURFTkNFYC4KCioqQXV0aCoqOiBhbnkgb25lIG5hbWVkIHBhcnR5IChgY2FsbGVyLnJlcXVpcmVfYXV0aCgpYDsgYGNhbGxlcmAgbXVzdAplcXVhbCBgYnV5ZXJgLCBgY29vcGVyYXRpdmVgLCBvciBgd2FyZWhvdXNlX29wZXJhdG9yYCkuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgLCBgY2FsbGVyYCBtdXN0IGJlIGEKbmFtZWQgcGFydHksIGFuZCBmZXdlciB0aGFuIGBNQVhfRElTUFVURV9FVklERU5DRWAgZGlnZXN0cyBhbmNob3JlZC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBEaXNwdXRlZGAuCi0gW2BFcnJvcjo6Tm90QVBhcnR5YF0g4oCUIGBjYWxsZXJgIGlzIG5vdCB0aGUgYnV5ZXIsIGNvb3BlcmF0aXZlLCBvciB3YXJlaG91c2Ugb3BlcmF0b3IuCi0gW2BFcnJvcjo6RXZpZGVuY2VDYXBSZWFjaGVkYF0g4oCUIGBNQVhfRElTUFVURV9FVklERU5DRWAgZGlnZXN0cyBoYXZlIGFscmVhZHkgYmVlbiBhbmNob3JlZC4AAAAMYWRkX2V2aWRlbmNlAAAAAgAAAAAAAAAGY2FsbGVyAAAAAAATAAAAAAAAAA1ldmlkZW5jZV9oYXNoAAAAAAAD7gAAACAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABEaXNwdXRlIGZsYWdnaW5nIChQUkQncyBtdXN0LWhhdmUgImRpc3B1dGUgZmxhZ2dpbmcgd2l0aCBkZWZpbmVkCmVzY2FsYXRpb24iKS4gQW55ICoqb25lKiogb2YgdGhlIHRocmVlIG5hbWVkIHBhcnRpZXMg4oCUIGBmbGFnZ2VyYAptdXN0IGVxdWFsIGBidXllcmAsIGBjb29wZXJhdGl2ZWAsIG9yIGB3YXJlaG91c2Vfb3BlcmF0b3JgIOKAlCBjYW4KZnJlZXplIHRoZSBjb21taXRtZW50IGJ5IG1vdmluZyBpdCB0byBgU3RhdHVzOjpEaXNwdXRlZGAsIHdoaWNoCmJsb2NrcyBldmVyeSBvdGhlciBzdGF0ZS1jaGFuZ2luZyBjYWxsIGJ5IGNvbnN0cnVjdGlvbjogZXZlcnkgb25lCm9mIHRoZW0gbWF0Y2hlcyBhIHNwZWNpZmljIHJlcXVpcmVkIHN0YXR1cyAob3Igc2V0IG9mIHN0YXR1c2VzKQphbmQgYERpc3B1dGVkYCBpcyBuZXZlciBhbW9uZyB0aGVtLgoKVGhpcyBjb250cmFjdCBzdGlsbCBkb2Vzbid0IGFyYml0cmF0ZSAqd2hhdCogdGhlIGRpc3B1dGUgaXMgYWJvdXQK4oCUIHNlZSB0aGUgbW9kdWxlIGRvYydzIGV4cGxhbmF0aW9uIG9mIHdoeSB0aGF0J3MgYSBkZWxpYmVyYXRlCm5vbi1nb2FsLCBub3QgYW4gb3ZlcnNpZ2h0LiBXaGF0IHRoaXMgYnV5cyBpcyB0aGUgImZsYWdnaW5nIiBoYWxmCm9ubHk6IGEgdW5pbGF0ZXJhbCBwYXVzZSwgc28gYSBjb250ZXN0ZWQgc2l0dWF0aW9uIGRvZXNuJ3QgbGV0CnNvbWUgb3RoZXIgZGVhZGxpbmUtdHJpZ2dlcmVkIGZ1bmN0aW9uIChlLmcuIGBzZXR0bGVgLApgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgKSBydW4gdG8gYSBjb25jbHVzaW9uIHdoaWxlIGl0J3MgYmVpbmcKc29ydGVkIG91dCBvZmYtY2hhaW4uIFJlYWNoYWJsZSBmcm9tIGFueSBzdGF0ZSB3aXRoIGZ1bmRzIGFscmVhZHkKYXQgc3Rha2Ugb3IgYSBjbGFpbSBvdXRzdGFuZGluZyAoYExvY2tlZGAgdGhyb3VnaCBgRGVsaXZlcmVkYCkg4oCUCm5vdCBgRHJhZnRgIChub3RoaW5nIGVzY3Jvd2VkIHlldCB0byBmcmVlemUpIGFuZCBub3QgYW55IHRlcm1pbmFsCnN0YXR1cyBvciBgRGlzcHV0AAAADGZsYWdfZGlzcHV0ZQAAAAMAAAAAAAAAB2ZsYWdnZXIAAAAAEwAAAAAAAAALcmVhc29uX2NvZGUAAAAD6AAAAAQAAAAAAAAADWV2aWRlbmNlX2hhc2gAAAAAAAPoAAAD7gAAACAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABCdXllciBlc2Nyb3dzIGB0b3RhbF9hbW91bnQgLSBkZXBvc2l0YCDigJQgdGhlIHNlY29uZCBoYWxmIG9mCnR3by1waGFzZSBmdW5kaW5nLiBNdXN0IGhhcHBlbiB3aXRoaW4gdGhlIHdpbmRvdwpgcmVhZHlfZm9yX2RlbGl2ZXJ5YCBvcGVuZWQsIG9yIGl0J3MgYSBkZWZhdWx0IChzZWUKYGV4cGlyZV9yZW1haW5kZXJfd2luZG93YCkuIFJlcXVpcmVzIGJ1eWVyIGF1dGgg4oCUIHRoaXMgaXMgbmV3Cm1vbmV5IHRoZSBidXllciBzcGVjaWZpY2FsbHkgb3dlcy4KClRoZSB3aW5kb3cncyBlbmQgaXMgKippbmNsdXNpdmUgb2YgYHJlbWFpbmRlcl9kZWFkbGluZWAgaXRzZWxmKio6CmBub3cgPiByZW1haW5kZXJfZGVhZGxpbmVgIGlzIHRoZSBvbmx5IHJlamVjdGlvbiwgc28gYSBwYXltZW50CmxhbmRpbmcgaW4gdGhlIGRlYWRsaW5lIHNlY29uZCBzdGlsbCBjb3VudHMuCmBleHBpcmVfcmVtYWluZGVyX3dpbmRvd2AgbmVlZHMgc3RyaWN0bHkgbW9yZSB0aGFuIHRoZSBkZWFkbGluZSwKd2hpY2ggaXMgd2hhdCBrZWVwcyB0aGUgYm91bmRhcnkgZnJvbSBiZWluZyBhbWJpZ3VvdXMg4oCUIHRoZSB0d28KY2FsbHMgYXJlIG5ldmVyIGJvdGggbGVnYWwgYXQgdGhlIHNhbWUgdGltZXN0YW1wLgoKKipBIHplcm8gcmVtYWluZGVyIGlzIGFscmVhZHkgZnVuZGVkICgjMjc1KSoqOiB3aGVuCmBhZHZhbmNlMV9icHMgKyBhZHZhbmNlMl9icHMgPT0gMTBfMDAwYCwgYGxvY2tgIGhhcyBlc2Nyb3dlZCB0aGUKd2hvbGUgYHRvdGFsX2Ftb3VudGAsIGByZWFkeV9mb3JfZGVsaXZlcnlgIG1hcmtlZCB0aGUgcmVtYWluZGVyCmZ1bmRlZCBvbiB0aGUgYnV5ZXIncyBiZWhhbGYsIGFuZCB0aGlzIGNhbGwgcmVmdXNlcyB3aXRoCmBSZW1haW5kZXJBbHJlYWR5RnVuZGVkYCBpbnN0ZWFkIG9mIHRyYW5zZmVycmluZyB6ZXJvIHRva2Vucy4gVGhlCmRlYWwgY2FuIGdvIHN0cmFpZ2h0IHRvIGBjb25maXJtX2RlbGl2ZXJ5YCDigJQgbm8gbm8tb3AgY2FsbCBpcwpyZXF1aXJlZCwgYW5kIG5vbmUgY2FuIGJlIGhlbGQgYWdhaW5zAAAADmZ1bmRfcmVtYWluZGVyAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAHZUaGUgcmVjb3JkZWQgYWxsb2NhdGlvbiBsZWRnZXIsIGlmIGBzZXRfYWxsb2NhdGlvbmAgaGFzIHJ1bi4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAAOZ2V0X2FsbG9jYXRpb24AAAAAAAAAAAABAAAD6QAAA+oAAAfQAAAAEEFsbG9jYXRpb25NZW1iZXIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAUJObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgcmV0dXJucyB0aGUgZnVsbCBjb21taXRtZW50IHN0YXRlLgoKS2VwdCBmb3IgYmFja3dhcmQgY29tcGF0aWJpbGl0eTogZXhpc3RpbmcgY2xpZW50cyByZWFkIHRoaXMgc3RvcmFnZQpzdHJ1Y3QgZGlyZWN0bHksIGFuZCBpdCByZW1haW5zIHRoZSBjYW5vbmljYWwgb24tY2hhaW4gcmVjb3JkLiBOZXcKY2xpZW50cyBzaG91bGQgcHJlZmVyIFtgU2VsZjo6Z2V0X2NvbW1pdG1lbnRfdmlld2BdLCB3aG9zZSBzaGFwZSBpcwp2ZXJzaW9uZWQgaW5kZXBlbmRlbnRseSBvZiB0aGUgc3RvcmFnZSBsYXlvdXQuAAAAAAAOZ2V0X2NvbW1pdG1lbnQAAAAAAAAAAAABAAAD6QAAB9AAAAAKQ29tbWl0bWVudAAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABCdXllci1wb3NpdGlvbiBhc3NpZ25hYmlsaXR5IChQUkQgwqc0LjgpOiB0cmFuc2ZlcnMgYGJ1eWVyYCB0bwpgbmV3X2J1eWVyYC4gRGVsaWJlcmF0ZWx5ICoqbm90KiogYSBtYXJrZXQg4oCUIHRoZXJlJ3Mgbm8gb3JkZXIgYm9vaywKbm8gbGlzdGluZywgbm8gb24tY2hhaW4gcHJpY2UgZGlzY292ZXJ5IGhlcmUsIGp1c3QgYSBub3ZhdGlvbiBvZgp3aG8gaG9sZHMgdGhlIHBvc2l0aW9uLiBObyBmdW5kcyBtb3ZlOyB0aGlzIG9ubHkgZXZlciByZXdyaXRlcyB3aG8KYGJ1eWVyYCByZWZlcnMgdG8gZm9yIGV2ZXJ5IGZ1dHVyZSBgcmVjbGFpbV8qYC9gY2FuY2VsYC8KYGZ1bmRfcmVtYWluZGVyYCBhdXRoIGNoZWNrLgoKUmVxdWlyZXMgKip0aHJlZSoqIHNpZ25hdHVyZXMgaW4gdGhlIHNhbWUgY2FsbCwgbm90IHR3bzogdGhlCmN1cnJlbnQgYnV5ZXIncyAodGhleSdyZSBnaXZpbmcgdXAgdGhlIHBvc2l0aW9uKSwgdGhlCmNvb3BlcmF0aXZlJ3MgKFBSRCdzIGV4cGxpY2l0ICJ3aXRoIGNvb3BlcmF0aXZlIGNvbnNlbnQiKSwgYW5kIHRoZQpuZXcgYnV5ZXIncy4gVGhhdCB0aGlyZCBvbmUgaXNuJ3QgbmFtZWQgaW4gdGhlIFBSRCBsaW5lIHRoaXMKaW1wbGVtZW50cywgYnV0IGxlYXZpbmcgaXQgb3V0IHdvdWxkIGxldCB0aGUgY3VycmVudCBidXllciBhbmQKY29vcGVyYXRpdmUgc2FkZGxlIGEgdGhpcmQgcGFydHkgd2l0aCBhIHBvc2l0aW9uIOKAlCBpbmNsdWRpbmcgaXRzCm9ibGlnYXRpb25zIOKAlCB3aXRob3V0IHRoYXQgcGFydHkgZXZlciBhZ3JlZWluZyB0byB0YWtlIGl0IG9uLiBUd28KY29uc2VudHMgd2hlcmUgdGhlIFBSRCBhc2tlZCBmb3IgdHdvIHdvdWxkIGJlIHRoZSBzbWFsbGVyIGNoYW5nZTsKdGhyZWUgaXMgdGhlIHNhZmVyIG9uZSwgYW5kIHNhZmV0eSB3aW5zIGhlcmUuCgpSZWFjaGFibGUgZnJvbSB0aGUgc2FtZSBzdGF0ZXMgYXMgYGNhbmNlbGAgKGBEcmFmdGAgdGhyb3VnaApgUmVhZHlGb3JEZWxpdmVyeWApIGFuZCBmb3IgdGhlIHNhbWUgcmVhc29uOiBwYXN0IGBEZWxpdmVyAAAADnJlYXNzaWduX2J1eWVyAAAAAAABAAAAAAAAAAluZXdfYnV5ZXIAAAAAAAATAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABDb29wZXJhdGl2ZS1hdXRob3JlZCByZWNvcmQgb2YgbWVtYmVyIGZhcm1lcnMnIGVudGl0bGVtZW50IHNoYXJlcwrigJQgUFJEJ3MgIm1lbWJlciBhbGxvY2F0aW9uIGxlZGdlciBjYXB0dXJlIGF0IGxvY2staW4uIiAqKlJlY29yZC0Kb25seSBpbiB2MSoqOiBgc2V0dGxlYCBzdGlsbCBwYXlzIHRoZSBjb29wZXJhdGl2ZSB3YWxsZXQgYSBsdW1wCnN1bTsgdGhpcyBkb2Vzbid0IHByby1yYXRlIGFuIG9uLWNoYWluIHBheW91dCBhY3Jvc3MgbWVtYmVycy4gVGhhdAptYXRjaGVzIFBSRCDCpzQuOSdzIG93biBzdGF0ZWQgdjEgZGVmYXVsdCAoVHJhbnNwYXJlbmN5IExhZGRlcgpSdW5nIDEg4oCUICJQYXltZW50IHNldHRsZXMgdG8gdGhlIGNvb3BlcmF0aXZlIHdhbGxldC4gRWFjaAptZW1iZXIncyBlbnRpdGxlbWVudCBpcyBvbiBjaGFpbiBhbmQgcmVhZGFibGU7IG1lbWJlcnMgcmVjZWl2ZSBhbgpTTVMgc3RhdGluZyB0aGVpciBzaGFyZSIpIOKAlCBub3QgYW4gb3BlbiBxdWVzdGlvbiB0aGlzIGNvbnRyYWN0CmRlZmVycmVkLCBidXQgdGhlIGRvY3VtZW50ZWQgZGVmYXVsdC4gUHJvLXJhdGVkIG9uLWNoYWluIHBheW91dAooUnVuZyAyKykgd291bGQgbmVlZCByZWFsIGRlc2lnbiB3b3JrIChOIHRva2VuIHRyYW5zZmVycyBpbnN0ZWFkCm9mIG9uZSwgcm91bmRpbmctcmVtYWluZGVyIGhhbmRsaW5nKSBhbmQgaXNuJ3QgYnVpbHQuCgpPbmUtdGltZSBhbmQgaW1tdXRhYmxlIG9uY2Ugc2V0IOKAlCBubyBhbWVuZCBmdW5jdGlvbiBleGlzdHMuCmBtZW1iZXJzYCBtdXN0IGJlIG5vbi1lbXB0eSwgbWF5IGhvbGQgYXQgbW9zdApgTUFYX0FMTE9DQVRJT05fTUVNQkVSU2AgZW50cmllcywgYW5kIHRoZSBzaGFyZXMgbXVzdCBzdW0gdG8gYXQKbW9zdCAxMF8wMDAgYnBzLgpEZWxpYmVyYXRlbHkgKipub3QqKiByZXF1aXJlZCBiZWZvcmUgYGxvY2tgOiBhIHNvbG8tZmFybWVyCmNvbW1pdG1lbnQgd2l0aCBubyBjb29wZXJhdGl2ZSBwb29saW5nIHNob3VsZG4ndCBiZSBmb3JjZWQgdGhyb3VnaAphIGxlZGdlAAAADnNldF9hbGxvY2F0aW9uAAAAAAABAAAAAAAAAAdtZW1iZXJzAAAAA+oAAAfQAAAAEEFsbG9jYXRpb25NZW1iZXIAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA4VDb29wZXJhdGl2ZSBjbGFpbXMgdHJhbmNoZSAxLCBpZiB3aXRoaW4gdGhlIHdpbmRvdy4gUmVxdWlyZXMKY29vcGVyYXRpdmUgYXV0aC4KCkJvdW5kYXJ5ICgjMTExKTogIndpdGhpbiIgaXMgaW5jbHVzaXZlIG9mIHRoZSBkZWFkbGluZSBpbnN0YW50IOKAlApgY2xhaW1fdHJhbmNoZWAgcmVqZWN0cyBvbmx5IHdoZW4gYHRpbWVzdGFtcCA+IGFkdmFuY2UxX2RlYWRsaW5lYCwgc28KYGFkdmFuY2UxX2RlYWRsaW5lYCBpdHNlbGYgaXMgc3RpbGwgY2xhaW1hYmxlLCBhbmQgaXQgaXMgdGhlIGxhc3QKaW5zdGFudCB0aGF0IGlzLiBQaW5uZWQgYnkgYHRlc3RzL2RlYWRsaW5lX2JvdW5kYXJ5LnJzYC4KCioqV2hhdCBpdCBjaGFuZ2VzKio6IHNldHMgYENvbW1pdG1lbnQ6OmFkdmFuY2UxX2NsYWltZWQgPSB0cnVlYCwKdHJhbnNmZXJzIGBhZHZhbmNlMV9icHMgKiB0b3RhbF9hbW91bnQgLyAxMF8wMDBgIGZyb20gZXNjcm93IHRvCnRoZSBjb29wZXJhdGl2ZS4gU3RhdHVzIGRvZXMgbm90IGNoYW5nZS4KCiMgRXJyb3JzCgotIGBOb3RJbml0aWFsaXplZGAg4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gYE5vdFlldE9wZW5lZGAg4oCUIGByZWxlYXNlX2FkdmFuY2VfMWAgaGFzIG5vdCBiZWVuIGNhbGxlZDsgdGhlCndpbmRvdyBoYXMgbmV2ZXIgb3BlbmVkIChgYWR2YW5jZTFfZGVhZGxpbmUgPT0gMGApLgotIGBBbHJlYWR5Q2xhaW1lZGAg4oCUIHRyYW5jaGUgMSBoYXMgYWxyZWFkeSBiZWVuIGNsYWltZWQuCi0gYEFscmVhZHlFeHBpcmVkYCDigJQgdHJhbmNoZSAxIGhhcyBhbHJlYWR5IGJlZW4gcmVjbGFpbWVkIGJ5IHRoZSBidXllci4KLSBgQ2xhaW1XaW5kb3dQYXNzZWRgIOKAlCBgbm93ID4gYWR2YW5jZTFfZGVhZGxpbmVgOyB0aGUgd2luZG93IGhhcyBjbG9zZWQuAAAAAAAAD2NsYWltX2FkdmFuY2VfMQAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAq1Db29wZXJhdGl2ZSBjbGFpbXMgdHJhbmNoZSAyLCBpZiB3aXRoaW4gdGhlIHdpbmRvdy4gUmVxdWlyZXMKY29vcGVyYXRpdmUgYXV0aCDigJQgc2FtZSBtZWNoYW5pY3MgYXMgYGNsYWltX2FkdmFuY2VfMWAsIGluY2x1ZGluZyBpdHMKaW5jbHVzaXZlIGBhZHZhbmNlMl9kZWFkbGluZWAgYm91bmRhcnkgKCMxMTEpLgoKKipXaGF0IGl0IGNoYW5nZXMqKjogc2V0cyBgQ29tbWl0bWVudDo6YWR2YW5jZTJfY2xhaW1lZCA9IHRydWVgLAp0cmFuc2ZlcnMgYGFkdmFuY2UyX2JwcyAqIHRvdGFsX2Ftb3VudCAvIDEwXzAwMGAgZnJvbSBlc2Nyb3cgdG8gdGhlCmNvb3BlcmF0aXZlLiBTdGF0dXMgZG9lcyBub3QgY2hhbmdlLgoKIyBFcnJvcnMKCi0gYE5vdEluaXRpYWxpemVkYCDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBgTm90WWV0T3BlbmVkYCDigJQgYHJlbGVhc2VfYWR2YW5jZV8yYCBoYXMgbm90IGJlZW4gY2FsbGVkLgotIGBBbHJlYWR5Q2xhaW1lZGAg4oCUIHRyYW5jaGUgMiBoYXMgYWxyZWFkeSBiZWVuIGNsYWltZWQuCi0gYEFscmVhZHlFeHBpcmVkYCDigJQgdHJhbmNoZSAyIGhhcyBhbHJlYWR5IGJlZW4gcmVjbGFpbWVkIGJ5IHRoZSBidXllci4KLSBgQ2xhaW1XaW5kb3dQYXNzZWRgIOKAlCBgbm93ID4gYWR2YW5jZTJfZGVhZGxpbmVgOyB0aGUgd2luZG93IGhhcyBjbG9zZWQuAAAAAAAAD2NsYWltX2FkdmFuY2VfMgAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAnxBZHZhbmNlMVJlbGVhc2VkIC0+IENoZWNrcG9pbnRQYXNzZWQuIFJlcXVpcmVzIHRoZSB3YXJlaG91c2UKb3BlcmF0b3IncyBhdHRlc3RhdGlvbiDigJQgdGhpcyBpcyBhIGp1ZGdtZW50IGNhbGwsIG5vdCBhIG1lY2hhbmljYWwKc3RhdGUgYWR2YW5jZSwgc28gdW5saWtlIG9wZW5pbmcgYW4gYWR2YW5jZSB0cmFuY2hlIGl0ICppcyoKYXV0aC1nYXRlZC4gSW5kZXBlbmRlbnQgb2Ygd2hldGhlciB0cmFuY2hlIDEgaGFzIGFjdHVhbGx5IGJlZW4KY2xhaW1lZCB5ZXQg4oCUIGNyb3AgcHJvZ3Jlc3MgZG9lc24ndCB3YWl0IG9uIHBhcGVyd29yay4KCioqQXV0aCoqOiB3YXJlaG91c2Ugb3BlcmF0b3IgKGB3YXJlaG91c2Vfb3BlcmF0b3IucmVxdWlyZV9hdXRoKClgKS4KKipQcmVjb25kaXRpb24qKjogY29tbWl0bWVudCBtdXN0IGJlIGluIGBBZHZhbmNlMVJlbGVhc2VkYC4KKipTdGF0ZSBjaGFuZ2VzKio6IHRyYW5zaXRpb25zIHRvIGBDaGVja3BvaW50UGFzc2VkYC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBBZHZhbmNlMVJlbGVhc2VkYC4AAAAPbWFya19jaGVja3BvaW50AAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABSZXNvbHZlcyBhIGRpc3B1dGUgYnkgdW5hbmltb3VzIGNvbnNlbnQg4oCUICoqYWxsIHRocmVlKiogbmFtZWQKcGFydGllcycgYXV0aCwgbm90IGEgbWFqb3JpdHkgb3IgYW55IHNpbmdsZSBvbmUsIHNpbmNlIHJlc3VtaW5nCmlzIHRoZSBtaXJyb3Igb2YgYGZsYWdfZGlzcHV0ZWAncyB1bmlsYXRlcmFsIGZyZWV6ZSBhbmQgc2hvdWxkbid0Cml0c2VsZiBiZSB1bmlsYXRlcmFsLiBSZXN0b3JlcyBgc3RhdHVzYCB0byBleGFjdGx5IHdoYXRldmVyIGl0CndhcyB0aGUgbW9tZW50IGBmbGFnX2Rpc3B1dGVgIHJhbi4gSWYgYXJiaXRyYXRpb24gd2FzIGluaXRpYXRlZCBvcgphY2NlcHRlZCBiZWZvcmUgdGhpcyBlYXJseSBzZXR0bGVtZW50LCBlc2Nyb3dlZCBhcmJpdHJhdGlvbiBmZWVzIGFyZQpyZWZ1bmRlZCB0byB0aGUgcGFydGllcyB3aG8gcGFpZCB0aGVtIGFuZCBhbnkgcG9zdGVkIGFyYml0ZXIgYm9uZCBpcwpyZXR1cm5lZCB0byB0aGUgYXJiaXRlciAoIzQ0NikuCgoqKkRlYWRsaW5lLWZyZWUgb24gcHVycG9zZSoqOiB1bmxpa2UgYGV4cGlyZV9kaXNwdXRlX3dpbmRvd2AsIHRoaXMKY2FycmllcyBubyBgZGlzcHV0ZV9kZWFkbGluZWAgY2hlY2sgYXQgYWxsLCBzbyBpdCBzdGF5cyBjYWxsYWJsZSBpbgp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiBhbmQgYWZ0ZXIgaXQuIFVuYW5pbW91cyBjb25zZW50IGlzIHRoZQpvbmx5IGdhdGUg4oCUIHRoZSB0aW1lb3V0IGV4aXN0cyB0byBicmVhayBhIGRlYWRsb2NrLCBuZXZlciB0byB0YWtlCnRoZSBkZWNpc2lvbiBhd2F5IGZyb20gdGhyZWUgcGFydGllcyB3aG8gaGF2ZSBhbHJlYWR5IGFncmVlZC4KCioqQXV0aCoqOiBhbGwgdGhyZWUgbmFtZWQgcGFydGllcyAoYGJ1eWVyYCwgYGNvb3BlcmF0aXZlYCwgYHdhcmVob3VzZV9vcGVyYXRvcmApLApkZWR1cGxpY2F0ZWQg4oCUIGEgc2luZ2xlIGFkZHJlc3MgaG9sZGluZyBtdWx0aXBsZSByb2xlcyBvbmx5IHNpZ25zIG9uY2UuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgAAAAD3Jlc29sdmVfZGlzcHV0ZQAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABSZWFkeUZvckRlbGl2ZXJ5IC0+IERlbGl2ZXJlZC4gV2FyZWhvdXNlLW9wZXJhdG9yLWF0dGVzdGVkLCBzYW1lCnJlYXNvbmluZyBhcyBgbWFya19jaGVja3BvaW50YC4gUmVxdWlyZXMgdGhlIHJlbWFpbmRlciB0byBhbHJlYWR5CmJlIGZ1bmRlZCDigJQgZGVsaXZlcnkgc2hvdWxkbid0IGJlIGNvbmZpcm1hYmxlIHdoaWxlIHRoZSBidXllcgpzdGlsbCBvd2VzIG1vbmV5IG9uIHRoZSBkZWFsLgoKQXBwbGllcyB0aGUgUFJEIMKnNyBzaG9ydGZhbGwvZ3JhZGUgYWRqdXN0bWVudCBzY2hlZHVsZTogYGRlbGl2ZXJlZF9xdWFudGl0eWAKaXMgY29tcGFyZWQgYWdhaW5zdCBgY29udHJhY3RlZF9xdWFudGl0eWAgKHByb3BvcnRpb25hbCwgY2FwcGVkIGF0CjEwMCUg4oCUIG92ZXItZGVsaXZlcnkgaXNuJ3QgcGFpZCBleHRyYSBpbiB2MSwgbWF0Y2hpbmcgImV4Y2VzcwpvdGhlcndpc2UgcmVsZWFzZWQgdG8gY29vcGVyYXRpdmUiIG9mZi1jaGFpbiksIGBncmFkZV9pbmRleGAgc2VsZWN0cwphbiBlbnRyeSBmcm9tIHRoZSBwcmUtYWdyZWVkIGBncmFkZV9wcmljZV9icHNgIHRhYmxlLCBhbmQgdGhlIHR3bwptdWx0aXBseSB0b2dldGhlciBpbnRvIGBzZXR0bGVtZW50X2Jwc2AsIHdoaWNoIGBzZXR0bGVgIHBheXMgb3V0CmFnYWluc3QuIFRoZSB3YXJlaG91c2Ugb3BlcmF0b3IncyBhdHRlc3RhdGlvbiBpcyBhdXRob3JpdGF0aXZlIGhlcmUK4oCUIGEgZ3JhZGUgb3IgcXVhbnRpdHkgZGlzcHV0ZSBpcyB0aGUgb3BlcmF0b3IncyBvd24gYXBwZWFscwpwcm9jZXNzLCBub3QgYSBIYXJ2ZXN0TG9jayBkaXNwdXRlIChQUkQncyBlZGdlLWNhc2UgdGFibGUpLgoKKipTdG9yYWdlIGFjY2VzcyBwYXR0ZXJuKio6ClJlYWRzIHRoZSBgQ29tbWl0bWVudGAgc3RydWN0IGV4YWN0bHkgb25jZSBmcm9tIGluc3RhbmNlIHN0b3JhZ2UgdXBvbgplbnRyeSB2aWEgYFNlbGY6OmxvYWRgLiBBbGwgdmFsaWRhdGlvbiBjaGVja3MsIHNob3J0ZmFsbCBzY2FsaW5nLCBhbmQKYHNldHRsZW1lbnRfYnBzYCBtdWx0aXBsaWVyIGNhAAAAEGNvbmZpcm1fZGVsaXZlcnkAAAACAAAAAAAAABJkZWxpdmVyZWRfcXVhbnRpdHkAAAAAAAQAAAAAAAAAC2dyYWRlX2luZGV4AAAAAAQAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABGdW5kcyBgcGF5ZXJgJ3MgYWdyZWVkIHNoYXJlIG9mIHRoZSBhcmJpdGVyIGZlZSB3aGlsZSBgRGlzcHV0ZWRgICgjNDQ2KS4KCkJ1eWVyJ3Mgc2hhcmUgaXMgYGZsb29yKGZlZV9hbW91bnQgKiBidXllcl9mZWVfYnBzIC8gMTBfMDAwKWAgYW5kCmNvb3BlcmF0aXZlJ3Mgc2hhcmUgaXMgYGZlZV9hbW91bnQgLSBidXllcl9zaGFyZWAsIHNvIHRoZSB0d28gc2hhcmVzCnN1bSB0byBgZmVlX2Ftb3VudGAgd2l0aCB6ZXJvIHJvdW5kaW5nIGR1c3QuIElmIG9uZSBwYXJ0eSdzIHNoYXJlIGlzIDAsCmZ1bmRpbmcgdGhlIG5vbi16ZXJvIHNoYXJlIHNhdGlzZmllcyB0aGUgZnVsbCBmZWUgaW1tZWRpYXRlbHk7IGlmIGJvdGgKc2hhcmVzIGFyZSAwLCBlaXRoZXIgcGFydHkgY2FsbGluZyB0aGlzIG9wZW5zIHRoZSBjYXNlIGZvciBhcmJpdGVyCmFjY2VwdGFuY2UuIE9uY2UgYm90aCBzaGFyZXMgYXJlIGZ1bmRlZCwgYHBoYXNlYCB0cmFuc2l0aW9ucyB0bwpgQXJiaXRyYXRpb25QaGFzZTo6RmVlRnVuZGVkYC4KCioqQXV0aCoqOiBgcGF5ZXIucmVxdWlyZV9hdXRoKClgIChgcGF5ZXJgIG11c3QgYmUgYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgKS4KKipQcmVjb25kaXRpb24qKjogY29tbWl0bWVudCBtdXN0IGJlIGluIGBEaXNwdXRlZGAsIGBBcmJpdGVyQ29uZmlnYCBzZXQsCmBwYXllcmAgaXMgYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgLCBhbmQgYHBheWVyYCdzIHNoYXJlIGlzIG5vdCBhbHJlYWR5IGZ1bmRlZC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBEaXNwdXRlZGAuCi0gW2BFcnJvcjo6QXJiaXRlck5vdENvbmZpZ3VyZWRgXSDigJQgbm8gYEFyYml0ZXJDb25maWdgIHdhcyBzZXQuCi0gW2BFcnJvcjo6Tm90QVBhcnR5YF0g4oCUIGBwYXllcmAgaXMgbmVpdGhlciBgYnV5ZXJgIG5vciBgY29vcGVyYXRpdmVgLgotIFtgAAAAEGZ1bmRfYXJiaXRlcl9mZWUAAAABAAAAAAAAAAVwYXllcgAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgoKUmV0dXJucyBldmVyeSAqc3RhdGUtY2hhbmdpbmcqIGNhbGwgdGhlIGN1cnJlbnQgY29tbWl0bWVudCBwZXJtaXRzLAplYWNoIHdpdGggdGhlIGF1dGggaXQgbmVlZHMgYW5kIHRoZSB0aW1lc3RhbXAgdGhhdCBib3VuZHMgaXQgKGlmCmFueSkuIFRoaXMgaXMgdGhlIGNvbnRyYWN0J3MgYW5zd2VyIHRvIHRoZSBoYW5kLXdyaXR0ZW4gIndobyBjYW4KY2FsbCB3aGF0LCB3aGVuIiB0YWJsZSBpbiBgZG9jcy9ncmllZmluZy1hbmQtaW5hY3Rpb24ubWRgIMKnMTogYQpjbGllbnQgY2FuIHJlbmRlciBleGFjdGx5IHRoZSBsZWdhbCBidXR0b25zIGluc3RlYWQgb2YgcmVidWlsZGluZwp0aGUgc3RhdGUgbWFjaGluZS4KCkV2ZXJ5IGVudHJ5IGlzIHByb2R1Y2VkIGJ5IHRoZSBzYW1lIHByaXZhdGUgcHJlZGljYXRlIHRoZSByZWFsCmd1YXJkIGNhbGxzIChgY2FuX2xvY2tgLCBgY2FuX2NsYWltX3RyYW5jaGVgLCBgY2FuX3NldHRsZWAsIC4uLiksIHNvCnRoZSB2aWV3IGNhbm5vdCBkcmlmdCBmcm9tIHRoZSBjaGVja3MgdGhhdCBhY3R1YWxseSBhdXRob3JpemUgdGhlCmNhbGwuIEEgcHJlZGljYXRlIGlzIGBPa2Agb25seSB3aGVuIGV2ZXJ5IHN0YXRlLWRlcml2ZWQgZ3VhcmQgd291bGQKcGFzczsgYXJndW1lbnQtc3BlY2lmaWMgdmFsaWRhdGlvbiAoYSB2YWxpZCBgZ3JhZGVfaW5kZXhgLCBhCm5vbi1lbXB0eSBhbGxvY2F0aW9uIGxpc3QsIGEgYG5ld19idXllcmAgYWRkcmVzcywgYSBgZmxhZ2dlcmAgdGhhdAppcyBvbmUgb2YgdGhlIG5hbWVkIHBhcnRpZXMpIHJlbWFpbnMgYXQgdGhlIGNhbGwgc2l0ZSBiZWNhdXNlIGl0Cmlzbid0IGtub3dhYmxlIGZyb20gdGhlIGNvbW1pdG1lbnQuCgpUd28gZGVsaWJlcmF0ZSBleGNsdXNpb25zOiBgaW5pdGlhbGl6ZWAgKHRoZXJlIGlzIG5vIGNvbW1pdG1lbnQgdG8KZGVyaXZlIGFjdGlvbnMgZnJvbSBiZWZvcmUgaXQgcnVucyDigJQgdGhlIHZpZXcgcmV0dXJuAAAAEWF2YWlsYWJsZV9hY3Rpb25zAAAAAAAAAAAAAAEAAAPqAAAH0AAAAAZBY3Rpb24AAA==",
        "AAAAAAAAAXpCdXllciBwYXlzIGluIHRoZSBzaG9ydGZhbGwgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjb21wdXRlZC4KQnV5ZXItZ2F0ZWQsIG1hdGNoaW5nIGBmdW5kX3JlbWFpbmRlcmAncyBvd24gcmVhc29uaW5nOiB0aGlzIGlzCm5ldyBtb25leSB0aGUgYnV5ZXIgc3BlY2lmaWNhbGx5IG93ZXMsIG5vdCBhIG1lY2hhbmljYWwgc3RlcAphbnlvbmUgY291bGQgdHJpZ2dlci4KCkRlYWRsaW5lLSoqaW5jbHVzaXZlKiosIGV4YWN0bHkgbGlrZSBgZnVuZF9yZW1haW5kZXJgOgpgbm93ID4gZnhfc2hvcnRmYWxsX2RlYWRsaW5lYCBpcyB0aGUgb25seSByZWplY3Rpb24sIHNvIHRoZQpkZWFkbGluZSBzZWNvbmQgaXRzZWxmIGlzIHN0aWxsIHRoZSBidXllcidzIHRvIHBheSBpbi4AAAAAABFmdW5kX2Z4X3Nob3J0ZmFsbAAAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAGlUaGUgY29uZmlndXJlZCBvcmFjbGUsIGlmIGBpbml0aWFsaXplYCBzZXQgb25lLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcmVhZC1vbmx5IHZpZXcsIGNhbGxhYmxlIGJ5IGFueW9uZS4AAAAAAAARZ2V0X29yYWNsZV9jb25maWcAAAAAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAAxPcmFjbGVDb25maWcAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAsVUcmFuc2ZlcnMgdGhlIGB3YXJlaG91c2Vfb3BlcmF0b3JgIHBvc2l0aW9uIHRvIGBuZXdfb3BlcmF0b3JgLiBUaGUKY3VycmVudCBvcGVyYXRvciByZWxpbnF1aXNoZXMgYWxsIGZ1dHVyZSBgY29uZmlybV9kZWxpdmVyeWAgcmlnaHRzOwpgbmV3X29wZXJhdG9yYCBhY3F1aXJlcyB0aGVtLiBObyBmdW5kcyBtb3ZlLgoKYXV0aDogY3VycmVudCBidXllciArIGNvb3BlcmF0aXZlICsgaW5jb21pbmcgb3BlcmF0b3IgKHRocmVlLXBhcnR5CmNvbnNlbnQsIGBCdXllckNvb3BlcmF0aXZlQW5kTmV3T3BlcmF0b3JgKS4gUmVxdWlyaW5nIGFsbCB0aHJlZQpwcmV2ZW50czogdGhlIGN1cnJlbnQgYnV5ZXIgKyBjb29wZXJhdGl2ZSBmcm9tIHNpbGVudGx5IHNhZGRsaW5nIGFuCnVud2lsbGluZyB0aGlyZCBwYXJ0eSB3aXRoIHRoZSBhdHRlc3RhdGlvbiBvYmxpZ2F0aW9uICgjMjAzKSwgYW5kIHRoZQpjdXJyZW50IG9wZXJhdG9yIGZyb20ganVtcGluZyBzaGlwIHdpdGhvdXQgdGhlIGJ1eWVyJ3Mga25vd2xlZGdlLgoKUmVhY2hhYmxlIGZyb20gYERyYWZ0YCB0aHJvdWdoIGBSZWFkeUZvckRlbGl2ZXJ5YCAodGhlIHNhbWUgd2luZG93IGFzCmByZWFzc2lnbl9idXllcmApOiBwYXN0IGBEZWxpdmVyZWRgLCBgd2FyZWhvdXNlX29wZXJhdG9yYCBnYXRlcyBubwpyZW1haW5pbmcgYWN0aW9uLCBzbyBhIG5vdmF0aW9uIHRoZXJlIHdvdWxkIGJlIGEgbm8tb3AuAAAAAAAAEXJlYXNzaWduX29wZXJhdG9yAAAAAAAAAQAAAAAAAAAMbmV3X29wZXJhdG9yAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAA7NCdXllciByZWNsYWltcyB0cmFuY2hlIDEsIGlmIHRoZSB3aW5kb3cgaGFzIHBhc3NlZCB1bmNsYWltZWQuClJlcXVpcmVzIGJ1eWVyIGF1dGguCgpCb3VuZGFyeSAoIzExMSk6IHRoZSBleGFjdCBjb21wbGVtZW50IG9mIGBjbGFpbV9hZHZhbmNlXzFgIOKAlApgcmVjbGFpbV90cmFuY2hlYCByZWplY3RzIHdoaWxlIGB0aW1lc3RhbXAgPD0gYWR2YW5jZTFfZGVhZGxpbmVgLCBzbwp0aGUgZGVhZGxpbmUgaW5zdGFudCBiZWxvbmdzIHRvIHRoZSBjb29wZXJhdGl2ZSdzIGNsYWltIGFuZCB0aGUgYnV5ZXIncwpyZWNsYWltIGZpcnN0IGJlY29tZXMgcG9zc2libGUgYXQgYGFkdmFuY2UxX2RlYWRsaW5lICsgMWAuIE5vIHRpbWVzdGFtcApldmVyIGFkbWl0cyBib3RoLCBhbmQgbm9uZSBhZG1pdHMgbmVpdGhlci4KCioqV2hhdCBpdCBjaGFuZ2VzKio6IHNldHMgYENvbW1pdG1lbnQ6OmFkdmFuY2UxX2V4cGlyZWQgPSB0cnVlYCwKdHJhbnNmZXJzIGBhZHZhbmNlMV9icHMgKiB0b3RhbF9hbW91bnQgLyAxMF8wMDBgIGZyb20gZXNjcm93IGJhY2sgdG8KdGhlIGJ1eWVyLiBTdGF0dXMgZG9lcyBub3QgY2hhbmdlLgoKIyBFcnJvcnMKCi0gYE5vdEluaXRpYWxpemVkYCDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBgTm90WWV0T3BlbmVkYCDigJQgYHJlbGVhc2VfYWR2YW5jZV8xYCBoYXMgbm90IGJlZW4gY2FsbGVkLgotIGBBbHJlYWR5Q2xhaW1lZGAg4oCUIHRyYW5jaGUgMSBoYXMgYWxyZWFkeSBiZWVuIGNsYWltZWQgYnkgdGhlIGNvb3BlcmF0aXZlLgotIGBBbHJlYWR5RXhwaXJlZGAg4oCUIGByZWNsYWltX2FkdmFuY2VfMWAgaGFzIGFscmVhZHkgYmVlbiBjYWxsZWQuCi0gYENsYWltV2luZG93Tm90UGFzc2VkYCDigJQgYG5vdyA8PSBhZHZhbmNlMV9kZWFkbGluZWA7IHRoZSBjb29wZXJhdGl2ZSdzCmNsYWltIHdpbmRvdyBpcyBzdGlsbCBvcGVuLgAAAAARcmVjbGFpbV9hZHZhbmNlXzEAAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAtpCdXllciByZWNsYWltcyB0cmFuY2hlIDIsIGlmIHRoZSB3aW5kb3cgaGFzIHBhc3NlZCB1bmNsYWltZWQuClJlcXVpcmVzIGJ1eWVyIGF1dGgg4oCUIHNhbWUgbWVjaGFuaWNzIGFzIGByZWNsYWltX2FkdmFuY2VfMWAsIGluY2x1ZGluZwp0aGUgZXhjbHVzaXZlIGBhZHZhbmNlMl9kZWFkbGluZWAgYm91bmRhcnkgKCMxMTEpLgoKKipXaGF0IGl0IGNoYW5nZXMqKjogc2V0cyBgQ29tbWl0bWVudDo6YWR2YW5jZTJfZXhwaXJlZCA9IHRydWVgLAp0cmFuc2ZlcnMgYGFkdmFuY2UyX2JwcyAqIHRvdGFsX2Ftb3VudCAvIDEwXzAwMGAgZnJvbSBlc2Nyb3cgYmFjayB0bwp0aGUgYnV5ZXIuIFN0YXR1cyBkb2VzIG5vdCBjaGFuZ2UuCgojIEVycm9ycwoKLSBgTm90SW5pdGlhbGl6ZWRgIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIGBOb3RZZXRPcGVuZWRgIOKAlCBgcmVsZWFzZV9hZHZhbmNlXzJgIGhhcyBub3QgYmVlbiBjYWxsZWQuCi0gYEFscmVhZHlDbGFpbWVkYCDigJQgdHJhbmNoZSAyIGhhcyBhbHJlYWR5IGJlZW4gY2xhaW1lZCBieSB0aGUgY29vcGVyYXRpdmUuCi0gYEFscmVhZHlFeHBpcmVkYCDigJQgYHJlY2xhaW1fYWR2YW5jZV8yYCBoYXMgYWxyZWFkeSBiZWVuIGNhbGxlZC4KLSBgQ2xhaW1XaW5kb3dOb3RQYXNzZWRgIOKAlCBgbm93IDw9IGFkdmFuY2UyX2RlYWRsaW5lYDsgdGhlIGNvb3BlcmF0aXZlJ3MKY2xhaW0gd2luZG93IGlzIHN0aWxsIG9wZW4uAAAAAAARcmVjbGFpbV9hZHZhbmNlXzIAAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABMb2NrZWQgLT4gQWR2YW5jZTFSZWxlYXNlZC4gT3BlbnMgdHJhbmNoZSAxJ3MgY2xhaW0gd2luZG93IOKAlCBkb2VzCioqbm90KiogbW92ZSBmdW5kcy4gVGhlIGNvb3BlcmF0aXZlIGNsYWltcyB2aWEgYGNsYWltX2FkdmFuY2VfMWAsCm9yIHRoZSBidXllciByZWNsYWltcyB2aWEgYHJlY2xhaW1fYWR2YW5jZV8xYCBhZnRlciB0aGUgd2luZG93CnBhc3NlcyB1bmNsYWltZWQuCgpEZWxpYmVyYXRlbHkgbm90IGF1dGgtZ2F0ZWQ6IGl0IHN0YXJ0cyBhIGNsb2NrLCBpdCBkb2Vzbid0IG1vdmUKbW9uZXkgb3IgZ3JhbnQgYW55b25lIGFueXRoaW5nIHRoZXkgd2VyZW4ndCBhbHJlYWR5IGVudGl0bGVkIHRvCnVuZGVyIHRoZSBhZ3JlZWQgdGVybXMuCgpTZWN1cml0eS1yZXZpZXdlZCBvbiB0aGUgcmVjb3JkICgjMik6IHRoYXQgcmVhc29uaW5nIGhvbGRzIHVuZGVyCmFkdmVyc2FyaWFsIHRpbWluZyDigJQgYSB0aGlyZCBwYXJ0eSBjYW4gcGljayB0aGUgaW5zdGFudCB0aGUgd2luZG93Cm9wZW5zIGJ1dCBnYWlucyBub3RoaW5nIGJ5IGl0IChubyBmdW5kcyBtb3ZlLCB0aGUgZGVhZGxpbmUgaXMKd3JpdHRlbiBleGFjdGx5IG9uY2Ugc28gdGhlIGNsb2NrIGNhbiBuZXZlciBiZSByZXN0YXJ0ZWQgb3IKZXh0ZW5kZWQsIHRoZSBsYXBzZSBiZW5lZmljaWFyeSBzdGF5cyB0aGUgYnV5ZXIsIGFuZCB0aGUKY29vcGVyYXRpdmUgYWx3YXlzIGdldHMgdGhlIGZ1bGwgYGNsYWltX3dpbmRvd19zZWNzYCBmcm9tIHdoZW5ldmVyCnRoZSB3aW5kb3cgb3BlbmVkKS4gVGhlIGZ1bGwgcmVhZGVyIGF1ZGl0IGFuZCB0aGUgcGlubmVkIHNjZW5hcmlvcwpsaXZlIGluIGBkb2NzL3Blcm1pc3Npb25sZXNzLXJlbGVhc2UtcmV2aWV3Lm1kYCBhbmQKYGNvbnRyYWN0cy9lc2Nyb3cvdGVzdHMvcGVybWlzc2lvbmxlc3NfcmVsZWFzZV9yZXZpZXcucnNgLgpBdXRoLWdhdGluZyB3b3VsZCBhZGQgYSB0aW1pbmcgdmV0byB0aGUgbm9uLWN1c3RvZGlhbCBkZXNpZ24KZGVsaWJlcmF0ZWx5IGdpdmVzIG5vYm9keSAoUFJEIMKnNC41AAAAEXJlbGVhc2VfYWR2YW5jZV8xAAAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAxNDaGVja3BvaW50UGFzc2VkIC0+IEFkdmFuY2UyUmVsZWFzZWQuIFNhbWUgbWVjaGFuaWNzIGFzCmByZWxlYXNlX2FkdmFuY2VfMWAsIGZvciB0cmFuY2hlIDIuIFBlcm1pc3Npb25sZXNzIGxpa2UKYHJlbGVhc2VfYWR2YW5jZV8xYCDigJQgZGVsaWJlcmF0ZWx5IG5vdCBhdXRoLWdhdGVkLCBpdCBvbmx5IHN0YXJ0cwphIGNsb2NrLiBUaGUgIzIgc2VjdXJpdHkgcmV2aWV3IGNvdmVycyBib3RoIGNhbGxzIHRvZ2V0aGVyICh0aGV5CnNoYXJlIGBvcGVuX3RyYW5jaGVgKTsgc2VlIGByZWxlYXNlX2FkdmFuY2VfMWAncyBkb2MgY29tbWVudCBhbmQKYGRvY3MvcGVybWlzc2lvbmxlc3MtcmVsZWFzZS1yZXZpZXcubWRgLiBOb3RlIHRoYXQgdHJhbmNoZSAyJ3MKY2xvY2sgYWRkaXRpb25hbGx5IGNhbm5vdCBiZSBwdWxsZWQgZWFybHkgYXQgYWxsOiByZWFjaGluZwpgQ2hlY2twb2ludFBhc3NlZGAgcmVxdWlyZXMgdGhlIHdhcmVob3VzZSBvcGVyYXRvcidzIGF1dGgtZ2F0ZWQKYG1hcmtfY2hlY2twb2ludGAgZmlyc3QuCgoqKldoYXQgaXQgY2hhbmdlcyoqOiBhZHZhbmNlcyBzdGF0dXMgdG8gYEFkdmFuY2UyUmVsZWFzZWRgLCBzZXRzCmBDb21taXRtZW50OjphZHZhbmNlMl9kZWFkbGluZWAgdG8gYG5vdyArIGNsYWltX3dpbmRvd19zZWNzYC4gTm8KdG9rZW4gdHJhbnNmZXJzLgoKIyBFcnJvcnMKCi0gYE5vdEluaXRpYWxpemVkYCDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBgSW52YWxpZFN0YXRlYCDigJQgc3RhdHVzIGlzIG5vdCBgQ2hlY2twb2ludFBhc3NlZGAuAAAAABFyZWxlYXNlX2FkdmFuY2VfMgAAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAztDb25maWd1cmVkIGFyYml0ZXIgYWNjZXB0cyBhIGZlZS1mdW5kZWQgZGlzcHV0ZSBhbmQgcG9zdHMgdGhlIG5vLXNob3cKYm9uZCwgb3BlbmluZyBgcnVsaW5nX2RlYWRsaW5lID0gbm93ICsgcnVsaW5nX3dpbmRvd19zZWNzYCAoIzQ0NikuCgpBbHNvIGV4dGVuZHMgYENvbW1pdG1lbnQ6OmRpc3B1dGVfZGVhZGxpbmVgIHRvIGF0IGxlYXN0IGBydWxpbmdfZGVhZGxpbmVgCnNvIHRoZSBkaXNwdXRlIGZyZWV6ZSBjYW5ub3QgZXhwaXJlIGJlZm9yZSB0aGUgYXJiaXRlcidzIHJ1bGluZyB3aW5kb3cKY2xvc2VzLgoKKipBdXRoKio6IGNvbmZpZ3VyZWQgYXJiaXRlciAoYGNvbmZpZy5hcmJpdGVyLnJlcXVpcmVfYXV0aCgpYCkuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgLCBgQXJiaXRlckNvbmZpZ2Agc2V0LAphbmQgYHBoYXNlID09IEFyYml0cmF0aW9uUGhhc2U6OkZlZUZ1bmRlZGAuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRGlzcHV0ZWRgLgotIFtgRXJyb3I6OkFyYml0ZXJOb3RDb25maWd1cmVkYF0g4oCUIG5vIGBBcmJpdGVyQ29uZmlnYCB3YXMgc2V0LgotIFtgRXJyb3I6OkFyYml0ZXJGZWVOb3RGdW5kZWRgXSDigJQgZnVsbCBhcmJpdGVyIGZlZSBoYXMgbm90IHlldCBiZWVuIGZ1bmRlZC4KLSBbYEVycm9yOjpBcmJpdHJhdGlvbkFscmVhZHlBY2NlcHRlZGBdIOKAlCBhcmJpdGVyIGhhcyBhbHJlYWR5IGFjY2VwdGVkLgAAAAASYWNjZXB0X2FyYml0cmF0aW9uAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABDb25maWd1cmVkIGFyYml0ZXIgaXNzdWVzIGEgYmluZGluZyBwYXJ0aWFsLXNwbGl0IHJ1bGluZyB3aXRoaW4KYHJ1bGluZ19kZWFkbGluZWAsIHJlY2VpdmluZyB0aGUgZXNjcm93ZWQgZmVlIHBsdXMgdGhlaXIgcmV0dXJuZWQKbm8tc2hvdyBib25kIGFuZCBkaXZpZGluZyB0aGUgcmVtYWluaW5nIGVzY3JvdyBiYWxhbmNlIGJldHdlZW4gdGhlCmNvb3BlcmF0aXZlIGFuZCBidXllciAoIzQ0MywgIzQ0NikuCgpEZWFkbGluZS0qKmluY2x1c2l2ZSoqOiBgbm93IDw9IHJ1bGluZ19kZWFkbGluZWAgaXMgYWNjZXB0ZWQ7IHN0cmljdGx5CmFmdGVyIGBydWxpbmdfZGVhZGxpbmVgIHJldHVybnMgYEVycm9yOjpSdWxpbmdXaW5kb3dQYXNzZWRgICh0aGUgZXhhY3QKY29tcGxlbWVudCBvZiBgZm9yZmVpdF9hcmJpdGVyX2JvbmRgKS4KCioqQXV0aCoqOiBjb25maWd1cmVkIGFyYml0ZXIgKGBjb25maWcuYXJiaXRlci5yZXF1aXJlX2F1dGgoKWApLgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IG11c3QgYmUgaW4gYERpc3B1dGVkYCwgYXJiaXRyYXRpb24KYWNjZXB0ZWQgKGBBcmJpdHJhdGlvblBoYXNlOjpBY2NlcHRlZGApLCBgbm93IDw9IHJ1bGluZ19kZWFkbGluZWAsIGFuZApgY29vcGVyYXRpdmVfYnBzIDw9IDEwXzAwMGAuCioqU3RhdGUgY2hhbmdlcyoqOiB0cmFuc2l0aW9ucyB0byB0ZXJtaW5hbCBgU3RhdHVzOjpTZXR0bGVkQnlTcGxpdGA7CmNsZWFycyBkaXNwdXRlIGFuZCBhcmJpdHJhdGlvbiBzdGF0ZTsgcGF5cyBhcmJpdGVyIChgZmVlICsgYm9uZGApIGFuZApzcGxpdHMgcmVtYWluaW5nIGVzY3JvdyBiYWxhbmNlLgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgY29tbWl0bWVudCBpcyBub3QgaW4gYERpc3B1dGVkYC4KLSBbYEVycm9yOjpBcmJpdGVyTm90Q29uZmlndXJlZGBdIOKAlCBubyBgQXJiaXRlckNvbmZpZ2Agd2FzIHNldC4KLSBbYEVyAAAAEmFyYml0ZXJfcnVsZV9zcGxpdAAAAAAAAQAAAAAAAAAPY29vcGVyYXRpdmVfYnBzAAAAAAQAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAI5SZXR1cm5zIHRoZSBjb25maWd1cmVkIFtgQXJiaXRlckNvbmZpZ2BdLCBpZiBgY29uZmlndXJlX2FyYml0cmF0aW9uYCBoYXMgcnVuICgjNDQ2KS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAASZ2V0X2FyYml0ZXJfY29uZmlnAAAAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAA1BcmJpdGVyQ29uZmlnAAAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABBZHZhbmNlMlJlbGVhc2VkIC0+IFJlYWR5Rm9yRGVsaXZlcnkuIFRoZSBjb29wZXJhdGl2ZSBzaWduYWxpbmcKInNldHRpbmcgb3V0IGZvciBkZWxpdmVyeSIg4oCUIG9wZW5zIHRoZSByZW1haW5kZXItcGF5bWVudCB3aW5kb3cKKGByZW1haW5kZXJfd2luZG93X3NlY3NgIGZyb20gbm93KS4gQXV0aC1nYXRlZCwgdW5saWtlCmByZWxlYXNlX2FkdmFuY2VfKmA6IHRoaXMgb25lIGhhcyByZWFsIHN0YWtlcyBmb3IgdGhlIGJ1eWVyIChpdApzdGFydHMgdGhlIGNsb2NrIHRoYXQgY2FuIGVuZCBpbiBgRGVmYXVsdGVkYCksIHNvIGl0IHNob3VsZG4ndCBiZQp0cmlnZ2VyYWJsZSBieSBqdXN0IGFueW9uZS4KCioqQSB6ZXJvIHJlbWFpbmRlciBpcyBmdW5kZWQgaGVyZSwgbm90IGJ5IGEgdG9rZW4gdHJhbnNmZXIgKCMyNzUpLioqCmBsb2NrYCBlc2Nyb3dzIGBhZHZhbmNlMV9icHMgKyBhZHZhbmNlMl9icHNgIG9mIGB0b3RhbF9hbW91bnRgIGFuZApgZnVuZF9yZW1haW5kZXJgIGVzY3Jvd3MgdGhlIHJlc3Q7IHdoZW4gYW4gYWR2YW5jZSBzcGxpdCBzdW1zIHRvCmV4YWN0bHkgMTAgMDAwIGJwcyB0aGUgZGVwb3NpdCAqaXMqIGB0b3RhbF9hbW91bnRgLCBzbyB0aGVyZSBpcyBubwpyZW1haW5kZXIgdG8gc2VuZC4gUmVxdWlyaW5nIGBmdW5kX3JlbWFpbmRlcmAgYW55d2F5IHdvdWxkIGxldCBhCmZ1bGx5LXByZXBhaWQgYnV5ZXIgYmUgbWFya2VkIGBEZWZhdWx0ZWRgIOKAlCBhbmQgbG9zZSB0aGUgd2hvbGUKZGVwb3NpdCB0byB0aGUgY29vcGVyYXRpdmUg4oCUIGJ5IG5vdCBtYWtpbmcgYSBjYWxsIHRoYXQgbW92ZXMgemVybwp0b2tlbnMgYmVmb3JlIGByZW1haW5kZXJfZGVhZGxpbmVgLiBTbyB3aGVuIHRoZSByZW1haW5kZXIgaXMgemVybywKdGhpcyBjYWxsIHNldHMgYHJlbWFpbmRlcl9mdW5kZWRgIGl0c2VsZiwgd2hpY2gga2VlcHMKYGV4cGlyZV9yZW1haW5kZXJfd2luZG93YCdzIGJ1eWVyLWRlZmF1bHQgKGBSZW1haW5kZXJBbHJlYWR5RnVuZGVkYCkKYW5kIGBjb25maXJtX2RlbGl2ZXJ5YCdzAAAAEnJlYWR5X2Zvcl9kZWxpdmVyeQAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAc5ObyBhdXRoIHJlcXVpcmVkIOKAlCB0aGUgdmVyc2lvbmVkIHJlYWQgbW9kZWwgKCMyNTYpLgoKU2FtZSBzdGF0ZSBhcyBgZ2V0X2NvbW1pdG1lbnRgLCByZXNoYXBlZCBpbnRvIFtgQ29tbWl0bWVudFZpZXdgXSB3aXRoCmFuIGV4cGxpY2l0IGBzY2hlbWFfdmVyc2lvbmAgYW5kIHNlbWFudGljIHN1Yi1zdHJ1Y3RzLCBzbyBhIGZpZWxkIGFkZGVkCnRvIGBDb21taXRtZW50YCBmb3Igc3RvcmFnZSByZWFzb25zIGRvZXMgbm90IGNoYW5nZSB0aGUgY2xpZW50LWZhY2luZwpBQkkuIGBmeC5jb25maWd1cmVkYCBpcyByZWFkIGZyb20gdGhlIHNhbWUgaW5zdGFuY2Utc3RvcmFnZSBlbnRyeSB0aGF0CmdhdGVzIHNldHRsZW1lbnQncyBGWCBwYXRoLCBzbyBhIGNhbGxlciBjYW4gZGlzdGluZ3Vpc2ggIm5vIG9yYWNsZSIKZnJvbSAib3JhY2xlIHJlc29sdmVkIHdpdGggemVyb3MiIHdpdGhvdXQgYSBzZWNvbmQgY2FsbC4AAAAAABNnZXRfY29tbWl0bWVudF92aWV3AAAAAAAAAAABAAAD6QAAB9AAAAAOQ29tbWl0bWVudFZpZXcAAAAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABGb3JmZWl0cyBhbiBhYnNlbnQgYXJiaXRlcidzIG5vLXNob3cgYm9uZCBvbmNlIGBydWxpbmdfZGVhZGxpbmVgIGhhcwpzdHJpY3RseSBwYXNzZWQgKGBub3cgPiBydWxpbmdfZGVhZGxpbmVgKSAoIzQ0NikuCgpSZWZ1bmRzIGVhY2ggcGFydHkncyBwYWlkIGFyYml0cmF0aW9uIGZlZSBpbiBmdWxsIGFuZCBzcGxpdHMgdGhlCmFyYml0ZXIncyBib25kIDUwLzUwIGJldHdlZW4gdGhlIGJ1eWVyIGFuZCBjb29wZXJhdGl2ZQooYGNvb3BlcmF0aXZlX2JvbmQgPSBib25kX2hlbGQgLyAyYCwgYGJ1eWVyX2JvbmQgPSBib25kX2hlbGQgLSBjb29wZXJhdGl2ZV9ib25kYCwKc28gZXZlcnkgYm9uZCBzdHJvb3AgaXMgc3RyaWN0bHkgY29uc2VydmVkKS4gQ2xlYXJzIGFyYml0cmF0aW9uIHN0YXRlCndoaWxlIGxlYXZpbmcgdGhlIGNvbW1pdG1lbnQgaW4gYFN0YXR1czo6RGlzcHV0ZWRgIHNvIHRoZSBwYXJ0aWVzIGNhbgpzZXR0bGUgdmlhIGByZXNvbHZlX2Rpc3B1dGVfc3BsaXRgLCB1bmFuaW1vdXNseSByZXN1bWUgdmlhCmByZXNvbHZlX2Rpc3B1dGVgLCBvciBsZXQgYGV4cGlyZV9kaXNwdXRlX3dpbmRvd2AgcmVzdG9yZSB0aGUKcHJlLWRpc3B1dGUgc3RhdHVzLgoKKipBdXRoKio6IG5vbmUg4oCUIHBlcm1pc3Npb25sZXNzLgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IG11c3QgYmUgaW4gYERpc3B1dGVkYCwgYXJiaXRyYXRpb24KYWNjZXB0ZWQgKGBBcmJpdHJhdGlvblBoYXNlOjpBY2NlcHRlZGApLCBhbmQgYG5vdyA+IHJ1bGluZ19kZWFkbGluZWAuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRGlzcHV0ZWRgLgotIFtgRXJyb3I6OkFyYml0ZXJOb3RDb25maWd1cmVkYF0g4oCUIG5vIGBBcmJpdGVyQ29uZmlnYCB3YXMgc2V0LgotIFtgRXJyb3I6OkFyYml0cmF0aW9uTm90QWNjZXB0ZWRgXSDigJQgYXJiaXRlciBoAAAAFGZvcmZlaXRfYXJiaXRlcl9ib25kAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAMFSZXR1cm5zIGFsbCBkaXNwdXRlIGV2aWRlbmNlIGRpZ2VzdHMgYW5jaG9yZWQgb24gY2hhaW4gZm9yIHRoaXMKY29tbWl0bWVudCAoIzQ0NSkuIFJldHVybnMgYW4gZW1wdHkgdmVjdG9yIGlmIG5vbmUgaGF2ZSBiZWVuIGFkZGVkIHlldC4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAAAFGdldF9kaXNwdXRlX2V2aWRlbmNlAAAAAAAAAAEAAAPpAAAD6gAAB9AAAAAPRGlzcHV0ZUV2aWRlbmNlAAAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABQUkQgwqc0LjIgb3B0aW9uIChiKSwgdGhlIGFjdHVhbCBjb252ZXJzaW9uIHN0ZXA6IHJlYWRzIGEgZnJlc2gKb3JhY2xlIHJhdGUsIHJlcHJpY2VzIGBvcmFjbGVfY29uZmlnLmRlbm9taW5hdGVkX2Ftb3VudGAgKGFkanVzdGVkCmJ5IGBzZXR0bGVtZW50X2Jwc2AsIHNhbWUgc2hvcnRmYWxsL2dyYWRlIG1hdGggYHNldHRsZWAgaXRzZWxmCnVzZXMpIGludG8gdGhlIHNldHRsZW1lbnQgdG9rZW4sIGFuZCBjb21wYXJlcyB0aGF0IGFnYWluc3Qgd2hhdCdzCmFjdHVhbGx5IGVzY3Jvd2VkLiBXaGF0ZXZlciBnYXAgcmVtYWlucyDigJQgdGhlIGJ1eWVyJ3MgRlggcmlzaywKbWFkZSBjb25jcmV0ZSDigJQgYmVjb21lcyBgZnhfc2hvcnRmYWxsX2Ftb3VudGAgZm9yIGBmdW5kX2Z4X3Nob3J0ZmFsbGAKdG8gY29sbGVjdC4KCldvcmtlZCBleGFtcGxlLCB1c2luZyB0aGlzIHNlc3Npb24ncyBsaXZlLXRlc3RlZCBudW1iZXJzOiBhIGRlYWwKd29ydGggMSwwMDAsMDAwIE5HTiAoYGRlbm9taW5hdGVkX2Ftb3VudCA9IDEwXzAwMF8wMDBfMDAwXzAwMGAgYXQKdGhlIDctZGVjaW1hbCBjb252ZW50aW9uKSwgZnVsbHkgZGVsaXZlcmVkIGF0IGZ1bGwgZ3JhZGUKKGBzZXR0bGVtZW50X2JwcyA9IDEwXzAwMGApLCBSZWZsZWN0b3IgcXVvdGluZyBgcHJpY2UgPQo2Nl83MDBfMDAwXzAwMGAgYXQgYGRlY2ltYWxzID0gMTRgICjiiYgxIE5HTiA9IDAuMDAwNjY3IFVTRCwgaS5lLgriiYgxLDUwMCBOR04vVVNEKTogYG5nbl9vd2VkID0gMTBfMDAwXzAwMF8wMDBfMDAwYCAodW5jaGFuZ2VkLCBmdWxsCmJwcyksIGBmeF9hZGp1c3RlZF90b3RhbCA9IDEwXzAwMF8wMDBfMDAwXzAwMCAqIDY2XzcwMF8wMDBfMDAwIC8KMTBeMTQgPSA2XzY3MF8wMDBfMDAwYCDigJQgNjY3IFVTREMsIG1hdGNoaW5nIOKCpjEsMDAwLDAwMCBhdAriiYgxLDUwMCBOR04vVVNEIGJ5IGhhbmQuIElmIGB0b3RhbF9hbW91bnRgIGhhZCBiZWVuIGZ1bmRlZAphc3N1bWluZyBhIHNsaWdodGx5IGJldHRlciByYXRlLCBlc2Nyb3cgbWlnaHQgaG9sAAAAFHJlc29sdmVfZnhfc2hvcnRmYWxsAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAA4ZDb25maWd1cmVzIG9wdGlvbmFsIG9uLWNoYWluIGFyYml0cmF0aW9uIHBhcmFtZXRlcnMgKGBhcmJpdGVyYCwgZmVlLApidXllci9jb29wZXJhdGl2ZSBmZWUgc3BsaXQsIG5vLXNob3cgYm9uZCwgYW5kIHJ1bGluZyB3aW5kb3cpIG9uY2UgaW4KYFN0YXR1czo6RHJhZnRgIGJlZm9yZSBmdW5kcyBhcmUgbG9ja2VkICgjNDQ2KS4KCk9uZS10aW1lIGFuZCBpbW11dGFibGUgb25jZSByZWNvcmRlZC4gQ29tbWl0bWVudHMgdGhhdCBkbyBub3QgY2FsbAp0aGlzIG9wZXJhdGUgd2l0aG91dCBhbiBhcmJpdGVyIGFuZCBwYXkgemVybyBhcmJpdHJhdGlvbiBzdG9yYWdlIGNvc3QuCgoqKkF1dGgqKjogYnV5ZXIgYW5kIGNvb3BlcmF0aXZlIChgcmVxdWlyZV9vbmNlX2VhY2goJlsmYy5idXllciwgJmMuY29vcGVyYXRpdmVdKWApLgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IG11c3QgYmUgaW4gYERyYWZ0YCwgYXJiaXRyYXRpb24gbm90IHlldApjb25maWd1cmVkLCBhbmQgYWxsIGBBcmJpdGVyQ29uZmlnYCBib3VuZHMgdmFsaWQuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRHJhZnRgLgotIFtgRXJyb3I6OkFyYml0ZXJBbHJlYWR5Q29uZmlndXJlZGBdIOKAlCBhcmJpdHJhdGlvbiB3YXMgYWxyZWFkeSBjb25maWd1cmVkLgotIFtgRXJyb3I6OkludmFsaWRBcmJpdGVyQ29uZmlnYF0g4oCUIGludmFsaWQgZmVlL2JvbmQgYW1vdW50LCBgYnV5ZXJfZmVlX2JwcyA+IDEwXzAwMGAsIGBydWxpbmdfd2luZG93X3NlY3MgPT0gMGAsIG9yIGBhcmJpdGVyYCBlcXVhbHMgYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgLgAAAAAAFWNvbmZpZ3VyZV9hcmJpdHJhdGlvbgAAAAAAAAEAAAAAAAAABmNvbmZpZwAAAAAH0AAAAA1BcmJpdGVyQ29uZmlnAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABUaGUgZGlzcHV0ZS1zaWRlIGVzY2FwZSBoYXRjaCwgc2FtZSBzaGFwZSBhcwpgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgL2BleHBpcmVfZnhfc2hvcnRmYWxsX3dpbmRvd2A6CnBlcm1pc3Npb25sZXNzLCBkZWFkbGluZS1nYXRlZC4gSWYgdGhlIHRocmVlIHBhcnRpZXMgY2FuJ3QgcmVhY2gKdGhlIHVuYW5pbW91cyBjb25zZW50IGByZXNvbHZlX2Rpc3B1dGVgIHJlcXVpcmVzIGJlZm9yZQpgZGlzcHV0ZV9kZWFkbGluZWAsIHRoaXMgcmVzdG9yZXMgdGhlIHByZS1kaXNwdXRlIHN0YXR1cyBzbyB0aGUgZnJlZXplCmNhbid0IGJlY29tZSBwZXJtYW5lbnQuIElmIGFyYml0cmF0aW9uIGZlZXMgd2VyZSBwYXJ0aWFsbHkgb3IgZnVsbHkKZnVuZGVkIHdpdGhvdXQgYW4gYXJiaXRlciBhY2NlcHRpbmcgYmVmb3JlIGV4cGlyeSwgdGhvc2UgZmVlcyBhcmUKcmVmdW5kZWQgdG8gdGhlIHBhcnRpZXMgd2hvIHBhaWQgdGhlbSAoIzQ0NikuIFdoaWxlIGFuIGFyYml0ZXIgaGFzCmFjY2VwdGVkIGFuZCBob2xkcyBhbiBhY3RpdmUgYm9uZCAoYEFyYml0cmF0aW9uUGhhc2U6OkFjY2VwdGVkYCksIHRoaXMKY2FsbCByZWZ1c2VzIHdpdGggYEVycm9yOjpBcmJpdHJhdGlvbkFjdGl2ZWAgdW50aWwgdGhlIGFyYml0ZXIgcnVsZXMsCnRoZSBwYXJ0aWVzIHNldHRsZSwgb3IgYGZvcmZlaXRfYXJiaXRlcl9ib25kYCBydW5zIGFmdGVyCmBydWxpbmdfZGVhZGxpbmVgLgoKRGVhZGxpbmUtKipleGNsdXNpdmUqKjogYG5vdyA+IGRpc3B1dGVfZGVhZGxpbmVgIGlzIHJlcXVpcmVkLCBzbyBpbgp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiB0aGlzIHN0aWxsIHJlZnVzZXMgd2l0aApgRGlzcHV0ZVdpbmRvd05vdFBhc3NlZGAgd2hpbGUgYHJlc29sdmVfZGlzcHV0ZWAgcmVtYWlucyBhdmFpbGFibGUuCgoqKkF1dGgqKjogbm9uZSDigJQgcGVybWlzc2lvbmxlc3MuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgLCBubyBhY2NlcHRlZAphcmJpdHJhdGlvbiBhY3RpdmUsIGFuZCBgAAAAFWV4cGlyZV9kaXNwdXRlX3dpbmRvdwAAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAOJSZXR1cm5zIHRoZSBjdXJyZW50IFtgQXJiaXRyYXRpb25TdGF0ZWBdIGZvciB0aGlzIGNvbW1pdG1lbnQgKCM0NDYpLgpSZXR1cm5zIGFuIGluYWN0aXZlIHN0YXRlIChgQXJiaXRyYXRpb25QaGFzZTo6Tm9uZWAsIHplcm9lZCBhbW91bnRzKQp3aGVuIG5vIGFyYml0cmF0aW9uIGlzIGFjdGl2ZS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAAVZ2V0X2FyYml0cmF0aW9uX3N0YXRlAAAAAAAAAAAAAAEAAAPpAAAH0AAAABBBcmJpdHJhdGlvblN0YXRlAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAilSZXBsYWNlcyBhIGJyb2tlbiBvcmFjbGUgY29uZmlndXJhdGlvbiB3aXRoIGEgbmV3IG9uZSwgd2l0aCB0d28tcGFydHkKY29uc2VudCAoaXNzdWUgIzIxNSkuIEFkZHJlc3NlcyBGMSAodW5yZWFjaGFibGUgb3JhY2xlKSBieSBsZXR0aW5nIHRoZQpidXllciBhbmQgY29vcGVyYXRpdmUgc3Vic3RpdHV0ZSBhIHdvcmtpbmcgYG9yYWNsZV9jb25maWdgIGJlZm9yZQpgZnhfcmVzb2x2ZWRgIGlzIHNldC4KCk9ubHkgbGVnYWwgaW4gYFN0YXR1czo6RGVsaXZlcmVkYCB3aGlsZSBgZnhfcmVzb2x2ZWRgIGlzIGZhbHNlLgpUaGUgbmV3IGNvbmZpZyBpcyB2YWxpZGF0ZWQgdGhlIHNhbWUgd2F5IGBpbml0aWFsaXplYCBkb2VzCihvbmUgYXNzZXQsIHBvc2l0aXZlIGFnZSBhbmQgYm91bmRlZCBkZW5vbWluYXRpb24pLiBSZXF1aXJlcyBidXllcgphbmQgY29vcGVyYXRpdmUgdG8gY28tc2lnbi4gU3dpdGNoaW5nIHByb3ZpZGVyIG9yIGFzc2V0IGRpc2NhcmRzIHRoZQpwcmV2aW91cyBkZWxpdmVyeSBxdW90ZSBzbyBpdCBjYW5ub3QgYmUgcHJpY2VkIGluIHRoZSBuZXcgdW5pdHMuAAAAAAAAFXJlcGxhY2Vfb3JhY2xlX2NvbmZpZwAAAAAAAAEAAAAAAAAACm5ld19jb25maWcAAAAAB9AAAAAMT3JhY2xlQ29uZmlnAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABUZXJtaW5hdGVzIGEgZGlzcHV0ZWQgY29tbWl0bWVudCBieSBkaXZpZGluZyB0aGUgcmVtYWluaW5nIGVzY3JvdwpiYWxhbmNlIGJldHdlZW4gdGhlIGNvb3BlcmF0aXZlIGFuZCB0aGUgYnV5ZXIgYWNjb3JkaW5nIHRvIGFuIGFncmVlZApiYXNpcy1wb2ludCBzcGxpdCAoYGNvb3BlcmF0aXZlX2Jwc2Agb3V0IG9mIGAxMF8wMDBgKSAoIzQ0MykuCgpSb3VuZGluZyBydWxlOiB0aGUgY29vcGVyYXRpdmUgcmVjZWl2ZXMKYGZsb29yKGVzY3Jvd19iYWxhbmNlICogY29vcGVyYXRpdmVfYnBzIC8gMTBfMDAwKWAgYW5kIHRoZSBidXllcgpyZWNlaXZlcyBgZXNjcm93X2JhbGFuY2UgLSBjb29wZXJhdGl2ZV9hbW91bnRgLCBzbyBldmVyeSByZW1haW5pbmcKZXNjcm93IHN0cm9vcCBpcyBzdHJpY3RseSBjb25zZXJ2ZWQgYW5kIGFueSAxLXN0cm9vcCBmbG9vciByZW1haW5kZXIKZ29lcyB0byB0aGUgYnV5ZXIgKG1hdGNoaW5nIGBzZXR0bGVgKS4gQWxyZWFkeS1jbGFpbWVkIGFkdmFuY2VzIGFyZQpuZXZlciBjbGF3ZWQgYmFjay4KCklmIGFyYml0cmF0aW9uIGZlZXMgb3IgYW4gYXJiaXRlciBuby1zaG93IGJvbmQgd2VyZSBlc2Nyb3dlZCBiZWZvcmUKdGhlIHBhcnRpZXMgYWdyZWVkIHRvIHRoaXMgc3BsaXQgKCM0NDYpLCB0aGUgZmVlcyBhcmUgcmVmdW5kZWQgdG8gdGhlCnBhcnRpZXMgd2hvIHBhaWQgdGhlbSBhbmQgdGhlIGJvbmQgaXMgcmV0dXJuZWQgdG8gdGhlIGFyYml0ZXIg4oCUIHRob3NlCmFyYml0cmF0aW9uIGZ1bmRzIGFyZSBzZWdyZWdhdGVkIGZyb20gYGVzY3Jvd19iYWxhbmNlYCBhbmQgYXJlIG5ldmVyCmZvbGRlZCBpbnRvIHRoZSBzcGxpdC4KCioqQXV0aCoqOiBidXllciBhbmQgY29vcGVyYXRpdmUgKGByZXF1aXJlX29uY2VfZWFjaCgmWyZjLmJ1eWVyLCAmYy5jb29wZXJhdGl2ZV0pYCkuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgIGFuZCBgY29vcGVyYXRpdmVfYnBzIDw9IDEwXzAwMGAuCioqU3RhdGUgY2hhbmdlcyoqOiB0cmFuc2l0AAAAFXJlc29sdmVfZGlzcHV0ZV9zcGxpdAAAAAAAAAEAAAAAAAAAD2Nvb3BlcmF0aXZlX2JwcwAAAAAEAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAUVQZXJtaXNzaW9ubGVzcyBmYWxsYmFjayB0aGF0IGZvcmZlaXRzIHRoZSBlc2Nyb3dlZCBmdW5kcyB0byB0aGUgYnV5ZXIKd2hlbiB0aGUgY29vcGVyYXRpdmUgbmV2ZXIgY2FsbGVkIGByZWNsYWltX29uX25vbmRlbGl2ZXJ5YCBhbmQgdGhlCmJ1eWVyJ3Mga2V5IGlzIGxvc3Qgb3IgaW5hY2Nlc3NpYmxlLiBDYWxsYWJsZSBieSBhbnlvbmUgYWZ0ZXIKYGRlbGl2ZXJ5X2RlYWRsaW5lICsgcmVtYWluZGVyX3dpbmRvd19zZWNzYCAodGhlIGdyYWNlIHBlcmlvZCkuCldpdGhvdXQgdGhpcyBoYXRjaCwgYSBsb3N0IGJ1eWVyIGtleSB3b3VsZCBsb2NrIGZ1bmRzIGZvcmV2ZXIuAAAAAAAAFmV4cGlyZV9kZWxpdmVyeV93aW5kb3cAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA3dUaGUgc2VsbGVyLW5vbi1kZWxpdmVyeSBwYXRoOiBgZGVsaXZlcnlfZGVhZGxpbmVgIGhhcyAqc3RyaWN0bHkqCnBhc3NlZCAoYG5vdyA+IGRlbGl2ZXJ5X2RlYWRsaW5lYDsgdGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgc3RpbGwKcmVmdXNlcyB3aXRoIGBEZWxpdmVyeURlYWRsaW5lTm90UGFzc2VkYCkgd2l0aG91dCBgY29uZmlybV9kZWxpdmVyeWAKZXZlciBoYXZpbmcgcnVuLiBSZXR1cm5zIHdoYXRldmVyJ3MgY3VycmVudGx5IGVzY3Jvd2VkIHRvIHRoZSBidXllcgphbmQgc2V0cyBgRm9yZmVpdGVkYC4KCkJ1eWVyLWdhdGVkLCBub3QgcGVybWlzc2lvbmxlc3Mg4oCUIHVubGlrZSBgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgLAp0aGUgYmVuZWZpY2lhcnkgaGVyZSBpcyBhIHNwZWNpZmljIHBhcnR5ICh0aGUgYnV5ZXIpIHJlY2xhaW1pbmcKd2hhdCdzIHJpZ2h0ZnVsbHkgdGhlaXJzLCB0aGUgc2FtZSByZWFzb25pbmcgYHJlY2xhaW1fdHJhbmNoZWAgdXNlcy4KCk5vdCByZWFjaGFibGUgZnJvbSBgRHJhZnRgOiBub3RoaW5nJ3MgZXZlciBiZWVuIGVzY3Jvd2VkIGF0IHRoYXQKcG9pbnQsIHNvIHRoZXJlJ3Mgbm90aGluZyB0byByZWNsYWltIGFuZCBubyByZWFsIGV2ZW50IGhhcwpvY2N1cnJlZCB3b3J0aCByZWNvcmRpbmcgYXMgYSBmb3JmZWl0dXJlLiBTaW5jZSBgbG9ja2AgcmVmdXNlcyBvbmNlCmBkZWxpdmVyeV9kZWFkbGluZWAgaGFzIHBhc3NlZCAoIzI3NyksIHRoZXJlIGlzIGFsc28gbm8gd2F5IHRvIHJlYWNoCmBMb2NrZWRgIHdpdGggdGhlIGRlbGl2ZXJ5IHdpbmRvdyBhbHJlYWR5IGNsb3NlZCwgc28gdGhpcyBzd2VlcCBjYW4Kb25seSBldmVyIGZpcmUgYWdhaW5zdCBhIHdpbmRvdyB0aGUgY29vcGVyYXRpdmUgYWN0dWFsbHkgaGFkLgAAAAAWcmVjbGFpbV9vbl9ub25kZWxpdmVyeQAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABUaGUgYnV5ZXItZGVmYXVsdCBwYXRoOiBgcmVtYWluZGVyX2RlYWRsaW5lYCBoYXMgKnN0cmljdGx5KiBwYXNzZWQKKGBub3cgPiByZW1haW5kZXJfZGVhZGxpbmVgKSB3aXRoIHRoZSByZW1haW5kZXIgbmV2ZXIgZnVuZGVkIOKAlCBpbgp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiB0aGlzIHJlZnVzZXMgd2l0aApgUmVtYWluZGVyV2luZG93Tm90UGFzc2VkYCwgc28gdGhlIGJ1eWVyJ3Mgb3duIGZ1bmRpbmcgd2luZG93IGlzCm5ldmVyIGN1dCBzaG9ydCBieSBhIHNlY29uZC4gU3dlZXBzIHdoYXRldmVyJ3MgY3VycmVudGx5IGVzY3Jvd2VkCih0aGUgZGVwb3NpdCwgb3Igd2hhdGV2ZXIgb2YgaXQgdGhlIGNvb3BlcmF0aXZlIGhhc24ndCBhbHJlYWR5CmNsYWltZWQpIHRvIHRoZSBjb29wZXJhdGl2ZSBhbmQgc2V0cyBgRGVmYXVsdGVkYCDigJQgdW5jb250ZXN0ZWQgYnkKY29uc3RydWN0aW9uLCBzbyB1bmxpa2UgYGNhbmNlbGAvYHJlYXNzaWduX2J1eWVyYCB0aGlzIG5lZWRzIG5vCmNvbnNlbnQgZnJvbSBhbnlvbmUuCgpQZXJtaXNzaW9ubGVzcywgZGVsaWJlcmF0ZWx5OiB0aGUgb3V0Y29tZSAoc3dlZXAgdG8gY29vcGVyYXRpdmUpCmRvZXNuJ3QgZGVwZW5kIG9uIHdobyBjYWxscyBpdCwgb25seSBvbiB3aGV0aGVyIHRoZSBkZWFkbGluZSBoYXMKcGFzc2VkLCB0aGUgc2FtZSByZWFzb25pbmcgYHJlY2xhaW1fdHJhbmNoZWAgd291bGQgdXNlIGlmIGl0CndlcmVuJ3QgYWxyZWFkeSBzY29wZWQgdG8gYmVuZWZpdCB0aGUgYnV5ZXIgc3BlY2lmaWNhbGx5LiBBbnlvbmUg4oCUCmluY2x1ZGluZyBhbiBvZmYtY2hhaW4gd2F0Y2hlciDigJQgY2FuIHRyaWdnZXIgaXQgb25jZSB0aGUgZmFjdCBvZgp0aGUgbWF0dGVyIChkZWFkbGluZSBwYXNzZWQsIHVuZnVuZGVkKSBpcyB0cnVlLgoKKipVbnJlYWNoYWJsZSBmb3IgYSBmdWxseS1wcmVwYWlkIGNvbW1pdG1lbnQgKCMyNzUpKio6IHdoZW4gdGhlCmFkdmFuY2UgYnBzIHN1bSB0byAxMCAwMDAgdGhlcmUgaXMgbm8gcmVtYWluZGVyLCBgcmVhZHlfAAAAF2V4cGlyZV9yZW1haW5kZXJfd2luZG93AAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABSZWNvcmRzIHdoZXRoZXIgc2V0dGxlbWVudCdzIEZYIHJlc29sdXRpb24gaXMgY3VycmVudGx5IGJsb2NrZWQKb24gYSBzdGFsZSBvcmFjbGUgcXVvdGUgKCMxKSDigJQgdGhlICJ3YWl0aW5nIG9uIGEgZnJlc2ggcXVvdGUiCnNpZ25hbCwgbWFkZSByZWFkYWJsZSBpbnN0ZWFkIG9mIGluZmVyYWJsZSBvbmx5IGZyb20gYSBmYWlsZWQKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjYWxsLgoKV2h5IHRoaXMgZXhpc3RzIGFzIGl0cyBvd24gY2FsbDogU29yb2JhbiByb2xscyBiYWNrIGV2ZXJ5IHN0YXRlCndyaXRlIGFuIGludm9jYXRpb24gbWFrZXMgd2hlbiBpdCByZXR1cm5zIGBFcnJgLCBzbwpgcmVzb2x2ZV9meF9zaG9ydGZhbGxgJ3MgYE9yYWNsZVN0YWxlYCByZWZ1c2FsIGNhbm5vdCBwZXJzaXN0IGFueQptYXJrZXIgb2YgaXRzIG93biDigJQgYnkgdGhlIHRpbWUgYSBjYWxsZXIgc2VlcyB0aGF0IGVycm9yLCBub3RoaW5nCndhcyByZWNvcmRlZC4gVGhpcyBwcm9iZSBpcyB0aGUgd3JpdGUgdGhhdCByZWZ1c2FsIGNhbid0IGJlOiBpdApydW5zIHRoZSBzYW1lIHN0YWxlbmVzcyBjaGVjayBhbmQgcmVjb3JkcyB0aGUgYW5zd2VyIGluCmBDb21taXRtZW50OjpmeF9xdW90ZV9zdGFsZWAsIHdoaWNoIGBnZXRfY29tbWl0bWVudGAgc3VyZmFjZXMgdG8KdGhlIEFQSS9pbmRleGVycy9VSS4KClNldHMgdGhlIGZsYWcgd2hlbiB0aGUgcXVvdGUgaXMgc3RhbGU7IGNsZWFycyBpdCB3aGVuIGEgZnJlc2gKcXVvdGUgaXMgcmVhZCDigJQgc28gdGhlIGZsYWcgc2VsZi1jb3JyZWN0cyB0aGUgbW9tZW50IFJlZmxlY3RvcgpwdWJsaXNoZXMgYSBmcmVzaCBvbmUsIHdpdGggbm8gcmV2ZXJzZSB0cmFuc2l0aW9uIHRvIGxlYXJuLiBBCm1pc3NpbmcgcXVvdGUgKGBPcmFjbGVQcmljZVVuYXZhaWxhYmxlYCkgcHJvcGFnYXRlcyBhcyBhbiBlcnJvcgppbnN0ZWFkIG9mIHNldHRpbmcgYW55dGhpbmc6ICJ0aGUgb3JhY2xlIGRvZXNuJ3QgcXVvdGUgdGhpcyBhc3NldAphdCBhbGwiIGlzIGEgcGVybWFuZW50IGNvbmZpAAAAF3JlZnJlc2hfZnhfcXVvdGVfc3RhdHVzAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAP9FeHRlbmRzIHRoZSBkZWxpdmVyeSB3aW5kb3cgYnkgbXV0dWFsIGNvbnNlbnQgd2hpbGUgdGhlIGNvbW1pdG1lbnQgaXMKc3RpbGwgcHJlLWRlbGl2ZXJ5IGFuZCB0aGUgb3JpZ2luYWwgZGVhZGxpbmUgaGFzIG5vdCBwYXNzZWQuIFRoZQpkZWFkbGluZSBpcyBtb25vdG9uaWM6IGEgY29uc2VudCBjYWxsIGNhbiBvbmx5IGFkZCB0aW1lLCBuZXZlciByZXZva2UKdGltZSB0aGF0IHdhcyBhbHJlYWR5IHByb21pc2VkIHRvIHRoZSBjb29wZXJhdGl2ZS4AAAAAGGV4dGVuZF9kZWxpdmVyeV9kZWFkbGluZQAAAAEAAAAAAAAADG5ld19kZWFkbGluZQAAAAYAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAsNUaGUgRlgtc2hvcnRmYWxsIGJ1eWVyLWRlZmF1bHQgcGF0aDogYGZ4X3Nob3J0ZmFsbF9kZWFkbGluZWAgaGFzCipzdHJpY3RseSogcGFzc2VkIChgbm93ID4gZnhfc2hvcnRmYWxsX2RlYWRsaW5lYDsgdGhlIGRlYWRsaW5lCnNlY29uZCBpdHNlbGYgc3RpbGwgcmVmdXNlcyB3aXRoIGBGeFNob3J0ZmFsbFdpbmRvd05vdFBhc3NlZGApIHdpdGgKdGhlIHRvcC11cCBuZXZlciBmdW5kZWQuIFN3ZWVwcyB3aGF0ZXZlcidzIGN1cnJlbnRseQplc2Nyb3dlZCB0byB0aGUgY29vcGVyYXRpdmUgYW5kIHNldHMgYFN0YXR1czo6RGVmYXVsdGVkYCDigJQgdGhlCipzYW1lKiBzdGF0dXMgYGV4cGlyZV9yZW1haW5kZXJfd2luZG93YCdzIGJ1eWVyLWRlZmF1bHQgYWxyZWFkeQp1c2VzLCBieSBleHBsaWNpdCBwcm9kdWN0IGRlY2lzaW9uIChzZWUgbW9kdWxlIGRvYyksIHdoaWNoIG1lYW5zCnRoZSBBUEkncyBleGlzdGluZyByZXB1dGF0aW9uIGNvbnNlcXVlbmNlIChpbW1lZGlhdGUgcGVybWFuZW50CmJhcikgYXBwbGllcyBoZXJlIHdpdGggbm8gY2hhbmdlcyBuZWVkZWQgdGhlcmUgYXQgYWxsLgoKUGVybWlzc2lvbmxlc3MsIHNhbWUgcmVhc29uaW5nIGFzIGBleHBpcmVfcmVtYWluZGVyX3dpbmRvd2A6IHRoZQpvdXRjb21lIGRvZXNuJ3QgZGVwZW5kIG9uIHdobyBjYWxscyBpdCwgb25seSBvbiB3aGV0aGVyIHRoZQpkZWFkbGluZSBoYXMgcGFzc2VkLgAAAAAaZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3cAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA" ]),
      options
    )
  }
  public readonly fromJSON = {
    lock: this.txFromJSON<Result<void>>,
        cancel: this.txFromJSON<Result<void>>,
        settle: this.txFromJSON<Result<void>>,
        get_status: this.txFromJSON<Result<Status>>,
        initialize: this.txFromJSON<Result<void>>,
        oracle_rate: this.txFromJSON<Result<OracleRate>>,
        add_evidence: this.txFromJSON<Result<void>>,
        flag_dispute: this.txFromJSON<Result<void>>,
        fund_remainder: this.txFromJSON<Result<void>>,
        get_allocation: this.txFromJSON<Result<Array<AllocationMember>>>,
        get_commitment: this.txFromJSON<Result<Commitment>>,
        reassign_buyer: this.txFromJSON<Result<void>>,
        set_allocation: this.txFromJSON<Result<void>>,
        claim_advance_1: this.txFromJSON<Result<void>>,
        claim_advance_2: this.txFromJSON<Result<void>>,
        mark_checkpoint: this.txFromJSON<Result<void>>,
        resolve_dispute: this.txFromJSON<Result<void>>,
        confirm_delivery: this.txFromJSON<Result<void>>,
        fund_arbiter_fee: this.txFromJSON<Result<void>>,
        available_actions: this.txFromJSON<Array<Action>>,
        fund_fx_shortfall: this.txFromJSON<Result<void>>,
        get_oracle_config: this.txFromJSON<Result<Option<OracleConfig>>>,
        reassign_operator: this.txFromJSON<Result<void>>,
        reclaim_advance_1: this.txFromJSON<Result<void>>,
        reclaim_advance_2: this.txFromJSON<Result<void>>,
        release_advance_1: this.txFromJSON<Result<void>>,
        release_advance_2: this.txFromJSON<Result<void>>,
        accept_arbitration: this.txFromJSON<Result<void>>,
        arbiter_rule_split: this.txFromJSON<Result<void>>,
        get_arbiter_config: this.txFromJSON<Result<Option<ArbiterConfig>>>,
        ready_for_delivery: this.txFromJSON<Result<void>>,
        get_commitment_view: this.txFromJSON<Result<CommitmentView>>,
        forfeit_arbiter_bond: this.txFromJSON<Result<void>>,
        get_dispute_evidence: this.txFromJSON<Result<Array<DisputeEvidence>>>,
        resolve_fx_shortfall: this.txFromJSON<Result<void>>,
        configure_arbitration: this.txFromJSON<Result<void>>,
        expire_dispute_window: this.txFromJSON<Result<void>>,
        get_arbitration_state: this.txFromJSON<Result<ArbitrationState>>,
        replace_oracle_config: this.txFromJSON<Result<void>>,
        resolve_dispute_split: this.txFromJSON<Result<void>>,
        expire_delivery_window: this.txFromJSON<Result<void>>,
        reclaim_on_nondelivery: this.txFromJSON<Result<void>>,
        expire_remainder_window: this.txFromJSON<Result<void>>,
        refresh_fx_quote_status: this.txFromJSON<Result<void>>,
        extend_delivery_deadline: this.txFromJSON<Result<void>>,
        expire_fx_shortfall_window: this.txFromJSON<Result<void>>
  }
}