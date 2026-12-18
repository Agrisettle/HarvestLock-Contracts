// Decoding a contract event with the spec embedded in the deployed WASM
// (SEP-48), exactly as tools/event-timeline does: there are no hand-written
// decoders, so an event added to the contract is stored under its own name
// as soon as the new WASM is deployed.

import { scValToNative, xdr, type contract } from "@stellar/stellar-sdk";

/** An event as the RPC served it, with every ScVal as base64 XDR. */
export interface RawEvent {
  /** The RPC's event id: unique, and ordered by ledger, transaction and position. */
  id: string;
  ledger: number;
  closedAt: string;
  txHash: string;
  topics: string[];
  data: string;
}

export interface DecodedEvent {
  eventId: string;
  ledger: number;
  closedAt: string;
  txHash: string;
  /** The event's name from docs/events.md, or `<unrecognised>`. */
  name: string;
  /** Topic and data fields by name, as JSON. */
  fields: Record<string, unknown>;
  rawTopics: string[];
  rawData: string;
}

/**
 * JSON-safe form of what the SDK decodes: bigints (i128 amounts do not fit a
 * JS number) become decimal strings, bytes become hex, maps become objects,
 * and a Rust enum becomes its variant name (`{ tag }` for a unit variant).
 */
export function toPlain(value: unknown): unknown {
  if (typeof value === "bigint") return value.toString();
  if (value instanceof Uint8Array) return Buffer.from(value).toString("hex");
  if (value instanceof Map) {
    return Object.fromEntries([...value.entries()].map(([k, v]) => [String(toPlain(k)), toPlain(v)]));
  }
  if (Array.isArray(value)) return value.map(toPlain);
  if (value && typeof value === "object") {
    const record = value as Record<string, unknown>;
    if (typeof record.tag === "string" && Object.keys(record).every((k) => k === "tag" || k === "values")) {
      const values = record.values;
      return values === undefined || (Array.isArray(values) && values.length === 0)
        ? record.tag
        : { [record.tag]: toPlain(values) };
    }
    return Object.fromEntries(Object.entries(record).map(([k, v]) => [k, toPlain(v)]));
  }
  return value;
}

/**
 * The event's name as docs/events.md gives it. The spec's own name for an
 * event is its Rust type (`CommitmentCreated`); the documented name, and what
 * every filter and consumer uses, is topic 0: a Symbol (`commitment_created`).
 */
export function documentedName(firstTopicBase64: string | undefined, fallback: string): string {
  if (!firstTopicBase64) return fallback;
  try {
    const topic = xdr.ScVal.fromXDR(firstTopicBase64, "base64");
    return topic.type === "scvSymbol" ? String(scValToNative(topic)) : fallback;
  } catch {
    return fallback;
  }
}

export function decodeEvent(spec: contract.Spec, raw: RawEvent): DecodedEvent {
  let name = "<unrecognised>";
  let fields: Record<string, unknown> = {};
  try {
    const parsed = spec.parseEvent(raw.topics, raw.data);
    if (parsed) {
      name = documentedName(raw.topics[0], parsed.name);
      fields = toPlain(parsed.data) as Record<string, unknown>;
    }
  } catch {
    // Kept as <unrecognised>, with the raw XDR, so it can be decoded later.
  }
  return {
    eventId: raw.id,
    ledger: raw.ledger,
    closedAt: raw.closedAt,
    txHash: raw.txHash,
    name,
    fields,
    rawTopics: raw.topics,
    rawData: raw.data,
  };
}
