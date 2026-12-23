// Contract error -> human-readable glossary mapping (#482).
//
// The generated bindings carry every error discriminant and name in `Errors`.
// This module adds extraction from common SDK/RPC error shapes and links each
// name to the glossary entry.

import { Errors } from "./index.js";

export interface ContractErrorInfo {
  code: number;
  name: string;
  message: string;
  glossary: string;
}

/** The generated error table, keyed by numeric discriminant. */
export function errorTable(): Record<number, { message: string }> {
  return Errors as unknown as Record<number, { message: string }>;
}

/** Look up a discriminant by number. */
export function errorName(code: number): string | undefined {
  return errorTable()[code]?.message;
}

/** Extract a `u32` contract error code from common JS/SDK error shapes. */
export function extractErrorCode(error: unknown): number | undefined {
  if (error == null) return undefined;
  if (typeof error === "number" && Number.isInteger(error)) return error;
  if (typeof error === "object") {
    const anyErr = error as any;
    if (typeof anyErr.code === "number") return anyErr.code;
    if (typeof anyErr.error?.code === "number") return anyErr.error.code;
    if (typeof anyErr.result?.error?.code === "number") {
      return anyErr.result.error.code;
    }
  }
  const text = String((error as any)?.message ?? error);
  const match = text.match(/#(\d+)/);
  if (match) return Number(match[1]);
  return undefined;
}

/** Decode an error into its name and glossary link. Returns undefined if unknown. */
export function decodeContractError(error: unknown): ContractErrorInfo | undefined {
  const code = extractErrorCode(error);
  if (code === undefined) return undefined;
  const name = errorName(code);
  if (!name) return undefined;
  return {
    code,
    name,
    message: `${name} (#${code})`,
    glossary: `docs/glossary.md#${name.toLowerCase()}`,
  };
}
