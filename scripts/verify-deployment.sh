#!/usr/bin/env bash
# Checks that a deployed contract runs WASM built and attested by this
# repository's release workflow (#470).
#
#   scripts/verify-deployment.sh <contract-id> [--network testnet|mainnet|...]
#                                [--repo owner/name]
#
# Exit status: 0 verified, 1 not verified, 2 usage or fetch error.
# Needs the `stellar` CLI and an authenticated `gh`.
set -euo pipefail

usage() {
  echo "usage: $0 <contract-id> [--network <name>] [--repo <owner/name>]" >&2
  exit 2
}

contract_id=''
network=testnet
repo=Agrisettle/HarvestLock-Contracts
while [[ $# -gt 0 ]]; do
  case $1 in
    --network) [[ $# -ge 2 ]] || usage; network=$2; shift 2 ;;
    --repo) [[ $# -ge 2 ]] || usage; repo=$2; shift 2 ;;
    -*) usage ;;
    *) [[ -z $contract_id ]] || usage; contract_id=$1; shift ;;
  esac
done
[[ $contract_id =~ ^C[A-Z2-7]{55}$ ]] || usage

for tool in stellar gh sha256sum; do
  command -v "$tool" >/dev/null || { echo "error: $tool is not installed" >&2; exit 2; }
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
wasm=$work/onchain.wasm

if ! stellar contract fetch --id "$contract_id" --network "$network" --out-file "$wasm" || [[ ! -s $wasm ]]; then
  echo "error: could not fetch the WASM of $contract_id on $network" >&2
  exit 2
fi
hash=$(sha256sum "$wasm" | cut -d' ' -f1)
echo "contract:  $contract_id ($network)"
echo "wasm hash: $hash"

# The attestation is looked up by the digest of the bytes fetched from the
# chain, so success means exactly these bytes came out of the release workflow.
if gh attestation verify "$wasm" --repo "$repo" \
  --signer-workflow "$repo/.github/workflows/release.yml" \
  --deny-self-hosted-runners; then
  echo "VERIFIED: built by $repo's release workflow"
else
  echo "NOT VERIFIED: no valid release attestation from $repo for this WASM" >&2
  exit 1
fi
