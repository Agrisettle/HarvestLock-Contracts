# Local mirror of .github/workflows/test.yml (#302).
#
# Every recipe below cites the CI job it reproduces. `just ci` runs the checks
# that do not need network access; the jobs that do (audit, deny, mutation
# testing, the SDK matrix) are separate recipes and are deliberately left out
# of it.
#
# Prerequisites beyond a Rust toolchain, matching what CI installs per job:
#   build, repro          stellar-cli on PATH (the devcontainer has it), and
#                         the wasm32v1-none target (`rustup target add`)
#   coverage              cargo-llvm-cov
#   audit, deny           cargo-audit, cargo-deny
#   mutants-diff          cargo-mutants
#
# See docs/dev-setup-troubleshooting.md for the native-library gotchas around
# installing those tools from source.

set shell := ["bash", "-euo", "pipefail", "-c"]

crate := "contracts/escrow"

# Absolute line-coverage floor; mirrors COVERAGE_MIN_LINES in the CI job (#478).
coverage_min_lines := "70"
# Diff-coverage gate; mirrors COVERAGE_MIN_DIFF in the CI job (#478).
coverage_min_diff := "90"

# Run the CI checks that do not need network access.
ci: fmt test coverage model-test econ-sim-test permissionless-release-review deadline-boundary address-equality oracle-fault-injection snapshot-replay window-overflow build repro error-discriminants auth-docs member-claim-test

# CI job "cargo test" -> "Check Rust formatting".
fmt:
    cargo fmt --check --manifest-path {{ crate }}/Cargo.toml

# CI job "cargo test" -> "cargo test". Also runs every integration suite below, since they are --test targets of the same crate.
test:
    cd {{ crate }} && cargo test --locked --verbose

# CI job "code coverage" (#478). Collects the profile once, prints the summary,
# writes the per-function JSON + lcov artifacts, then enforces the absolute
# line-coverage floor. Run `just diff-coverage` for the per-PR diff gate.
coverage:
    cargo llvm-cov --workspace --all-targets --locked --no-report
    cargo llvm-cov report | tee coverage-summary.txt
    cargo llvm-cov report --json --output-path coverage.json
    cargo llvm-cov report --lcov --output-path lcov.info
    cargo llvm-cov report --fail-under-lines {{ coverage_min_lines }}

# CI job "code coverage" -> diff gate (#478). Coverage of the Rust lines this
# branch changes relative to `base` must be >= coverage_min_diff. Reuses the
# lcov.info that `just coverage` wrote, so run that first.
diff-coverage base="main":
    #!/usr/bin/env bash
    set -euo pipefail
    if [ ! -f lcov.info ]; then
        echo "lcov.info not found -- run 'just coverage' first." >&2
        exit 1
    fi
    git fetch --no-tags origin "+refs/heads/{{ base }}:refs/remotes/origin/{{ base }}"
    merge_base=$(git merge-base HEAD "origin/{{ base }}")
    diff_file=$(mktemp)
    trap 'rm -f "$diff_file"' EXIT
    git diff --no-ext-diff --unified=0 "$merge_base" HEAD -- '*.rs' > "$diff_file"
    python3 .github/scripts/diff_coverage.py \
        --lcov lcov.info --diff "$diff_file" --min {{ coverage_min_diff }}

# CI job "model unit tests" (#475). Runs the independent TypeScript escrow model
# and its unit tests via Node's built-in type-stripping; needs Node >= 22.18.
# Quoted glob so Node expands it (a bare directory is imported as a module on
# some Node versions instead of discovering .ts test files).
model-test:
    node --test "tools/model-ts/test/**/*.ts"

# CI job "econ-sim tests" (#477). Monte Carlo economic simulation unit tests;
# pure Python stdlib, no dependencies.
econ-sim-test:
    cd tools/econ-sim && python3 -m unittest -v

# CI job "#2 permissionless release review".
permissionless-release-review:
    cd {{ crate }} && cargo test --locked --test permissionless_release_review --verbose

# CI job "#111 deadline boundary tests".
deadline-boundary:
    cd {{ crate }} && cargo test --locked --test deadline_boundary --verbose

# CI job "#122 Address equality audit".
address-equality:
    cd {{ crate }} && cargo test --locked --test address_equality --verbose

# CI job "#124 Reflector oracle fault injection".
oracle-fault-injection:
    cd {{ crate }} && cargo test --locked --test oracle_fault_injection --verbose

# CI job "#125 deployment snapshot replay".
snapshot-replay:
    cd {{ crate }} && cargo test --locked --test snapshot_replay -- --nocapture

# CI job "window overflow property tests".
window-overflow:
    cd {{ crate }} && cargo test --locked --test window_overflow --verbose

# #448 ruling invariants property tests (default CI case count).
ruling-invariants:
    cd {{ crate }} && cargo test --locked --test ruling_invariants --verbose

# #448 long nightly sweep of ruling invariants via PROPTEST_CASES.
ruling-invariants-nightly cases="10000":
    cd {{ crate }} && PROPTEST_CASES={{ cases }} cargo test --locked --test ruling_invariants --verbose

# #437 long nightly sweep of the yield/principal property test via PROPTEST_CASES.
yield-principal-nightly cases="10000":
    cd {{ crate }} && PROPTEST_CASES={{ cases }} cargo test --locked --test yield_principal_model --verbose

# CI job "stellar contract build" -> "stellar contract build". The job's apt-get and `cargo install --locked stellar-cli` steps are setup, not checks: here the CLI is expected on PATH (prebuilt, as docs/dev-setup-troubleshooting.md recommends) and the wasm target is installed by the devcontainer.
build:
    stellar contract build --locked

# CI job "stellar contract build" -> "Verify WASM build reproducibility". Builds twice from a clean target directory and fails if the hashes differ.
repro:
    #!/usr/bin/env bash
    set -euo pipefail
    wasm=target/wasm32v1-none/release/harvestlock_escrow.wasm
    stellar contract build --locked
    hash1=$(sha256sum "$wasm" | awk '{print $1}')
    rm -rf target
    stellar contract build --locked
    hash2=$(sha256sum "$wasm" | awk '{print $1}')
    echo "Build 1 hash: $hash1"
    echo "Build 2 hash: $hash2"
    if [ "$hash1" != "$hash2" ]; then
        echo "WASM build is NOT reproducible -- hashes differ between runs" >&2
        exit 1
    fi
    echo "WASM build is reproducible (hash=$hash1)"

# CI job "error discriminants".
error-discriminants:
    bash .github/scripts/check_error_discriminants.sh

# CI job "auth doc comments".
auth-docs:
    bash .github/scripts/check_auth_docs.sh

# CI job "stellar contract build" -> "Check generated interface spec for drift" (#488).
# `just interface-spec --update` regenerates docs/interface-spec.json and the
# generated parts of docs/0002-interface-spec.md. Needs stellar-cli, or WASM=<path>.
interface-spec *args:
    bash .github/scripts/check_interface_spec_generated.sh {{ args }}

# The member-claim example's offline tests (#389): the Merkle tree builder and
# the cross-language leaf vector it shares with
# `contracts/escrow/src/test.rs::allocation_leaf_cross_language_vector`. Needs
# Node 20+ and one `npm install` in the example directory; no network and no
# chain, which is why it can sit next to the other offline checks.
member-claim-test:
    cd examples/ts/member-claim && npm test

# The member-claim example against a running network (#389). Not part of `ci`:
# it needs the quickstart container, a deployed Rung 2 commitment and a funded
# member key. See examples/ts/member-claim/README.md for the variables.
member-claim-e2e:
    cd examples/ts/member-claim && npm start

# CI job "mutation testing (changed lines)". Mirrors the PR-only job: mutate only the Rust lines this branch changes relative to `base`. Needs network to install cargo-mutants, hence outside `ci`.
mutants-diff base="main":
    #!/usr/bin/env bash
    set -euo pipefail
    git fetch --no-tags origin "+refs/heads/{{ base }}:refs/remotes/origin/{{ base }}"
    merge_base=$(git merge-base HEAD "origin/{{ base }}")
    diff_file=$(mktemp)
    trap 'rm -f "$diff_file"' EXIT
    git diff --no-ext-diff --unified=0 "$merge_base" HEAD -- '*.rs' > "$diff_file"
    if [ ! -s "$diff_file" ]; then
        echo "No Rust changes relative to {{ base }} -- nothing to mutate."
        exit 0
    fi
    cargo mutants \
        --manifest-path {{ crate }}/Cargo.toml \
        --in-diff "$diff_file" \
        --jobs 2 \
        --timeout 120

# CI job "Differential SDK Version Testing" (matrix 28.0.0 and 29.0.1). Mirrors the job's sed + test + revert sequence. Needs network to fetch the other SDK version, hence outside `ci`.
sdk-differential sdk="28.0.0":
    #!/usr/bin/env bash
    set -euo pipefail
    cd {{ crate }}
    trap 'git checkout -- Cargo.toml' EXIT
    sed -i 's/soroban-sdk = "[^"]*"/soroban-sdk = "{{ sdk }}"/' Cargo.toml
    sed -i 's/soroban-sdk = { version = "[^"]*"/soroban-sdk = { version = "{{ sdk }}"/' Cargo.toml
    echo "Updated Cargo.toml:"
    grep -A2 -B2 soroban-sdk Cargo.toml
    cargo test --verbose

# CI job "cargo audit". Needs the RustSec database (network).
audit:
    cargo audit

# CI job "cargo deny" -> both of its steps. Needs the crates.io index (network).
deny:
    cargo deny check advisories bans
    cargo deny check licenses
