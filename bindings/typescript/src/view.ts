// Versioned read-model decoding (#482).
//
// `get_commitment_view` returns an explicit `schema_version`. Readers must
// reject a version they do not understand rather than guessing field meanings.

import type { CommitmentView } from "./index.js";

/** Contract view schema versions this SDK knows how to read. */
export const SUPPORTED_VIEW_SCHEMAS: readonly number[] = [3];

export function viewSchemaVersion(view: { schema_version: unknown }): number {
  return Number(view.schema_version);
}

export function isSupportedViewSchema(
  version: number,
  supported: readonly number[] = SUPPORTED_VIEW_SCHEMAS,
): boolean {
  return supported.includes(version);
}

/** Validate and return the view; throws on a schema this SDK cannot read. */
export function decodeCommitmentView(
  view: CommitmentView,
  supported: readonly number[] = SUPPORTED_VIEW_SCHEMAS,
): CommitmentView {
  const version = viewSchemaVersion(view);
  if (!isSupportedViewSchema(version, supported)) {
    throw new Error(
      `Unsupported commitment view schema_version ${version}; supported: ${supported.join(", ")}`,
    );
  }
  return view;
}
