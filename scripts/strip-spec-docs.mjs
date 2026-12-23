#!/usr/bin/env node
// scripts/strip-spec-docs.mjs -- blank the doc strings a Soroban WASM carries.
//
// Usage: node scripts/strip-spec-docs.mjs <in.wasm> <out.wasm>
//
// Every `///` on the contract surface is embedded in the `contractspecv0`
// section. For the escrow that text alone takes the file past the network's
// 131,072-byte limit on a contract, so it cannot be uploaded as built. This
// writes a copy without the text. Every other section is copied byte for byte
// and names, types and events stay in the spec, so the contract behaves the
// same and clients can still be generated. The WASM hash does change.
//
// Needs `npm ci` in scripts/.
import { readFileSync, writeFileSync } from "node:fs";
import { contract, xdr } from "@stellar/stellar-sdk";

const [input, output] = process.argv.slice(2);
if (!input || !output) {
  console.error("usage: strip-spec-docs.mjs <in.wasm> <out.wasm>");
  process.exit(2);
}

function readLeb(buf, at) {
  let value = 0;
  for (let shift = 0; ; shift += 7) {
    const byte = buf[at++];
    value += (byte & 0x7f) * 2 ** shift;
    if (byte < 0x80) return [value, at];
  }
}

function leb(value) {
  const bytes = [];
  do {
    const rest = Math.floor(value / 128);
    bytes.push((value % 128) | (rest ? 0x80 : 0));
    value = rest;
  } while (value);
  return Buffer.from(bytes);
}

/** A copy of a JSON value with every string `doc` field blanked. */
function withoutDocs(value) {
  if (Array.isArray(value)) return value.map(withoutDocs);
  if (value === null || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, v]) => [
      key,
      key === "doc" && typeof v === "string" ? "" : withoutDocs(v),
    ]),
  );
}

function stripSpec(section) {
  const { entries } = new contract.Spec(new Uint8Array(section));
  return Buffer.concat(
    entries.map((entry) =>
      Buffer.from(
        xdr.ScSpecEntry.fromJson(withoutDocs(entry.toJson())).toXdr(),
      ),
    ),
  );
}

const wasm = readFileSync(input);
const parts = [wasm.subarray(0, 8)];
let found = false;
for (let at = 8; at < wasm.length; ) {
  const [size, body] = readLeb(wasm, at + 1);
  const end = body + size;
  let section = wasm.subarray(at, end);
  if (wasm[at] === 0) {
    const [nameLength, nameAt] = readLeb(wasm, body);
    const dataAt = nameAt + nameLength;
    if (wasm.toString("utf8", nameAt, dataAt) === "contractspecv0") {
      const content = Buffer.concat([
        wasm.subarray(body, dataAt),
        stripSpec(wasm.subarray(dataAt, end)),
      ]);
      section = Buffer.concat([Buffer.from([0]), leb(content.length), content]);
      found = true;
    }
  }
  parts.push(section);
  at = end;
}
if (!found) throw new Error(`${input} has no contractspecv0 section`);
const stripped = Buffer.concat(parts);
writeFileSync(output, stripped);
console.error(`${input}: ${wasm.length} -> ${stripped.length} bytes`);
