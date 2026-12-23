#!/usr/bin/env bash
# Generate (or drift-check) the receipt-registry TypeScript bindings.

set -euo pipefail

usage() {
  cat <<'USAGE'
Usage: scripts/gen-receipt-registry-bindings.sh [--check]

Without --check, regenerate bindings/typescript/receipt-registry from the
receipt-registry WASM. With --check, compare fresh output without modifying
the committed bindings.
USAGE
}

CHECK_MODE=0
case "${1:-}" in
  --check) CHECK_MODE=1 ;;
  -h|--help) usage; exit 0 ;;
  "") ;;
  *) echo "error: unknown argument '$1'" >&2; usage >&2; exit 2 ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
CRATE_DIR="$REPO_ROOT/contracts/receipt-registry"
WASM_PATH="$REPO_ROOT/target/wasm32v1-none/release/harvestlock_receipt_registry.wasm"
COMMITTED_DIR="$REPO_ROOT/bindings/typescript/receipt-registry"

if ! command -v stellar >/dev/null 2>&1; then
  echo "error: 'stellar' not found on PATH; install stellar-cli as described in docs/dev-setup-troubleshooting.md" >&2
  exit 1
fi
PINNED_CLI_VERSION="${STELLAR_CLI_VERSION:-30.0.1}"
CLI_VERSION_OUT="$(stellar --version 2>/dev/null | head -n1 || true)"
if [[ "$CLI_VERSION_OUT" != *"$PINNED_CLI_VERSION"* ]]; then
  echo "warning: stellar-cli reports '$CLI_VERSION_OUT'; receipt-registry bindings expect $PINNED_CLI_VERSION." >&2
  echo "         Override with STELLAR_CLI_VERSION=... for a deliberate regeneration." >&2
fi

(cd "$CRATE_DIR" && stellar contract build --locked)
if [[ ! -f "$WASM_PATH" ]]; then
  echo "error: WASM not produced at $WASM_PATH" >&2
  exit 1
fi

TMP_BASE="$(mktemp -d)"
trap 'rm -rf "$TMP_BASE"' EXIT
TMP_OUT="$TMP_BASE/receipt-registry"
stellar contract bindings typescript \
  --wasm "$WASM_PATH" \
  --output-dir "$TMP_OUT" \
  --overwrite
sed -i 's/[[:blank:]]*$//' "$TMP_OUT/src/index.ts"
sha256sum "$WASM_PATH" | awk '{print $1}' > "$TMP_OUT/.wasm-sha256"

if [[ $CHECK_MODE -eq 1 ]]; then
  if [[ ! -d "$COMMITTED_DIR" ]]; then
    echo "error: $COMMITTED_DIR missing; run scripts/gen-receipt-registry-bindings.sh" >&2
    exit 1
  fi
  if diff -r --exclude=.gitignore --exclude=README.md "$COMMITTED_DIR" "$TMP_OUT" >/dev/null; then
    echo "OK: receipt-registry bindings match the current WASM."
  else
    echo "DRIFT: regenerate with scripts/gen-receipt-registry-bindings.sh" >&2
    diff -r --exclude=.gitignore --exclude=README.md "$COMMITTED_DIR" "$TMP_OUT" >&2 || true
    exit 1
  fi
  exit 0
fi

README=""
GITIGNORE=""
if [[ -f "$COMMITTED_DIR/README.md" ]]; then
  README="$(mktemp)"
  cp "$COMMITTED_DIR/README.md" "$README"
fi
if [[ -f "$COMMITTED_DIR/.gitignore" ]]; then
  GITIGNORE="$(mktemp)"
  cp "$COMMITTED_DIR/.gitignore" "$GITIGNORE"
fi
rm -rf "$COMMITTED_DIR"
mkdir -p "$COMMITTED_DIR"
cp -R "$TMP_OUT"/. "$COMMITTED_DIR/"
if [[ -n "$README" ]]; then
  cp "$README" "$COMMITTED_DIR/README.md"
  rm -f "$README"
fi
if [[ -n "$GITIGNORE" ]]; then
  cp "$GITIGNORE" "$COMMITTED_DIR/.gitignore"
  rm -f "$GITIGNORE"
fi
echo "OK: generated $COMMITTED_DIR"
