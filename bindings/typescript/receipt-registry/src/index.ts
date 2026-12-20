import { Buffer } from "buffer";
import { Address } from "@stellar/stellar-sdk";
import {
  AssembledTransaction,
  Client as ContractClient,
  ClientOptions as ContractClientOptions,
  MethodOptions,
  Result,
  Spec as ContractSpec,
} from "@stellar/stellar-sdk/contract";
import type {
  u32,
  i32,
  u64,
  i64,
  u128,
  i128,
  u256,
  i256,
  Option,
  Timepoint,
  Duration,
} from "@stellar/stellar-sdk/contract";
export * from "@stellar/stellar-sdk";
export * as contract from "@stellar/stellar-sdk/contract";
export * as rpc from "@stellar/stellar-sdk/rpc";

if (typeof window !== "undefined") {
  //@ts-ignore Buffer exists
  window.Buffer = window.Buffer || Buffer;
}





/**
 * Lot inventory and its current outstanding reservation.
 */
export interface Lot {
  depot: string;
  evidence_hash: Buffer;
  operator: string;
  /**
 * Quantity currently reserved by pledges, including terminal pledges not
 * yet reclaimed by `release_terminal`.
 */
pledged: u64;
  /**
 * Quantity not yet consumed by terminal deliveries.
 */
quantity: u64;
  season: u32;
}



/**
 * One escrow's pledge against a lot.
 */
export interface LotPledge {
  delivered: u64;
  quantity: u64;
}



export const ReceiptError = {
  1: {message:"InvalidQuantity"},
  2: {message:"LotAlreadyExists"},
  3: {message:"LotNotFound"},
  4: {message:"NotLotOperator"},
  5: {message:"SplitWouldExceedUnpledged"},
  6: {message:"CapacityNotFound"},
  7: {message:"CapacityExceeded"},
  8: {message:"BookingAlreadyExists"},
  9: {message:"BookingNotFound"},
  10: {message:"BookingDoesNotMatchLot"},
  11: {message:"PledgeAlreadyExists"},
  12: {message:"LotQuantityExceeded"},
  13: {message:"TooManyPledges"},
  14: {message:"PledgeNotFound"},
  15: {message:"DeliveryExceedsPledge"},
  16: {message:"EscrowNotReadyForDelivery"},
  17: {message:"EscrowStillLive"},
  18: {message:"EscrowTerminal"},
  19: {message:"EscrowUnreachable"},
  20: {message:"NotEscrowCooperative"},
  21: {message:"NotEscrowWarehouseOperator"},
  22: {message:"ArithmeticOverflow"}
}


/**
 * Published storage capacity and outstanding bookings.
 */
export interface DepotCapacity {
  booked: u64;
  capacity: u64;
}



/**
 * A capacity reservation for one escrow.
 */
export interface CapacityBooking {
  depot: string;
  operator: string;
  quantity: u64;
  season: u32;
}




export interface Client {
  /**
   * Construct and simulate a get_lot transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Current lot inventory, if the lot exists.
   */
  get_lot: ({lot_id}: {lot_id: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Option<Lot>>>

  /**
   * Construct and simulate a issue_lot transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Intake a lot into the registry with an opaque receipt evidence hash.
   *
   * Auth: operator.
   */
  issue_lot: ({operator, lot_id, depot, season, quantity, evidence_hash}: {operator: string, lot_id: Buffer, depot: string, season: u32, quantity: u64, evidence_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a split_lot transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Split unpledged inventory into a new lot while preserving its depot,
   * season, and evidence provenance.
   *
   * Auth: operator.
   */
  split_lot: ({operator, parent_lot, child_lot, quantity}: {operator: string, parent_lot: Buffer, child_lot: Buffer, quantity: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_pledge transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Pledge recorded for one escrow and lot.
   */
  get_pledge: ({lot_id, escrow}: {lot_id: Buffer, escrow: string}, options?: MethodOptions) => Promise<AssembledTransaction<Option<LotPledge>>>

  /**
   * Construct and simulate a pledge_lot transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Pledge lot quantity to an escrow with a matching depot/season booking.
   *
   * Auth: cooperative.
   */
  pledge_lot: ({cooperative, escrow, lot_id, quantity}: {cooperative: string, escrow: string, lot_id: Buffer, quantity: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_booking transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Booking attached to an escrow, if any.
   */
  get_booking: ({escrow}: {escrow: string}, options?: MethodOptions) => Promise<AssembledTransaction<Option<CapacityBooking>>>

  /**
   * Construct and simulate a get_capacity transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Capacity published for a depot and season.
   */
  get_capacity: ({operator, depot, season}: {operator: string, depot: string, season: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Option<DepotCapacity>>>

  /**
   * Construct and simulate a book_capacity transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Book capacity for an escrow. There can be at most one booking per
   * escrow, and its status must still be live.
   *
   * Auth: operator.
   */
  book_capacity: ({operator, escrow, depot, season, quantity}: {operator: string, escrow: string, depot: string, season: u32, quantity: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a record_delivery transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Record warehouse delivery against a live pledge.
   *
   * Auth: the operator that issued the lot.
   */
  record_delivery: ({operator, escrow, lot_id, quantity}: {operator: string, escrow: string, lot_id: Buffer, quantity: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a publish_capacity transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Publish or update one depot's capacity for a season.
   *
   * Capacity cannot be lowered below already-booked space. Auth: operator.
   */
  publish_capacity: ({operator, depot, season, capacity}: {operator: string, depot: string, season: u32, capacity: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a release_terminal transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Release all capacity and lot reservations for an escrow after a
   * terminal status. Permissionless; a failed status lookup fails closed.
   */
  release_terminal: ({escrow}: {escrow: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u32>>>

  /**
   * Construct and simulate a has_capacity_booking transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Whether this escrow has enough capacity and pledged stock for its
   * contracted quantity and season. Used by escrow `lock`.
   */
  has_capacity_booking: ({escrow, quantity, season}: {escrow: string, quantity: u64, season: u32}, options?: MethodOptions) => Promise<AssembledTransaction<boolean>>

}
export class Client extends ContractClient {
  static async deploy<T = Client>(
    /** Options for initializing a Client as well as for calling a method, with extras specific to deploying. */
    options: MethodOptions &
      Omit<ContractClientOptions, "contractId"> & {
        /** The hash of the Wasm blob, which must already be installed on-chain. */
        wasmHash: Buffer | string;
        /** Salt used to generate the contract's ID. Passed through to {@link Operation.createCustomContract}. Default: random. */
        salt?: Buffer | Uint8Array;
        /** The format used to decode `wasmHash`, if it's provided as a string. */
        format?: "hex" | "base64";
      }
  ): Promise<AssembledTransaction<T>> {
    return ContractClient.deploy(null, options)
  }
  constructor(public readonly options: ContractClientOptions) {
    super(
      new ContractSpec([ "AAAAAQAAADZMb3QgaW52ZW50b3J5IGFuZCBpdHMgY3VycmVudCBvdXRzdGFuZGluZyByZXNlcnZhdGlvbi4AAAAAAAAAAAADTG90AAAAAAYAAAAAAAAABWRlcG90AAAAAAAAEwAAAAAAAAANZXZpZGVuY2VfaGFzaAAAAAAAA+4AAAAgAAAAAAAAAAhvcGVyYXRvcgAAABMAAABrUXVhbnRpdHkgY3VycmVudGx5IHJlc2VydmVkIGJ5IHBsZWRnZXMsIGluY2x1ZGluZyB0ZXJtaW5hbCBwbGVkZ2VzIG5vdAp5ZXQgcmVjbGFpbWVkIGJ5IGByZWxlYXNlX3Rlcm1pbmFsYC4AAAAAB3BsZWRnZWQAAAAABgAAADFRdWFudGl0eSBub3QgeWV0IGNvbnN1bWVkIGJ5IHRlcm1pbmFsIGRlbGl2ZXJpZXMuAAAAAAAACHF1YW50aXR5AAAABgAAAAAAAAAGc2Vhc29uAAAAAAAE",
        "AAAABQAAAAAAAAAAAAAACExvdFNwbGl0AAAAAQAAAAlsb3Rfc3BsaXQAAAAAAAADAAAAAAAAAApwYXJlbnRfbG90AAAAAAPuAAAAIAAAAAEAAAAAAAAACWNoaWxkX2xvdAAAAAAAA+4AAAAgAAAAAQAAAAAAAAAIcXVhbnRpdHkAAAAGAAAAAAAAAAI=",
        "AAAAAQAAACJPbmUgZXNjcm93J3MgcGxlZGdlIGFnYWluc3QgYSBsb3QuAAAAAAAAAAAACUxvdFBsZWRnZQAAAAAAAAIAAAAAAAAACWRlbGl2ZXJlZAAAAAAAAAYAAAAAAAAACHF1YW50aXR5AAAABg==",
        "AAAABQAAAAAAAAAAAAAACUxvdElzc3VlZAAAAAAAAAEAAAAKbG90X2lzc3VlZAAAAAAABgAAAAAAAAAGbG90X2lkAAAAAAPuAAAAIAAAAAEAAAAAAAAACG9wZXJhdG9yAAAAEwAAAAAAAAAAAAAABWRlcG90AAAAAAAAEwAAAAAAAAAAAAAABnNlYXNvbgAAAAAABAAAAAAAAAAAAAAACHF1YW50aXR5AAAABgAAAAAAAAAAAAAADWV2aWRlbmNlX2hhc2gAAAAAAAPuAAAAIAAAAAAAAAAC",
        "AAAABQAAAAAAAAAAAAAACkxvdFBsZWRnZWQAAAAAAAEAAAALbG90X3BsZWRnZWQAAAAABAAAAAAAAAAGZXNjcm93AAAAAAATAAAAAQAAAAAAAAAGbG90X2lkAAAAAAPuAAAAIAAAAAEAAAAAAAAAC2Nvb3BlcmF0aXZlAAAAABMAAAAAAAAAAAAAAAhxdWFudGl0eQAAAAYAAAAAAAAAAg==",
        "AAAABAAAAAAAAAAAAAAADFJlY2VpcHRFcnJvcgAAABYAAAAAAAAAD0ludmFsaWRRdWFudGl0eQAAAAABAAAAAAAAABBMb3RBbHJlYWR5RXhpc3RzAAAAAgAAAAAAAAALTG90Tm90Rm91bmQAAAAAAwAAAAAAAAAOTm90TG90T3BlcmF0b3IAAAAAAAQAAAAAAAAAGVNwbGl0V291bGRFeGNlZWRVbnBsZWRnZWQAAAAAAAAFAAAAAAAAABBDYXBhY2l0eU5vdEZvdW5kAAAABgAAAAAAAAAQQ2FwYWNpdHlFeGNlZWRlZAAAAAcAAAAAAAAAFEJvb2tpbmdBbHJlYWR5RXhpc3RzAAAACAAAAAAAAAAPQm9va2luZ05vdEZvdW5kAAAAAAkAAAAAAAAAFkJvb2tpbmdEb2VzTm90TWF0Y2hMb3QAAAAAAAoAAAAAAAAAE1BsZWRnZUFscmVhZHlFeGlzdHMAAAAACwAAAAAAAAATTG90UXVhbnRpdHlFeGNlZWRlZAAAAAAMAAAAAAAAAA5Ub29NYW55UGxlZGdlcwAAAAAADQAAAAAAAAAOUGxlZGdlTm90Rm91bmQAAAAAAA4AAAAAAAAAFURlbGl2ZXJ5RXhjZWVkc1BsZWRnZQAAAAAAAA8AAAAAAAAAGUVzY3Jvd05vdFJlYWR5Rm9yRGVsaXZlcnkAAAAAAAAQAAAAAAAAAA9Fc2Nyb3dTdGlsbExpdmUAAAAAEQAAAAAAAAAORXNjcm93VGVybWluYWwAAAAAABIAAAAAAAAAEUVzY3Jvd1VucmVhY2hhYmxlAAAAAAAAEwAAAAAAAAAUTm90RXNjcm93Q29vcGVyYXRpdmUAAAAUAAAAAAAAABpOb3RFc2Nyb3dXYXJlaG91c2VPcGVyYXRvcgAAAAAAFQAAAAAAAAASQXJpdGhtZXRpY092ZXJmbG93AAAAAAAW",
        "AAAAAQAAADRQdWJsaXNoZWQgc3RvcmFnZSBjYXBhY2l0eSBhbmQgb3V0c3RhbmRpbmcgYm9va2luZ3MuAAAAAAAAAA1EZXBvdENhcGFjaXR5AAAAAAAAAgAAAAAAAAAGYm9va2VkAAAAAAAGAAAAAAAAAAhjYXBhY2l0eQAAAAY=",
        "AAAABQAAAAAAAAAAAAAADkNhcGFjaXR5Qm9va2VkAAAAAAABAAAAD2NhcGFjaXR5X2Jvb2tlZAAAAAAFAAAAAAAAAAZlc2Nyb3cAAAAAABMAAAABAAAAAAAAAAhvcGVyYXRvcgAAABMAAAAAAAAAAAAAAAVkZXBvdAAAAAAAABMAAAAAAAAAAAAAAAZzZWFzb24AAAAAAAQAAAAAAAAAAAAAAAhxdWFudGl0eQAAAAYAAAAAAAAAAg==",
        "AAAAAQAAACZBIGNhcGFjaXR5IHJlc2VydmF0aW9uIGZvciBvbmUgZXNjcm93LgAAAAAAAAAAAA9DYXBhY2l0eUJvb2tpbmcAAAAABAAAAAAAAAAFZGVwb3QAAAAAAAATAAAAAAAAAAhvcGVyYXRvcgAAABMAAAAAAAAACHF1YW50aXR5AAAABgAAAAAAAAAGc2Vhc29uAAAAAAAE",
        "AAAABQAAAAAAAAAAAAAAEUNhcGFjaXR5UHVibGlzaGVkAAAAAAAAAQAAABJjYXBhY2l0eV9wdWJsaXNoZWQAAAAAAAQAAAAAAAAACG9wZXJhdG9yAAAAEwAAAAEAAAAAAAAABWRlcG90AAAAAAAAEwAAAAEAAAAAAAAABnNlYXNvbgAAAAAABAAAAAAAAAAAAAAACGNhcGFjaXR5AAAABgAAAAAAAAAC",
        "AAAABQAAAAAAAAAAAAAAE0xvdERlbGl2ZXJ5UmVjb3JkZWQAAAAAAQAAABVsb3RfZGVsaXZlcnlfcmVjb3JkZWQAAAAAAAADAAAAAAAAAAZlc2Nyb3cAAAAAABMAAAABAAAAAAAAAAZsb3RfaWQAAAAAA+4AAAAgAAAAAQAAAAAAAAAIcXVhbnRpdHkAAAAGAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAF0VzY3Jvd1Jlc291cmNlc1JlbGVhc2VkAAAAAAEAAAAZZXNjcm93X3Jlc291cmNlc19yZWxlYXNlZAAAAAAAAAMAAAAAAAAABmVzY3JvdwAAAAAAEwAAAAEAAAAAAAAAEWNhcGFjaXR5X3JlbGVhc2VkAAAAAAAABgAAAAAAAAAAAAAADWxvdHNfcmVsZWFzZWQAAAAAAAAEAAAAAAAAAAI=",
        "AAAAAAAAAClDdXJyZW50IGxvdCBpbnZlbnRvcnksIGlmIHRoZSBsb3QgZXhpc3RzLgAAAAAAAAdnZXRfbG90AAAAAAEAAAAAAAAABmxvdF9pZAAAAAAD7gAAACAAAAABAAAD6AAAB9AAAAADTG90AA==",
        "AAAAAAAAAFVJbnRha2UgYSBsb3QgaW50byB0aGUgcmVnaXN0cnkgd2l0aCBhbiBvcGFxdWUgcmVjZWlwdCBldmlkZW5jZSBoYXNoLgoKQXV0aDogb3BlcmF0b3IuAAAAAAAACWlzc3VlX2xvdAAAAAAAAAYAAAAAAAAACG9wZXJhdG9yAAAAEwAAAAAAAAAGbG90X2lkAAAAAAPuAAAAIAAAAAAAAAAFZGVwb3QAAAAAAAATAAAAAAAAAAZzZWFzb24AAAAAAAQAAAAAAAAACHF1YW50aXR5AAAABgAAAAAAAAANZXZpZGVuY2VfaGFzaAAAAAAAA+4AAAAgAAAAAQAAA+kAAAACAAAH0AAAAAxSZWNlaXB0RXJyb3I=",
        "AAAAAAAAAHZTcGxpdCB1bnBsZWRnZWQgaW52ZW50b3J5IGludG8gYSBuZXcgbG90IHdoaWxlIHByZXNlcnZpbmcgaXRzIGRlcG90LApzZWFzb24sIGFuZCBldmlkZW5jZSBwcm92ZW5hbmNlLgoKQXV0aDogb3BlcmF0b3IuAAAAAAAJc3BsaXRfbG90AAAAAAAABAAAAAAAAAAIb3BlcmF0b3IAAAATAAAAAAAAAApwYXJlbnRfbG90AAAAAAPuAAAAIAAAAAAAAAAJY2hpbGRfbG90AAAAAAAD7gAAACAAAAAAAAAACHF1YW50aXR5AAAABgAAAAEAAAPpAAAAAgAAB9AAAAAMUmVjZWlwdEVycm9y",
        "AAAAAAAAACdQbGVkZ2UgcmVjb3JkZWQgZm9yIG9uZSBlc2Nyb3cgYW5kIGxvdC4AAAAACmdldF9wbGVkZ2UAAAAAAAIAAAAAAAAABmxvdF9pZAAAAAAD7gAAACAAAAAAAAAABmVzY3JvdwAAAAAAEwAAAAEAAAPoAAAH0AAAAAlMb3RQbGVkZ2UAAAA=",
        "AAAAAAAAAFpQbGVkZ2UgbG90IHF1YW50aXR5IHRvIGFuIGVzY3JvdyB3aXRoIGEgbWF0Y2hpbmcgZGVwb3Qvc2Vhc29uIGJvb2tpbmcuCgpBdXRoOiBjb29wZXJhdGl2ZS4AAAAAAApwbGVkZ2VfbG90AAAAAAAEAAAAAAAAAAtjb29wZXJhdGl2ZQAAAAATAAAAAAAAAAZlc2Nyb3cAAAAAABMAAAAAAAAABmxvdF9pZAAAAAAD7gAAACAAAAAAAAAACHF1YW50aXR5AAAABgAAAAEAAAPpAAAAAgAAB9AAAAAMUmVjZWlwdEVycm9y",
        "AAAAAAAAACZCb29raW5nIGF0dGFjaGVkIHRvIGFuIGVzY3JvdywgaWYgYW55LgAAAAAAC2dldF9ib29raW5nAAAAAAEAAAAAAAAABmVzY3JvdwAAAAAAEwAAAAEAAAPoAAAH0AAAAA9DYXBhY2l0eUJvb2tpbmcA",
        "AAAAAAAAACpDYXBhY2l0eSBwdWJsaXNoZWQgZm9yIGEgZGVwb3QgYW5kIHNlYXNvbi4AAAAAAAxnZXRfY2FwYWNpdHkAAAADAAAAAAAAAAhvcGVyYXRvcgAAABMAAAAAAAAABWRlcG90AAAAAAAAEwAAAAAAAAAGc2Vhc29uAAAAAAAEAAAAAQAAA+gAAAfQAAAADURlcG90Q2FwYWNpdHkAAAA=",
        "AAAAAAAAAH1Cb29rIGNhcGFjaXR5IGZvciBhbiBlc2Nyb3cuIFRoZXJlIGNhbiBiZSBhdCBtb3N0IG9uZSBib29raW5nIHBlcgplc2Nyb3csIGFuZCBpdHMgc3RhdHVzIG11c3Qgc3RpbGwgYmUgbGl2ZS4KCkF1dGg6IG9wZXJhdG9yLgAAAAAAAA1ib29rX2NhcGFjaXR5AAAAAAAABQAAAAAAAAAIb3BlcmF0b3IAAAATAAAAAAAAAAZlc2Nyb3cAAAAAABMAAAAAAAAABWRlcG90AAAAAAAAEwAAAAAAAAAGc2Vhc29uAAAAAAAEAAAAAAAAAAhxdWFudGl0eQAAAAYAAAABAAAD6QAAAAIAAAfQAAAADFJlY2VpcHRFcnJvcg==",
        "AAAAAAAAAFlSZWNvcmQgd2FyZWhvdXNlIGRlbGl2ZXJ5IGFnYWluc3QgYSBsaXZlIHBsZWRnZS4KCkF1dGg6IHRoZSBvcGVyYXRvciB0aGF0IGlzc3VlZCB0aGUgbG90LgAAAAAAAA9yZWNvcmRfZGVsaXZlcnkAAAAABAAAAAAAAAAIb3BlcmF0b3IAAAATAAAAAAAAAAZlc2Nyb3cAAAAAABMAAAAAAAAABmxvdF9pZAAAAAAD7gAAACAAAAAAAAAACHF1YW50aXR5AAAABgAAAAEAAAPpAAAAAgAAB9AAAAAMUmVjZWlwdEVycm9y",
        "AAAAAAAAAHxQdWJsaXNoIG9yIHVwZGF0ZSBvbmUgZGVwb3QncyBjYXBhY2l0eSBmb3IgYSBzZWFzb24uCgpDYXBhY2l0eSBjYW5ub3QgYmUgbG93ZXJlZCBiZWxvdyBhbHJlYWR5LWJvb2tlZCBzcGFjZS4gQXV0aDogb3BlcmF0b3IuAAAAEHB1Ymxpc2hfY2FwYWNpdHkAAAAEAAAAAAAAAAhvcGVyYXRvcgAAABMAAAAAAAAABWRlcG90AAAAAAAAEwAAAAAAAAAGc2Vhc29uAAAAAAAEAAAAAAAAAAhjYXBhY2l0eQAAAAYAAAABAAAD6QAAAAIAAAfQAAAADFJlY2VpcHRFcnJvcg==",
        "AAAAAAAAAIVSZWxlYXNlIGFsbCBjYXBhY2l0eSBhbmQgbG90IHJlc2VydmF0aW9ucyBmb3IgYW4gZXNjcm93IGFmdGVyIGEKdGVybWluYWwgc3RhdHVzLiBQZXJtaXNzaW9ubGVzczsgYSBmYWlsZWQgc3RhdHVzIGxvb2t1cCBmYWlscyBjbG9zZWQuAAAAAAAAEHJlbGVhc2VfdGVybWluYWwAAAABAAAAAAAAAAZlc2Nyb3cAAAAAABMAAAABAAAD6QAAAAQAAAfQAAAADFJlY2VpcHRFcnJvcg==",
        "AAAAAAAAAHhXaGV0aGVyIHRoaXMgZXNjcm93IGhhcyBlbm91Z2ggY2FwYWNpdHkgYW5kIHBsZWRnZWQgc3RvY2sgZm9yIGl0cwpjb250cmFjdGVkIHF1YW50aXR5IGFuZCBzZWFzb24uIFVzZWQgYnkgZXNjcm93IGBsb2NrYC4AAAAUaGFzX2NhcGFjaXR5X2Jvb2tpbmcAAAADAAAAAAAAAAZlc2Nyb3cAAAAAABMAAAAAAAAACHF1YW50aXR5AAAABgAAAAAAAAAGc2Vhc29uAAAAAAAEAAAAAQAAAAE=" ]),
      options
    )
  }
  public readonly fromJSON = {
    get_lot: this.txFromJSON<Option<Lot>>,
        issue_lot: this.txFromJSON<Result<void>>,
        split_lot: this.txFromJSON<Result<void>>,
        get_pledge: this.txFromJSON<Option<LotPledge>>,
        pledge_lot: this.txFromJSON<Result<void>>,
        get_booking: this.txFromJSON<Option<CapacityBooking>>,
        get_capacity: this.txFromJSON<Option<DepotCapacity>>,
        book_capacity: this.txFromJSON<Result<void>>,
        record_delivery: this.txFromJSON<Result<void>>,
        publish_capacity: this.txFromJSON<Result<void>>,
        release_terminal: this.txFromJSON<Result<u32>>,
        has_capacity_booking: this.txFromJSON<boolean>
  }
}