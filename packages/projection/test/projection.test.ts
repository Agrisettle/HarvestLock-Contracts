import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { CONTRACT_SCHEMA_VERSION, project, type DecodedEvent, type Genesis } from "../src/index.ts";

interface Fixture {
  name: string;
  genesis: Genesis;
  events: DecodedEvent[];
  expected: unknown;
}

const dir = fileURLToPath(new URL("../fixtures/", import.meta.url));
const files = readdirSync(dir).filter((f) => f.endsWith(".json")).sort();

test("there is a fixture for every lifecycle path", () => {
  assert.ok(files.length >= 14, `only ${files.length} fixtures`);
});

for (const file of files) {
  const fixture = JSON.parse(readFileSync(dir + file, "utf8")) as Fixture;
  test(`the projection equals get_commitment_view: ${fixture.name}`, () => {
    assert.deepEqual(project(fixture.events, fixture.genesis), fixture.expected);
  });
}

test("the fixtures cover the paths the reducer folds", () => {
  const names = new Set<string>();
  for (const file of files) {
    const fixture = JSON.parse(readFileSync(dir + file, "utf8")) as Fixture;
    for (const e of fixture.events) names.add(e.name);
  }
  for (const wanted of [
    "status_changed",
    "tranche_claimed",
    "tranche_reclaimed",
    "remainder_funded",
    "delivery_confirmed",
    "buyer_reassigned",
    "fx_resolved",
    "fx_shortfall_funded",
  ]) {
    assert.ok(names.has(wanted), `no fixture exercises ${wanted}`);
  }
});

test("the projection folds a prefix of the stream into that moment's state", () => {
  const settled = JSON.parse(readFileSync(dir + "settled.json", "utf8")) as Fixture;
  const locked = JSON.parse(readFileSync(dir + "locked.json", "utf8")) as Fixture;
  assert.equal(project(settled.events.slice(0, 1), settled.genesis).status, "Locked");
  assert.deepEqual(project(settled.events.slice(0, 1), settled.genesis), locked.expected);
});

test("a schema mismatch is refused rather than mis-folded", () => {
  const draft = JSON.parse(readFileSync(dir + "draft.json", "utf8")) as Fixture;
  assert.doesNotThrow(() => project([], draft.genesis, { schemaVersion: CONTRACT_SCHEMA_VERSION }));
  assert.throws(
    () => project([], draft.genesis, { schemaVersion: CONTRACT_SCHEMA_VERSION + 1 }),
    RangeError,
  );
});

test("unknown events are ignored and a malformed known event is an error", () => {
  const genesis = { buyer: "G" };
  assert.equal(project([{ name: "future_event", topics: [], data: null }], genesis).status, "Draft");
  assert.throws(
    () => project([{ name: "delivery_confirmed", topics: [0], data: {} }], genesis),
    TypeError,
  );
});

test("the input is not mutated and each step returns a new state", () => {
  const genesis = { buyer: "G" };
  const events: DecodedEvent[] = [{ name: "remainder_funded", topics: [], data: null }];
  const frozen = structuredClone(events);
  const a = project(events, genesis);
  const b = project([], genesis);
  assert.deepEqual(events, frozen);
  assert.equal(a.funding.remainder_funded, true);
  assert.equal(b.funding.remainder_funded, false);
});
