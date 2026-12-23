#!/usr/bin/env bash
# scripts/blend-e2e.sh -- one HarvestLock deal against the live Blend V2 testnet
# pool (#438): deploy the escrow and the Blend adapter, lock with a yield
# strategy, advance the crop cycle, settle, and measure the yield.
#
# Usage:
#   ./scripts/blend-e2e.sh [--wait SECS] [--total STROOPS] [--output FILE]
#                          [--pool CONTRACT] [--asset CONTRACT] [--skip-build]
#
# Testnet only: the pool address below exists nowhere else, and the identities
# are funded by friendbot. Testnet is reset about four times a year; afterwards
# pass the new addresses from
# https://github.com/blend-capital/blend-utils/blob/main/testnet.contracts.json
#
# Requires `stellar` (v28+), `jq` and `node` on PATH, the wasm32v1-none target,
# and `npm ci` in scripts/. The escrow is deployed from a copy whose embedded doc
# strings are blanked, because the full build is over the network's contract size
# limit (scripts/strip-spec-docs.mjs); its code is unchanged.
# The run fails if any status, balance or accounting check fails.
set -euo pipefail

NETWORK=testnet
POOL=CCEBVDYM32YNYCVNRXQKDFFPISJJCV557CDZEIRBEE4NCV4KHPQ44HGF  # TestnetV2
ASSET=CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC # native XLM
TOTAL=80000000000                                              # 8,000 XLM
WAIT=180
OUTPUT=""
BUILD=1

die() { echo "error: $*" >&2; exit 1; }
log() { echo "==> $*" >&2; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --wait) WAIT="$2"; shift 2 ;;
    --total) TOTAL="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --pool) POOL="$2"; shift 2 ;;
    --asset) ASSET="$2"; shift 2 ;;
    --skip-build) BUILD=0; shift ;;
    -h|--help) sed -n '2,21s/^# \{0,1\}//p' "$0"; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done
command -v stellar >/dev/null || die "'stellar' not found on PATH"
command -v jq >/dev/null || die "'jq' not found on PATH"
command -v node >/dev/null || die "'node' not found on PATH"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
WASM_DIR="${CARGO_TARGET_DIR:-target}/wasm32v1-none/release"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
OUTPUT="${OUTPUT:-transcripts/blend-testnet-$STAMP.json}"
STEPS='[]'

(( BUILD )) && { log "Building WASM"; stellar contract build --locked >&2; }

ESCROW_WASM="$WASM_DIR/harvestlock_escrow.deploy.wasm"
node scripts/strip-spec-docs.mjs "$WASM_DIR/harvestlock_escrow.wasm" "$ESCROW_WASM" ||
  die "could not strip the spec docs (run \`npm ci\` in scripts/)"

for who in blend-buyer blend-coop blend-wh; do
  stellar keys address "$who" >/dev/null 2>&1 ||
    stellar keys generate "$who" --network "$NETWORK" --fund >&2
done
BUYER="$(stellar keys address blend-buyer)"
COOP="$(stellar keys address blend-coop)"
WH="$(stellar keys address blend-wh)"

# read CONTRACT FN [ARGS...] -- simulate only, print the JSON result
read_fn() {
  local id="$1"; shift
  local out
  for _ in 1 2 3 4; do
    if out="$(stellar contract invoke --id "$id" --source-account blend-buyer \
      --network "$NETWORK" --send=no -- "$@" 2>/dev/null)"; then
      printf '%s\n' "$out" | tail -n1
      return
    fi
    sleep 3
  done
  die "read $1 on $id failed"
}

balance() { read_fn "$ASSET" balance --id "$1" | jq -r .; }

snapshot() {
  local reserve state status
  reserve="$(read_fn "$POOL" get_reserve --asset "$ASSET")"
  state="$(read_fn "$ESCROW" get_yield_state)"
  status="$(read_fn "$ESCROW" get_status)"
  jq -cn --argjson status "$status" --argjson state "$state" \
    --argjson reserve "$reserve" \
    --arg position "$(read_fn "$ADAPTER" balance --id "$ESCROW" | jq -r .)" \
    --arg shares "$(read_fn "$ADAPTER" shares_of --id "$ESCROW" | jq -r .)" \
    --arg escrow "$(balance "$ESCROW")" --arg buyer "$(balance "$BUYER")" \
    --arg coop "$(balance "$COOP")" \
    '{status: $status, escrow_balance: $escrow, buyer_balance: $buyer,
      cooperative_balance: $coop, adapter_position: $position,
      adapter_btokens: $shares, pool_b_rate: $reserve.data.b_rate,
      pool_b_supply: $reserve.data.b_supply, pool_d_rate: $reserve.data.d_rate,
      pool_d_supply: $reserve.data.d_supply,
      principal_supplied: $state.principal_supplied,
      yield_distributed: $state.yield_distributed,
      loss_realized: $state.loss_realized, pending: $state.pending}'
}

record() { # ACTION CALLER TX
  local after
  after="$(snapshot)"
  STEPS="$(jq -c --arg a "$1" --arg c "$2" --arg t "$3" \
    --arg at "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --argjson s "$after" \
    '. + [{step: (length + 1), action: $a, caller: $c, tx_hash: $t, at: $at, after: $s}]' \
    <<<"$STEPS")"
  jq -r '"    \(.status) escrow=\(.escrow_balance) position=\(.adapter_position) pending=\(.pending | length)"' \
    <<<"$after" >&2
}

# send CALLER EXPECTED_STATUS FN [ARGS...]. Not retried: a timed-out
# transaction may still land, and a second one would hide that.
send() {
  local caller="$1" want="$2" out
  shift 2
  log "$1 ($caller)"
  out="$(stellar contract invoke --id "$ESCROW" --source-account "$caller" \
    --network "$NETWORK" --send=yes -- "$@" 2>&1)" || { echo "$out" >&2; die "$1 failed"; }
  local tx
  tx="$(grep -iE 'transaction' <<<"$out" | grep -oE '[a-f0-9]{64}' | head -n1)"
  sleep 6 # let every RPC node see the ledger before reading back
  record "$1" "$caller" "${tx:?no transaction hash for $1}"
  expect_status "$1" "$want"
}

expect_status() { # ACTION STATUS
  local got
  got="$(jq -r '.[-1].after.status' <<<"$STEPS")"
  [[ "$got" == "$2" ]] || die "after $1: expected $2, got $got"
}

deploy() { # NAME WASM [CONSTRUCTOR ARGS...]
  local name="$1" wasm="$2"
  shift 2
  log "Deploying $name ($(wc -c <"$wasm" | tr -d ' ') bytes)"
  local extra=()
  [[ $# -gt 0 ]] && extra=(-- "$@")
  DEPLOY_LOG="$(stellar contract deploy --wasm "$wasm" --source-account blend-buyer \
    --network "$NETWORK" ${extra[@]+"${extra[@]}"} 2>&1)" || { echo "$DEPLOY_LOG" >&2; die "deploy failed"; }
  DEPLOYED="$(grep -oE '\bC[A-Z2-7]{55}\b' <<<"$DEPLOY_LOG" | tail -n1)"
  log "$name: $DEPLOYED"
  sleep 6
}

deploy "Blend adapter" "$WASM_DIR/harvestlock_blend_adapter.wasm" --pool "$POOL" --asset "$ASSET"
ADAPTER="$DEPLOYED"
deploy "escrow" "$ESCROW_WASM"
ESCROW="$DEPLOYED"

TERMS="$(jq -cn --arg total "$TOTAL" '{total_amount: $total, advance1_bps: 1500,
  advance2_bps: 3500, claim_window_secs: 3600, remainder_window_secs: 3600,
  delivery_window_secs: 86400, contracted_quantity: 1000,
  grade_price_bps: [10000, 9000, 7500], floor_price_per_unit: "0",
  caller_bounty_bps: 0, draft_expiry_secs: 0}')"
META="$(jq -cn '{crop: "MAIZE", region: "KADUNA", season: 2026,
  agreement_hash: ("07" * 32)}')"
CONFIG="$(jq -cn --arg pool "$ADAPTER" '{pool: $pool, max_utilisation_bps: 10000,
  recipient: "Buyer", loss_bearer: "Buyer"}')"

BUYER_START="$(balance "$BUYER")"
COOP_START="$(balance "$COOP")"

send blend-buyer Draft initialize --buyer "$BUYER" --cooperative "$COOP" \
  --warehouse_operator "$WH" --token "$ASSET" --terms "$TERMS" --meta "$META"
log "configure_yield (blend-buyer + blend-coop)"
tx="$(BUYER_SECRET="$(stellar keys secret blend-buyer 2>/dev/null)" \
  COOP_SECRET="$(stellar keys secret blend-coop 2>/dev/null)" \
  node scripts/configure-yield.mjs "$ESCROW" "$ADAPTER")"
sleep 6
record configure_yield "blend-buyer + blend-coop" "$tx"
expect_status configure_yield Draft
send blend-buyer Locked lock

principal="$(jq -r '.[-1].after.principal_supplied' <<<"$STEPS")"
[[ "$principal" == "$((TOTAL * 3500 / 10000))" ]] ||
  die "lock supplied $principal, expected tranche 2 ($((TOTAL * 3500 / 10000)))"

send blend-coop Advance1Released release_advance_1
send blend-coop Advance1Released claim_advance_1
log "Waiting ${WAIT}s for interest"
sleep "$WAIT"
record "wait ${WAIT}s" - -
send blend-wh CheckpointPassed mark_checkpoint
send blend-coop Advance2Released release_advance_2
send blend-coop Advance2Released claim_advance_2 # just-in-time withdrawal
send blend-coop ReadyForDelivery ready_for_delivery
send blend-buyer ReadyForDelivery fund_remainder
send blend-wh Delivered confirm_delivery --delivered_quantity 1000 --grade_index 0
send blend-buyer Settled settle

# -- Measure and check -------------------------------------------------------
MEASURED="$(jq -c --argjson total "$TOTAL" '
  (map(select(.action == "lock"))[0]) as $lock | .[-1] as $end |
  ($lock.after.principal_supplied | tonumber) as $p |
  ($end.after.yield_distributed | tonumber) as $y |
  (($end.at | fromdate) - ($lock.at | fromdate)) as $secs |
  {principal_supplied: $p, position_right_after_lock: ($lock.after.adapter_position | tonumber),
   yield_distributed: $y, seconds_lock_to_settle: $secs,
   b_rate_at_lock: $lock.after.pool_b_rate, b_rate_at_settle: $end.after.pool_b_rate,
   loss_realized: ($end.after.loss_realized | tonumber),
   left_in_escrow: ($end.after.escrow_balance | tonumber),
   left_in_adapter: ($end.after.adapter_position | tonumber),
   pending: ($end.after.pending | length)}' <<<"$STEPS")"
echo "$MEASURED" | jq . >&2
jq -e '.yield_distributed > 0 and .left_in_escrow == 0 and .left_in_adapter == 0
  and .pending == 0 and .loss_realized == 0' <<<"$MEASURED" >/dev/null ||
  die "a final check failed (see the numbers above)"

mkdir -p "$(dirname "$OUTPUT")"
jq -n --arg stamp "$STAMP" --arg pool "$POOL" --arg asset "$ASSET" \
  --arg adapter "$ADAPTER" --arg escrow "$ESCROW" \
  --arg buyer "$BUYER" --arg coop "$COOP" --arg wh "$WH" \
  --arg bs "$BUYER_START" --arg cs "$COOP_START" \
  --arg cli "$(stellar --version | head -n1)" \
  --arg ewasm "$(sha256sum "$ESCROW_WASM" | cut -d' ' -f1)" \
  --arg awasm "$(sha256sum "$WASM_DIR/harvestlock_blend_adapter.wasm" | cut -d' ' -f1)" \
  --argjson terms "$TERMS" --argjson config "$CONFIG" \
  --argjson measured "$MEASURED" --argjson steps "$STEPS" \
  '{network: "testnet", timestamp: $stamp, stellar_cli: $cli, blend_pool: $pool,
    asset: $asset, adapter: $adapter, escrow: $escrow,
    wasm_sha256: {escrow: $ewasm, adapter: $awasm},
    identities: {buyer: $buyer, cooperative: $coop, warehouse: $wh},
    starting_balances: {buyer: $bs, cooperative: $cs},
    terms: $terms, yield_config: $config, measured: $measured, steps: $steps}' >"$OUTPUT"
log "Transcript: $OUTPUT"
