-- HarvestLock indexer schema (#484).
--
-- Idempotent: every statement is IF NOT EXISTS, so `indexer migrate` is safe to
-- run on every start. `events` is the source of truth. Every other table
-- except the bookkeeping ones (`indexer_*`) is derived from it by a pure
-- function and is rebuilt wholesale for a contract, so re-ingesting or rewinding
-- can never leave the derived tables disagreeing with the log.

-- The contracts being followed: escrow commitments, and factories that deploy
-- them. An escrow found through a factory's `escrow_rolled_over` event is added
-- automatically, with `discovered_from` naming the factory.
CREATE TABLE IF NOT EXISTS indexer_contracts (
  contract_id     text PRIMARY KEY,
  kind            text NOT NULL CHECK (kind IN ('escrow', 'factory')),
  discovered_from text,
  added_at        timestamptz NOT NULL DEFAULT now()
);

-- How far each contract has been read. `cursor` is the RPC paging token after
-- the last stored event; `last_ledger` is the latest ledger known to be fully
-- read. They advance together with the events they cover, in one transaction.
CREATE TABLE IF NOT EXISTS indexer_cursors (
  contract_id text PRIMARY KEY REFERENCES indexer_contracts (contract_id),
  last_ledger bigint NOT NULL,
  cursor      text,
  updated_at  timestamptz NOT NULL DEFAULT now()
);

-- Ledgers the RPC no longer retained by the time the indexer asked for them.
-- Events there are lost to this indexer; the row says so rather than letting
-- the history look complete.
CREATE TABLE IF NOT EXISTS indexer_gaps (
  contract_id text NOT NULL REFERENCES indexer_contracts (contract_id),
  from_ledger bigint NOT NULL,
  to_ledger   bigint NOT NULL,
  detected_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (contract_id, from_ledger)
);

-- Every event, as the RPC served it and as decoded. (contract_id, event_id) is
-- the RPC's own event id, which is unique and ordered, so re-reading a page is
-- a no-op. The raw XDR is kept so decoding can be redone if a spec changes.
CREATE TABLE IF NOT EXISTS events (
  contract_id text        NOT NULL REFERENCES indexer_contracts (contract_id),
  event_id    text        NOT NULL,
  ledger      bigint      NOT NULL,
  closed_at   timestamptz NOT NULL,
  tx_hash     text        NOT NULL,
  name        text        NOT NULL,  -- docs/events.md name; '<unrecognised>' if the spec does not know it
  fields      jsonb       NOT NULL,  -- decoded topic and data fields, by name
  raw_topics  text[]      NOT NULL,  -- base64 XDR ScVals
  raw_data    text        NOT NULL,  -- base64 XDR ScVal
  PRIMARY KEY (contract_id, event_id)
);
CREATE INDEX IF NOT EXISTS events_by_ledger ON events (contract_id, ledger, event_id);
CREATE INDEX IF NOT EXISTS events_by_name ON events (name, ledger);

-- ---- derived from `events` (docs/events.md) -------------------------------

-- `status_changed`: every transition, in order.
CREATE TABLE IF NOT EXISTS status_changes (
  contract_id text        NOT NULL,
  event_id    text        NOT NULL,
  ledger      bigint      NOT NULL,
  closed_at   timestamptz NOT NULL,
  from_status text        NOT NULL,
  to_status   text        NOT NULL,
  PRIMARY KEY (contract_id, event_id)
);

-- `payout`: one row per non-zero leg, with the documented `reason` code.
CREATE TABLE IF NOT EXISTS payouts (
  contract_id text        NOT NULL,
  event_id    text        NOT NULL,
  ledger      bigint      NOT NULL,
  closed_at   timestamptz NOT NULL,
  reason      text        NOT NULL,
  recipient   text        NOT NULL,
  amount      numeric     NOT NULL,  -- i128, smallest units of the settlement token
  PRIMARY KEY (contract_id, event_id)
);
CREATE INDEX IF NOT EXISTS payouts_by_recipient ON payouts (recipient);

-- `evidence_added`: the on-chain anchors of dispute evidence.
CREATE TABLE IF NOT EXISTS evidence (
  contract_id   text        NOT NULL,
  event_id      text        NOT NULL,
  ledger        bigint      NOT NULL,
  closed_at     timestamptz NOT NULL,
  submitter     text        NOT NULL,
  evidence_hash text        NOT NULL,
  index         integer     NOT NULL,
  PRIMARY KEY (contract_id, event_id)
);

-- One row per escrow: the state its events imply. The scalar columns are what
-- people filter on; `state` is the whole projection. Only what events carry is
-- here: the parties' addresses, the terms and the deadlines are set at
-- `initialize` and never emitted (see "What events cannot tell you" in the
-- README), so they are absent rather than guessed.
CREATE TABLE IF NOT EXISTS commitments (
  contract_id          text PRIMARY KEY,
  created_ledger       bigint,
  created_at           timestamptz,
  created_tx_hash      text,
  crop                 text,
  region               text,
  season               bigint,
  agreement_hash       text,
  status               text,
  buyer_reassigned_to  text,
  advance1_claimed     boolean NOT NULL DEFAULT false,
  advance2_claimed     boolean NOT NULL DEFAULT false,
  remainder_funded     boolean NOT NULL DEFAULT false,
  delivered_quantity   bigint,
  grade_index          bigint,
  settlement_bps       bigint,
  fx_resolved          boolean NOT NULL DEFAULT false,
  disputed             boolean NOT NULL DEFAULT false,
  total_paid           numeric NOT NULL DEFAULT 0,
  event_count          integer NOT NULL DEFAULT 0,
  last_event_ledger    bigint,
  state                jsonb   NOT NULL
);
CREATE INDEX IF NOT EXISTS commitments_by_status ON commitments (status);
