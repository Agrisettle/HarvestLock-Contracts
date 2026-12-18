#!/usr/bin/env bash
# Prints the deployments manifest for a directory of built WASM files (#470).
#
#   scripts/release-manifest.sh <wasm-dir> <tag> <commit-sha>
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <wasm-dir> <tag> <commit-sha>" >&2
  exit 2
fi
dir=$1 tag=$2 commit=$3

shopt -s nullglob
files=("$dir"/*.wasm)
if [[ ${#files[@]} -eq 0 ]]; then
  echo "error: no .wasm files in $dir" >&2
  exit 2
fi

printf '{\n  "tag": "%s",\n  "commit": "%s",\n  "wasm": [\n' "$tag" "$commit"
separator=''
for file in "${files[@]}"; do
  hash=$(sha256sum "$file" | cut -d' ' -f1)
  printf '%s    { "file": "%s", "sha256": "%s" }' "$separator" "$(basename "$file")" "$hash"
  separator=$',\n'
done
printf '\n  ]\n}\n'
