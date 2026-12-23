// Where events come from. The ingest loop talks to this interface, so tests
// can serve a recorded stream and production reads Soroban RPC.

import { contract, rpc, type xdr } from "@stellar/stellar-sdk";

import type { RawEvent } from "./events.ts";

export interface PageRequest {
  contractId: string;
  /** Used when there is no cursor yet. */
  startLedger?: number;
  cursor?: string;
  limit: number;
}

export interface EventPage {
  events: RawEvent[];
  /** The RPC's paging token to continue from, when it gave one. */
  cursor: string | null;
  latestLedger: number;
}

export interface Health {
  latestLedger: number;
  /** The oldest ledger the RPC still retains. Events before it are gone. */
  oldestLedger: number;
}

export interface EventSource {
  page(request: PageRequest): Promise<EventPage>;
  health(): Promise<Health>;
  /** The contract's spec, from the WASM deployed at that address. */
  spec(contractId: string): Promise<contract.Spec>;
}

export function rpcSource(rpcUrl: string): EventSource {
  const server = new rpc.Server(rpcUrl, { allowHttp: rpcUrl.startsWith("http://") });
  return {
    async page(request) {
      const filters: rpc.Api.EventFilter[] = [{ type: "contract", contractIds: [request.contractId] }];
      const response = request.cursor
        ? await server.getEvents({ filters, cursor: request.cursor, limit: request.limit })
        : await server.getEvents({ filters, startLedger: request.startLedger!, limit: request.limit });
      return {
        events: response.events.map((e) => ({
          id: e.id,
          ledger: e.ledger,
          closedAt: e.ledgerClosedAt,
          txHash: e.txHash,
          topics: e.topic.map((t: xdr.ScVal) => t.toXDR("base64")),
          data: e.value.toXDR("base64"),
        })),
        cursor: response.cursor ?? null,
        latestLedger: response.latestLedger,
      };
    },
    async health() {
      const h = await server.getHealth();
      return { latestLedger: h.latestLedger, oldestLedger: h.oldestLedger };
    },
    async spec(contractId) {
      return contract.Spec.fromWasm(await server.getContractWasmByContractId(contractId));
    },
  };
}
