#!/usr/bin/env bash
# Generate (or drift-check) the TypeScript bindings under
# `bindings/typescript/` from the escrow contract's WASM.
#
# Issue #266 asked for this: `docs/ts-bindings-comparison.md` recommends
# adopting the generated bindings — `stellar contract bindings typescript`
# output, which embeds the contract's spec — as the authoritative encoder
# for the sibling `HarvestLock` app. The bindings are only authoritative if
# they're actually *in* the repo from the same WASM every deploy ships, and
# they stay authoritative only if drift between the committed copy and the
# current WASM is caught before a PR lands. This script is both:
#
#   scripts/gen-bindings.sh          # regenerate `bindings/typescript/`
#   scripts/gen-bindings.sh --check  # regenerate into a temp dir, diff
#                                    # against the committed copy, exit
#                                    # non-zero on drift (CI mode)
#
# ## Pinned CLI version
#
# `stellar-cli 30.0.1` is what `docs/ts-bindings-comparison.md` §1 uses to
# produce the committed bindings, so it is the version this script expects
# by default. A different CLI version can produce a different (though
# usually compatible) emission; the point of the drift check is to catch
# that before it merges. Override via `STELLAR_CLI_VERSION` if a deliberate
# upgrade is being made, and update the pin in this script, the doc, and
# the Reference section of the README in the same PR.
#
# ## CI and local use
#
# `.github/workflows/test.yml` runs `--check` after building the WASM, so a
# public signature change cannot merge without regenerated bindings. The
# generation mode remains available for contributors to refresh the vendored
# package locally.
#
# ## Dependencies
#
# * `stellar-cli` on PATH (installed via `cargo install stellar-cli
#   --version "$STELLAR_CLI_VERSION" --locked`), used to both build the
#   WASM and emit the bindings.
# * The pinned Rust toolchain (`rust-toolchain.toml` picks it up
#   automatically) with the `wasm32v1-none` target.
# * `diff` and `sha256sum` from any standard Unix environment.
#
# ## Output
#
# A directory `bindings/typescript/` holding the full generated package:
# `package.json`, `src/`, the embedded spec, and the sdk peer dep. The
# README in that directory is kept across regenerations by excluding it
# from the overwrite (see the rsync-style step below) — the generated
# tree's own README is overwritten on each generation, but the in-repo
# README documents what the directory is *for*, not what the CLI emitted.

set -euo pipefail

usage() {
  cat <<'USAGE'
Usage: scripts/gen-bindings.sh [--check]

Without --check: regenerates bindings/typescript/ from the current WASM,
overwriting whatever is there. The committed copy becomes the new
baseline; commit the result.

With --check: regenerates into a temporary directory and `diff`s it
against the committed bindings/typescript/. Exits 0 if byte-identical, 1
if drift is detected (the expected CI invocation). No files are
modified.

Environment:
  STELLAR_CLI_VERSION   Override the pinned stellar-cli version
                        (default: 30.0.1).
USAGE
}

CHECK_MODE=0
case "${1:-}" in
  --check) CHECK_MODE=1 ;;
  -h|--help) usage; exit 0 ;;
  "") ;;
  *) echo "error: unknown argument '$1'" >&2; usage >&2; exit 2 ;;
esac

# Resolve repo root from the script's own location, so this works
# regardless of the caller's CWD (CI, a developer's shell, a git hook).
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT"

PINNED_CLI_VERSION="${STELLAR_CLI_VERSION:-30.0.1}"
WASM_PATH="target/wasm32v1-none/release/harvestlock_escrow.wasm"
COMMITTED_DIR="bindings/typescript"

if ! command -v stellar >/dev/null 2>&1; then
  cat >&2 <<EOF
error: 'stellar' not found on PATH.

Install the pinned CLI with:
  cargo install stellar-cli --version $PINNED_CLI_VERSION --locked
EOF
  exit 1
fi

# A version mismatch is a warning, not a hard error, because
# \`stellar-cli\` versions are forward-compatible for this generation
# surface in practice — but any mismatch should produce a visible note so
# an unexpected bindings-diff doesn't look like contract drift when it's
# really a CLI drift.
CLI_VERSION_OUT="$(stellar --version 2>/dev/null | head -n1 || true)"
if [[ "$CLI_VERSION_OUT" != *"$PINNED_CLI_VERSION"* ]]; then
  echo "warning: stellar-cli reports '$CLI_VERSION_OUT'; this script pins $PINNED_CLI_VERSION." >&2
  echo "         Override with STELLAR_CLI_VERSION=... if the mismatch is deliberate." >&2
fi

echo "==> building WASM at $WASM_PATH"
stellar contract build --locked

if [[ ! -f "$WASM_PATH" ]]; then
  echo "error: WASM not produced at $WASM_PATH after 'stellar contract build'." >&2
  exit 1
fi

WASM_HASH="$(sha256sum "$WASM_PATH" | awk '{print $1}')"
echo "==> WASM sha256: $WASM_HASH"

# Always emit into a fresh temp dir first, regardless of mode — so an
# interrupted run can never leave the committed tree in a half-generated
# state.
# The CLI uses the output directory's basename as the npm package name and
# rejects mktemp's mixed-case names, so generate into a fixed subdirectory.
TMP_BASE="$(mktemp -d)"
trap 'rm -rf "$TMP_BASE"' EXIT
TMP_OUT="$TMP_BASE/typescript"

echo "==> generating bindings into $TMP_OUT"
stellar contract bindings typescript \
  --wasm "$WASM_PATH" \
  --output-dir "$TMP_OUT" \
  --overwrite

# Normalize trailing whitespace emitted on blank rustdoc lines by stellar-cli.
sed -i 's/[[:blank:]]*$//' "$TMP_OUT/src/index.ts"

# Pin the generating WASM's hash alongside the bindings themselves, so a
# reader can tell at a glance which WASM the emitted spec came from
# without having to re-run the build. This file is diffed by `--check`
# just like the rest of the tree, so a bindings regenerated from a
# different WASM is caught by the same mechanism that catches signature
# drift.
echo "$WASM_HASH" > "$TMP_OUT/.wasm-sha256"

# #482: the published package is `@agrisettle/harvestlock-sdk`, not the CLI's
# default directory-named package. Re-apply the SDK metadata after generation
# so `--check` compares the manifest the repo actually commits.
python3 - "$TMP_OUT/package.json" <<'PYEOF'
import json, sys
path = sys.argv[1]
with open(path, encoding="utf-8") as fh:
    pkg = json.load(fh)
pkg.update({
    "name": "@agrisettle/harvestlock-sdk",
    "version": "0.1.0",
    "description": "Typed TypeScript SDK and generated bindings for the HarvestLock escrow contract",
    "license": "Apache-2.0",
    "repository": {
        "type": "git",
        "url": "https://github.com/Agrisettle/HarvestLock-Contracts.git",
        "directory": "bindings/typescript",
    },
    "publishConfig": {"access": "public", "provenance": True},
    "type": "module",
    "main": "./dist/sdk.js",
    "module": "./dist/sdk.js",
    "types": "./dist/sdk.d.ts",
    "exports": {
        ".": {"types": "./dist/sdk.d.ts", "import": "./dist/sdk.js"},
        "./bindings": {"types": "./dist/index.d.ts", "import": "./dist/index.js"},
    },
    "files": ["dist", "README.md"],
})
pkg.setdefault("scripts", {})
pkg["scripts"]["build"] = "tsc"
pkg["scripts"]["prepare"] = "npm run build"
with open(path, "w", encoding="utf-8") as fh:
    json.dump(pkg, fh, indent=2)
    fh.write("\n")
PYEOF

# Hand-written SDK modules are preserved across regeneration and included in
# the drift check's generated side so `--check` compares like with like.
for f in src/auth.ts src/errors.ts src/view.ts src/sdk.ts; do
  if [[ -f "$COMMITTED_DIR/$f" ]]; then
    mkdir -p "$(dirname "$TMP_OUT/$f")"
    cp "$COMMITTED_DIR/$f" "$TMP_OUT/$f"
  fi
done

if [[ $CHECK_MODE -eq 1 ]]; then
  echo "==> drift check: $COMMITTED_DIR vs freshly generated"
  if [[ ! -d "$COMMITTED_DIR" ]]; then
    echo "error: $COMMITTED_DIR not present — run scripts/gen-bindings.sh (no args) to produce it." >&2
    exit 1
  fi
  # Exclude per-install artifacts that aren't part of the generated
  # output (node_modules, build artifacts). These are the same paths the
  # committed-directory .gitignore excludes — kept in sync here so the
  # diff compares the generated inputs, not what was installed/built on
  # top.
  if diff -r \
      --exclude=node_modules \
      --exclude=dist \
      --exclude=receipt-registry \
      --exclude=.gitignore \
      --exclude=README.md \
      --exclude=test \
      --exclude=package-lock.json \
      "$COMMITTED_DIR" "$TMP_OUT" >/dev/null; then
    echo "OK: bindings match the current WASM (hash $WASM_HASH)."
    exit 0
  else
    echo "DRIFT: $COMMITTED_DIR does not match the freshly generated bindings." >&2
    echo "       Regenerate with: scripts/gen-bindings.sh" >&2
    echo "       Full diff follows:" >&2
    diff -r \
      --exclude=node_modules \
      --exclude=dist \
      --exclude=receipt-registry \
      --exclude=.gitignore \
      --exclude=README.md \
      --exclude=test \
      --exclude=package-lock.json \
      "$COMMITTED_DIR" "$TMP_OUT" >&2 || true
    exit 1
  fi
fi

# Generation mode: replace the committed tree, preserving the in-repo
# README.md and .gitignore that live alongside it.
echo "==> replacing $COMMITTED_DIR with the generated output"
# Preserve the in-repo README.md (which documents *this directory's
# purpose*, not the emitted package's own README) and .gitignore.
SAVED_README=""
SAVED_GITIGNORE=""
if [[ -f "$COMMITTED_DIR/README.md" ]]; then
  SAVED_README="$(mktemp)"
  cp "$COMMITTED_DIR/README.md" "$SAVED_README"
fi
if [[ -f "$COMMITTED_DIR/.gitignore" ]]; then
  SAVED_GITIGNORE="$(mktemp)"
  cp "$COMMITTED_DIR/.gitignore" "$SAVED_GITIGNORE"
fi

# Preserve the hand-written SDK modules (#482) too.
SAVED_SDK=""
if [[ -d "$COMMITTED_DIR/src" ]]; then
  SAVED_SDK="$(mktemp -d)"
  for f in auth.ts errors.ts view.ts sdk.ts; do
    if [[ -f "$COMMITTED_DIR/src/$f" ]]; then
      cp "$COMMITTED_DIR/src/$f" "$SAVED_SDK/$f"
    fi
  done
fi

# Preserve the hand-written cross-language XDR test (#268) too.
SAVED_TEST=""
if [[ -d "$COMMITTED_DIR/test" ]]; then
  SAVED_TEST="$(mktemp -d)"
  cp -R "$COMMITTED_DIR/test/." "$SAVED_TEST/"
fi
SAVED_RECEIPT_REGISTRY=""
if [[ -d "$COMMITTED_DIR/receipt-registry" ]]; then
  SAVED_RECEIPT_REGISTRY="$(mktemp -d)"
  cp -R "$COMMITTED_DIR/receipt-registry/." "$SAVED_RECEIPT_REGISTRY/"
fi
rm -rf "$COMMITTED_DIR"
mkdir -p "$COMMITTED_DIR"
# Copy the generated contents in — `cp -R "$TMP_OUT"/. "$COMMITTED_DIR/"`
# preserves hidden files (notably `.wasm-sha256`) which plain
# `cp -R "$TMP_OUT"/* ...` would skip on default shells.
cp -R "$TMP_OUT"/. "$COMMITTED_DIR/"

if [[ -n "$SAVED_README" ]]; then
  cp "$SAVED_README" "$COMMITTED_DIR/README.md"
  rm -f "$SAVED_README"
fi
if [[ -n "$SAVED_GITIGNORE" ]]; then
  cp "$SAVED_GITIGNORE" "$COMMITTED_DIR/.gitignore"
  rm -f "$SAVED_GITIGNORE"
fi

if [[ -n "$SAVED_SDK" ]]; then
  mkdir -p "$COMMITTED_DIR/src"
  cp -R "$SAVED_SDK/." "$COMMITTED_DIR/src/"
  rm -rf "$SAVED_SDK"
fi
if [[ -n "$SAVED_TEST" ]]; then
  mkdir -p "$COMMITTED_DIR/test"
  cp -R "$SAVED_TEST/." "$COMMITTED_DIR/test/"
  rm -rf "$SAVED_TEST"
fi
if [[ -n "$SAVED_RECEIPT_REGISTRY" ]]; then
  mkdir -p "$COMMITTED_DIR/receipt-registry"
  cp -R "$SAVED_RECEIPT_REGISTRY/." "$COMMITTED_DIR/receipt-registry/"
  rm -rf "$SAVED_RECEIPT_REGISTRY"
fi
echo "OK: $COMMITTED_DIR regenerated from WASM $WASM_HASH"
echo "    Review the diff, then commit (the .wasm-sha256 file pins which WASM this came from)."
