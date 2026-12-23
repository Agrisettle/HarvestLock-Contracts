#!/bin/sh
# scripts/deploy.sh — scripted deploy for the HarvestLock escrow contract.
#
# Usage:
#   ./scripts/deploy.sh --network testnet|futurenet|local [--contract escrow|receipt-registry] [--source <account>] <terms.json>
#   ./scripts/deploy.sh --network testnet [options...] (see --help)
#
# Builds the WASM artifact, uploads it to the target network only when its
# hash is not already installed there (re-running with the same WASM skips
# the upload), deploys a contract instance, and calls `initialize` with the
# terms as the `buyer` (or `--source`) identity. Prints the deployed contract ID
# and WASM hash as JSON on stdout.
#
# Requires:
#   - `stellar` CLI on PATH (stellar-cli v28+, prebuilt per
#     docs/dev-setup-troubleshooting.md)
#   - `jq` on PATH (to read the terms JSON)
#   - a funded source identity in the stellar keystore
#     (see scripts/bootstrap-identities.sh)
#
# The terms JSON must name every `initialize` argument:
#   buyer, cooperative, warehouse_operator, token,
#   total_amount, advance1_bps, advance2_bps,
#   claim_window_secs, remainder_window_secs, delivery_window_secs,
#   contracted_quantity, grade_price_bps, oracle_config
# `oracle_config` may be `null` for a plain deal, or an object with
#   oracle_contract, price_asset, max_age_secs, denominated_amount
# for an oracle-configured deal (passed via --oracle_config-file-path).
#
# Since #270 the eight numeric/list terms above are sent to `initialize` as
# one named `CommitmentTerms` JSON object (`--terms`), not as positional
# flags; the parties, the token and `oracle_config` stay separate arguments.
#
# `CommitmentTerms` has since grown optional policy fields. The terms JSON may
# set any of floor_price_per_unit, caller_bounty_bps, draft_expiry_secs,
# payout_rung, coop_margin_bps, wallet_rebind_cooldown_secs,
# departed_member_policy, member_claim_window_secs and kyb_attestor; each
# defaults to the plain-deal value the escrow's own tests use (0,
# "Transparent", "ToCooperative", null). `initialize` also takes a
# `CommitmentMeta` (#456): set `meta: {crop, region, season, agreement_hash}`
# in the terms JSON or pass --crop/--region/--season/--agreement-hash. The
# season defaults to the current UTC year and must match any receipt-registry
# capacity booking the escrow relies on (#412). `price_index_config` is sent
# as null (a fixed-price deal).
set -eu

ROOT_DIR=$(cd "$(dirname "$0")/.." && pwd)
CRATE_DIR="$ROOT_DIR/contracts/escrow"
WASM="$ROOT_DIR/target/wasm32v1-none/release/harvestlock_escrow.wasm"

usage() {
    echo "Usage: $0 --network testnet|futurenet|local [--contract escrow|receipt-registry] [--source <account>] [--wasm-hash <hash>] [--legacy-interface] [<terms.json>]" >&2
    exit 2
}

err() {
    echo "error: $*" >&2
    exit 2
}

extract_tx_hash() {
    grep -oE 'Signing transaction: [a-f0-9]{64}' "$1" | awk '{print $3}' | head -n1
}

run_initialize() {
    local log_file
    log_file=$(mktemp)
    if ! stellar contract invoke --id "$contract_id" --source-account "$source_account" --network "$network" -- "$@" >/dev/null 2>"$log_file"; then
        cat "$log_file" >&2
        rm -f "$log_file"
        return 1
    fi
    init_tx_hash=$(extract_tx_hash "$log_file")
    rm -f "$log_file"
}

network=""
source_account="buyer"
terms_file=""
wasm_hash_override=""
legacy_interface=0
contract_type="escrow"

buyer_addr=""
coop_addr=""
wh_addr=""
token_addr=""
total_amount=""
advance1_bps=""
advance2_bps=""
claim_window_secs=""
remainder_window_secs=""
delivery_window_secs=""
contracted_quantity=""
grade_price_bps=""
oracle_config="null"
extra_terms="{}"
meta_crop=""
meta_region=""
meta_season=""
meta_agreement_hash=""

while [ $# -gt 0 ]; do
    case "$1" in
        --network)
            [ $# -gt 1 ] || err "--network requires a value"
            network="$2"; shift 2 ;;
        --network=*)
            network="${1#--network=}"; shift ;;
        --contract)
            [ $# -gt 1 ] || err "--contract requires a value"
            contract_type="$2"; shift 2 ;;
        --contract=*)
            contract_type="${1#--contract=}"; shift ;;
        --source|--source-account)
            [ $# -gt 1 ] || err "$1 requires a value"
            source_account="$2"; shift 2 ;;
        --wasm-hash)
            [ $# -gt 1 ] || err "$1 requires a value"
            wasm_hash_override="$2"; shift 2 ;;
        --legacy-interface)
            legacy_interface=1; shift ;;
        --source=*|--source-account=*)
            source_account="${1#*=}"; shift ;;
        --buyer)
            [ $# -gt 1 ] || err "$1 requires a value"
            buyer_addr="$2"; shift 2 ;;
        --cooperative)
            [ $# -gt 1 ] || err "$1 requires a value"
            coop_addr="$2"; shift 2 ;;
        --warehouse-operator)
            [ $# -gt 1 ] || err "$1 requires a value"
            wh_addr="$2"; shift 2 ;;
        --token)
            [ $# -gt 1 ] || err "$1 requires a value"
            token_addr="$2"; shift 2 ;;
        --total-amount)
            [ $# -gt 1 ] || err "$1 requires a value"
            total_amount="$2"; shift 2 ;;
        --advance1-bps)
            [ $# -gt 1 ] || err "$1 requires a value"
            advance1_bps="$2"; shift 2 ;;
        --advance2-bps)
            [ $# -gt 1 ] || err "$1 requires a value"
            advance2_bps="$2"; shift 2 ;;
        --claim-window-secs)
            [ $# -gt 1 ] || err "$1 requires a value"
            claim_window_secs="$2"; shift 2 ;;
        --remainder-window-secs)
            [ $# -gt 1 ] || err "$1 requires a value"
            remainder_window_secs="$2"; shift 2 ;;
        --delivery-window-secs)
            [ $# -gt 1 ] || err "$1 requires a value"
            delivery_window_secs="$2"; shift 2 ;;
        --contracted-quantity)
            [ $# -gt 1 ] || err "$1 requires a value"
            contracted_quantity="$2"; shift 2 ;;
        --grade-price-bps)
            [ $# -gt 1 ] || err "$1 requires a value"
            grade_price_bps="$2"; shift 2 ;;
        --oracle-config)
            [ $# -gt 1 ] || err "$1 requires a value"
            oracle_config="$2"; shift 2 ;;
        --crop)
            [ $# -gt 1 ] || err "$1 requires a value"
            meta_crop="$2"; shift 2 ;;
        --region)
            [ $# -gt 1 ] || err "$1 requires a value"
            meta_region="$2"; shift 2 ;;
        --season)
            [ $# -gt 1 ] || err "$1 requires a value"
            meta_season="$2"; shift 2 ;;
        --agreement-hash)
            [ $# -gt 1 ] || err "$1 requires a value"
            meta_agreement_hash="$2"; shift 2 ;;
        --json)
            shift ;; # accepted for backwards-compatibility
        --help|-h) usage ;;
        --*) err "unknown option: $1" ;;
        *)
            if [ -z "$terms_file" ]; then
                terms_file="$1"; shift
            else
                err "unexpected argument: $1"
            fi ;;
    esac
done

[ -n "$network" ] || err "--network is required"
case "$network" in
    testnet|futurenet|local) ;;
    *) err "--network must be one of testnet, futurenet or local (got: $network)" ;;
esac
case "$contract_type" in
    escrow|receipt-registry) ;;
    *) err "--contract must be escrow or receipt-registry (got: $contract_type)" ;;
esac

command -v stellar >/dev/null 2>&1 || err "'stellar' CLI not found on PATH (install stellar-cli, see docs/dev-setup-troubleshooting.md)"
command -v jq >/dev/null 2>&1 || err "'jq' not found on PATH (install jq to parse the terms JSON)"
command -v sha256sum >/dev/null 2>&1 || err "'sha256sum' not found on PATH (needed to compute the WASM hash)"

# The source keystore identity signs both the deploy and the `initialize` call.
stellar keys address "$source_account" >/dev/null 2>&1 || err "$source_account identity not found in the stellar keystore (run scripts/bootstrap-identities.sh first)"

if [ "$contract_type" = "receipt-registry" ]; then
    registry_crate="$ROOT_DIR/contracts/receipt-registry"
    registry_wasm="$ROOT_DIR/target/wasm32v1-none/release/harvestlock_receipt_registry.wasm"
    if [ -n "$wasm_hash_override" ]; then
        wasm_hash="$wasm_hash_override"
        echo "==> Using installed receipt registry WASM hash: $wasm_hash" >&2
    else
        echo "==> Building receipt registry WASM artifact ($network)" >&2
        ( cd "$registry_crate" && stellar contract build --locked )
        [ -f "$registry_wasm" ] || err "WASM artifact not produced at $registry_wasm"
        echo "==> Installing receipt registry WASM on $network" >&2
        upload_output=$(stellar contract upload --wasm "$registry_wasm" --source-account "$source_account" --network "$network")
        wasm_hash=$(echo "$upload_output" | tail -1)
    fi
    echo "==> Deploying receipt registry instance" >&2
    deploy_log=$(mktemp)
    if ! contract_id=$(stellar contract deploy --wasm-hash "$wasm_hash" --source-account "$source_account" --network "$network" 2>"$deploy_log"); then
        cat "$deploy_log" >&2
        rm -f "$deploy_log"
        exit 1
    fi
    deploy_tx_hash=$(extract_tx_hash "$deploy_log")
    rm -f "$deploy_log"
    printf '{"contract_id":"%s","deploy_tx_hash":"%s","wasm_hash":"%s","network":"%s","contract_type":"receipt-registry"}\n' \
        "$contract_id" "$deploy_tx_hash" "$wasm_hash" "$network"
    exit 0
fi

# Build and install the escrow WASM only for escrow deployments.
if [ -n "$wasm_hash_override" ]; then
    wasm_hash="$wasm_hash_override"
    echo "==> Using installed WASM hash: $wasm_hash" >&2
else
    echo "==> Building WASM artifact ($network)" >&2
    ( cd "$CRATE_DIR" && stellar contract build --locked )
    [ -f "$WASM" ] || err "WASM artifact not produced at $WASM"

    wasm_hash=$(sha256sum "$WASM" | awk '{print $1}')
    echo "==> WASM hash: $wasm_hash" >&2
    echo "==> Installing WASM on $network" >&2
    upload_output=$(stellar contract upload --wasm "$WASM" --source-account "$source_account" --network "$network")
    wasm_hash=$(echo "$upload_output" | tail -1)
    echo "==> WASM installed: $wasm_hash" >&2
fi

# 3. Read the terms from file if provided.
if [ -n "$terms_file" ]; then
    [ -f "$terms_file" ] || err "terms file not found: $terms_file"
    buyer_addr=$(jq -r '.buyer' "$terms_file")
    coop_addr=$(jq -r '.cooperative' "$terms_file")
    wh_addr=$(jq -r '.warehouse_operator' "$terms_file")
    token_addr=$(jq -r '.token' "$terms_file")
    total_amount=$(jq -r '.total_amount' "$terms_file")
    advance1_bps=$(jq -r '.advance1_bps' "$terms_file")
    advance2_bps=$(jq -r '.advance2_bps' "$terms_file")
    claim_window_secs=$(jq -r '.claim_window_secs' "$terms_file")
    remainder_window_secs=$(jq -r '.remainder_window_secs' "$terms_file")
    delivery_window_secs=$(jq -r '.delivery_window_secs' "$terms_file")
    contracted_quantity=$(jq -r '.contracted_quantity' "$terms_file")
    grade_price_bps=$(jq -c '.grade_price_bps' "$terms_file")
    oracle_config=$(jq -c '.oracle_config' "$terms_file")
    extra_terms=$(jq -c '{floor_price_per_unit, caller_bounty_bps, draft_expiry_secs, payout_rung,
        coop_margin_bps, wallet_rebind_cooldown_secs, departed_member_policy,
        member_claim_window_secs, kyb_attestor} | with_entries(select(.value != null))' "$terms_file")
    [ -n "$meta_crop" ] || meta_crop=$(jq -r '.meta.crop // empty' "$terms_file")
    [ -n "$meta_region" ] || meta_region=$(jq -r '.meta.region // empty' "$terms_file")
    [ -n "$meta_season" ] || meta_season=$(jq -r '.meta.season // empty' "$terms_file")
    [ -n "$meta_agreement_hash" ] || meta_agreement_hash=$(jq -r '.meta.agreement_hash // empty' "$terms_file")
fi

# If buyer was specified as a keystore name and stellar keys address knows it, resolve it.
if [ -n "$buyer_addr" ] && ! echo "$buyer_addr" | grep -qE '^G[A-Z0-9]{55}$'; then
    buyer_addr=$(stellar keys address "$buyer_addr" 2>/dev/null || echo "$buyer_addr")
fi
if [ -n "$coop_addr" ] && ! echo "$coop_addr" | grep -qE '^G[A-Z0-9]{55}$'; then
    coop_addr=$(stellar keys address "$coop_addr" 2>/dev/null || echo "$coop_addr")
fi
if [ -n "$wh_addr" ] && ! echo "$wh_addr" | grep -qE '^G[A-Z0-9]{55}$'; then
    wh_addr=$(stellar keys address "$wh_addr" 2>/dev/null || echo "$wh_addr")
fi

# Validate every required terms field is present and non-null.
require_field() {
    case "$2" in
        ""|null) err "terms parameter is missing or required: $1" ;;
    esac
}
require_field buyer "$buyer_addr"
require_field cooperative "$coop_addr"
require_field warehouse_operator "$wh_addr"
require_field token "$token_addr"
require_field total_amount "$total_amount"
require_field advance1_bps "$advance1_bps"
require_field advance2_bps "$advance2_bps"
require_field claim_window_secs "$claim_window_secs"
require_field remainder_window_secs "$remainder_window_secs"
require_field delivery_window_secs "$delivery_window_secs"
require_field contracted_quantity "$contracted_quantity"
require_field grade_price_bps "$grade_price_bps"

# The agreed terms as one struct (#270), with the later optional policy fields
# at their plain-deal defaults unless the terms file sets them.
terms_json=$(jq -c -n \
    --argjson total_amount "$total_amount" \
    --argjson advance1_bps "$advance1_bps" \
    --argjson advance2_bps "$advance2_bps" \
    --argjson claim_window_secs "$claim_window_secs" \
    --argjson remainder_window_secs "$remainder_window_secs" \
    --argjson delivery_window_secs "$delivery_window_secs" \
    --argjson contracted_quantity "$contracted_quantity" \
    --argjson grade_price_bps "$grade_price_bps" \
    --argjson extra "$extra_terms" \
    '{total_amount: $total_amount, advance1_bps: $advance1_bps, advance2_bps: $advance2_bps, claim_window_secs: $claim_window_secs, remainder_window_secs: $remainder_window_secs, delivery_window_secs: $delivery_window_secs, contracted_quantity: $contracted_quantity, grade_price_bps: $grade_price_bps,
      floor_price_per_unit: 0, caller_bounty_bps: 0, draft_expiry_secs: 0, payout_rung: "Transparent", coop_margin_bps: 0,
      wallet_rebind_cooldown_secs: 0, departed_member_policy: "ToCooperative", member_claim_window_secs: 0, kyb_attestor: null}
     + $extra
     # stellar-cli reads i128 values from JSON strings, not numbers.
     | .total_amount |= tostring | .floor_price_per_unit |= tostring')

# Immutable commitment metadata (#456). The season must match any
# receipt-registry capacity booking the escrow will rely on (#412).
[ -n "$meta_season" ] || meta_season=$(date -u +%Y)
echo "$meta_season" | grep -qE '^[0-9]+$' || err "--season must be a year, got: $meta_season"
[ -n "$meta_agreement_hash" ] || meta_agreement_hash="0000000000000000000000000000000000000000000000000000000000000000"
echo "$meta_agreement_hash" | grep -qE '^[0-9a-fA-F]{64}$' || err "--agreement-hash must be 64 hex characters"
meta_json=$(jq -c -n \
    --arg crop "${meta_crop:-UNSPECIFIED}" \
    --arg region "${meta_region:-UNSPECIFIED}" \
    --argjson season "$meta_season" \
    --arg agreement_hash "$meta_agreement_hash" \
    '{crop: $crop, region: $region, season: $season, agreement_hash: $agreement_hash}')

# 4. Deploy a contract instance from the installed WASM.
echo "==> Deploying contract instance" >&2
deploy_log=$(mktemp)
contract_id=$(stellar contract deploy --wasm-hash "$wasm_hash" --source-account "$source_account" --network "$network" 2>"$deploy_log")
deploy_tx_hash=$(extract_tx_hash "$deploy_log")
rm -f "$deploy_log"
echo "==> Contract ID: $contract_id" >&2

# 5. Call `initialize` with the terms as the source identity.
echo "==> Calling initialize" >&2
if [ "$legacy_interface" -eq 1 ]; then
    if [ "$oracle_config" = "null" ] || [ -z "$oracle_config" ]; then
        run_initialize \
            initialize \
            --buyer "$buyer_addr" --cooperative "$coop_addr" --warehouse_operator "$wh_addr" \
            --token "$token_addr" \
            --total_amount "$total_amount" --advance1_bps "$advance1_bps" \
            --advance2_bps "$advance2_bps" --claim_window_secs "$claim_window_secs" \
            --remainder_window_secs "$remainder_window_secs" \
            --delivery_window_secs "$delivery_window_secs" \
            --contracted_quantity "$contracted_quantity" \
            --grade_price_bps "$grade_price_bps" \
            --oracle_config null
    else
        oracle_config=$(printf '%s' "$oracle_config" | jq -c '.denominated_amount |= tostring')
        run_initialize \
            initialize \
            --buyer "$buyer_addr" --cooperative "$coop_addr" --warehouse_operator "$wh_addr" \
            --token "$token_addr" \
            --total_amount "$total_amount" --advance1_bps "$advance1_bps" \
            --advance2_bps "$advance2_bps" --claim_window_secs "$claim_window_secs" \
            --remainder_window_secs "$remainder_window_secs" \
            --delivery_window_secs "$delivery_window_secs" \
            --contracted_quantity "$contracted_quantity" \
            --grade_price_bps "$grade_price_bps" \
            --oracle_config "$oracle_config"
    fi
elif [ "$oracle_config" = "null" ] || [ -z "$oracle_config" ]; then
    run_initialize \
        initialize \
        --buyer "$buyer_addr" --cooperative "$coop_addr" --warehouse-operator "$wh_addr" \
        --token "$token_addr" \
        --terms "$terms_json" \
        --meta "$meta_json" \
        --oracle-config null \
        --price-index-config null
else
    oracle_file=$(mktemp)
    printf '%s' "$oracle_config" > "$oracle_file"
    run_initialize \
        initialize \
        --buyer "$buyer_addr" --cooperative "$coop_addr" --warehouse-operator "$wh_addr" \
        --token "$token_addr" \
        --terms "$terms_json" \
        --meta "$meta_json" \
        --oracle_config-file-path "$oracle_file" \
        --price-index-config null
    rm -f "$oracle_file"
fi

# 6. Print the deployed contract ID and WASM hash as JSON.
printf '{"contract_id":"%s","deploy_tx_hash":"%s","init_tx_hash":"%s","wasm_hash":"%s","network":"%s"}\n' \
    "$contract_id" "$deploy_tx_hash" "$init_tx_hash" "$wasm_hash" "$network"
echo "==> Deployed $contract_id (WASM $wasm_hash) on $network" >&2
