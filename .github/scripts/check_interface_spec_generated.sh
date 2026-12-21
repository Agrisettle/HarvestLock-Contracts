#!/usr/bin/env bash
# Keeps docs/interface-spec.json and the generated parts of
# docs/0002-interface-spec.md in step with the built WASM (#488).
#
#   bash .github/scripts/check_interface_spec_generated.sh            # check
#   bash .github/scripts/check_interface_spec_generated.sh --update   # accept
#
# WASM=<path> checks an already-built WASM (CI passes the one it just built);
# otherwise `stellar contract build --locked` builds it, as in
# check_interface_snapshot.sh. Needs Python 3.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mode="check"
case "${1:-}" in
  "") ;;
  --update) mode="update" ;;
  -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
  *) echo "error: unknown argument '$1' (expected --update)" >&2; exit 2 ;;
esac

if [[ -z "${PYTHON:-}" ]]; then
  if command -v python3 >/dev/null 2>&1 && python3 -c 'import sys' >/dev/null 2>&1; then
    PYTHON=python3
  else
    PYTHON=python
  fi
fi

if [[ -z "${WASM:-}" ]]; then
  command -v stellar >/dev/null 2>&1 || { echo "error: the Stellar CLI is not on PATH; build the WASM and pass WASM=..." >&2; exit 1; }
  stellar contract build --locked >&2
  WASM="target/wasm32v1-none/release/harvestlock_escrow.wasm"
fi
[[ -f "$WASM" ]] || { echo "error: WASM not found at $WASM" >&2; exit 1; }
exec "$PYTHON" "$HERE/interface_spec.py" "$mode" "$WASM"
