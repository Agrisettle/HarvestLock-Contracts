// Turning decoded Soroban values into JSON-safe data and readable text.

/**
 * Normalises what the SDK's `scValToNative` returns into plain JSON:
 * bigints become decimal strings (i128 amounts do not fit a JS number),
 * bytes become hex, maps become objects, and a unit enum variant becomes its
 * name.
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
    // The SDK decodes a Rust enum as { tag } for a unit variant and
    // { tag, values } for one that carries data.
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

export function stringify(value: unknown): string {
  return JSON.stringify(toPlain(value), null, 2);
}

/** The variant name of a decoded enum, whichever shape it arrived in. */
export function variantName(value: unknown): string {
  const plain = toPlain(value);
  if (typeof plain === "string") return plain;
  if (Array.isArray(plain) && typeof plain[0] === "string") return plain[0];
  if (plain && typeof plain === "object") return Object.keys(plain)[0] ?? "?";
  return String(plain);
}

function isoOf(seconds: unknown): string | undefined {
  const n = Number(seconds);
  if (!Number.isFinite(n) || n <= 0) return undefined;
  return new Date(n * 1000).toISOString();
}

// ---------------------------------------------------------------------------
// actions
// ---------------------------------------------------------------------------

export interface ActionRow {
  function: string;
  auth: string;
  deadline: { kind: "none" | "inclusive" | "exclusive"; at?: string; iso?: string };
}

/** Normalises one `Action` from `available_actions`. */
export function actionRow(raw: unknown): ActionRow {
  const action = toPlain(raw) as { function: string; auth: unknown; deadline: unknown };
  const deadline = action.deadline;
  let row: ActionRow["deadline"] = { kind: "none" };
  if (deadline && typeof deadline === "object") {
    const [kind, at] = Object.entries(deadline as Record<string, unknown>)[0] ?? [];
    const time = Array.isArray(at) ? at[0] : at;
    if (kind === "Inclusive" || kind === "Exclusive") {
      row = {
        kind: kind.toLowerCase() as "inclusive" | "exclusive",
        at: String(time),
        iso: isoOf(time),
      };
    }
  }
  return { function: String(action.function), auth: variantName(action.auth), deadline: row };
}

export function renderActions(rows: ActionRow[]): string {
  if (rows.length === 0) return "No action is available in the commitment's current state.\n";
  const width = Math.max(...rows.map((r) => r.function.length), "ACTION".length);
  const authWidth = Math.max(...rows.map((r) => r.auth.length), "AUTH".length);
  const lines = [`${"ACTION".padEnd(width)}  ${"AUTH".padEnd(authWidth)}  DEADLINE`];
  for (const row of rows) {
    const when = row.deadline.iso ?? row.deadline.at ?? "";
    const deadline =
      row.deadline.kind === "none"
        ? "-"
        : row.deadline.kind === "inclusive"
          ? `until ${when} (inclusive)`
          : `after ${when} (exclusive)`;
    lines.push(`${row.function.padEnd(width)}  ${row.auth.padEnd(authWidth)}  ${deadline}`);
  }
  return `${lines.join("\n")}\n`;
}

// ---------------------------------------------------------------------------
// inspect
// ---------------------------------------------------------------------------

const TIME_FIELDS = /(^|_)(at|deadline)$/;

/** Renders nested data as indented `key: value` lines. */
export function renderTree(value: unknown, indent = 0): string {
  const pad = "  ".repeat(indent);
  const plain = toPlain(value);
  if (plain === null || typeof plain !== "object") return `${pad}${String(plain)}\n`;
  if (Array.isArray(plain)) {
    if (plain.length === 0) return `${pad}(none)\n`;
    return plain
      .map((item, i) =>
        item !== null && typeof item === "object"
          ? `${pad}- [${i}]\n${renderTree(item, indent + 1)}`
          : `${pad}- ${String(item)}\n`,
      )
      .join("");
  }
  let out = "";
  for (const [key, item] of Object.entries(plain as Record<string, unknown>)) {
    if (item !== null && typeof item === "object") {
      const empty = Array.isArray(item) ? item.length === 0 : Object.keys(item).length === 0;
      out += empty ? `${pad}${key}: (none)\n` : `${pad}${key}:\n${renderTree(item, indent + 1)}`;
    } else {
      const iso = TIME_FIELDS.test(key) ? isoOf(item) : undefined;
      out += `${pad}${key}: ${String(item)}${iso ? `  (${iso})` : ""}\n`;
    }
  }
  return out;
}

export function renderView(contractId: string, networkName: string, view: unknown): string {
  const plain = toPlain(view) as Record<string, unknown>;
  const header = [`contract  ${contractId}`, `network   ${networkName}`, `status    ${variantName(plain.status)}`];
  return `${header.join("\n")}\n\n${renderTree(plain)}`;
}

// ---------------------------------------------------------------------------
// timeline
// ---------------------------------------------------------------------------

export function renderTimeline(
  contractId: string,
  entries: Array<{ ledger: number; closedAt: string; txHash: string; event: string; data: unknown }>,
  startLedger: number,
  latestLedger: number,
): string {
  if (entries.length === 0) {
    return `no events for ${contractId} in ledgers ${startLedger}..${latestLedger}\n`;
  }
  const first = entries[0].ledger;
  const last = entries[entries.length - 1].ledger;
  const lines = [`${entries.length} event(s) for ${contractId} (ledgers ${first}..${last})`, ""];
  for (const e of entries) {
    const data = JSON.stringify(toPlain(e.data)).replace(/^\{|\}$/g, "").replace(/"([a-z_]+)":/g, "$1: ");
    lines.push(`ledger ${e.ledger}  ${e.closedAt}  ${e.txHash.slice(0, 8)}  ${e.event}  ${data}`);
  }
  return `${lines.join("\n")}\n`;
}
