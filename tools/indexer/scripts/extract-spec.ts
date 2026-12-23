// Regenerates fixtures/escrow-events.spec.json from a built escrow WASM:
//
//   stellar contract build                                   # repo root
//   npx tsx scripts/extract-spec.ts ../../target/wasm32v1-none/release/harvestlock_escrow.wasm
//
// The fixture holds only what decoding events needs (the event declarations
// and the types they mention), as base64 SEP-48 entries, so the tests decode
// with the real contract spec without committing a 240 KB WASM.

import { readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";

import { contract } from "@stellar/stellar-sdk";

const path = process.argv[2];
if (!path) {
  console.error("usage: extract-spec.ts path/to/harvestlock_escrow.wasm");
  process.exit(2);
}
const wasm = readFileSync(path);
const spec = contract.Spec.fromWasm(wasm);

const KEEP = new Set(["scSpecEntryEventV0", "scSpecEntryUdtStructV0", "scSpecEntryUdtEnumV0", "scSpecEntryUdtUnionV0"]);
const entries = spec.entries.filter((e) => KEEP.has(e.type)).map((e) => e.toXDR("base64"));
const events = spec.entries.filter((e) => e.type === "scSpecEntryEventV0").length;

const out = new URL("../fixtures/escrow-events.spec.json", import.meta.url);
writeFileSync(
  out,
  `${JSON.stringify({ source_wasm_sha256: createHash("sha256").update(wasm).digest("hex"), events, entries }, null, 1)}\n`,
);
console.log(`wrote ${entries.length} spec entries (${events} events) to ${out.pathname}`);
