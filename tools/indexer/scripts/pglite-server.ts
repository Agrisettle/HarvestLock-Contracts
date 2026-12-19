// A throwaway Postgres for trying the indexer without installing one:
//
//   npx tsx scripts/pglite-server.ts            # prints a DATABASE_URL, keeps running
//   DATABASE_URL=postgres://... npx tsx src/cli.ts status
//
// It is PGlite (Postgres compiled to WebAssembly) serving the Postgres wire
// protocol. It holds everything in memory and is for development and tests
// only; run real Postgres for anything that has to survive a restart.

import { PGlite } from "@electric-sql/pglite";
import { PGLiteSocketServer } from "@electric-sql/pglite-socket";

const port = Number(process.argv[2] ?? 5433);
const db = await PGlite.create();
const server = new PGLiteSocketServer({ db, port, host: "127.0.0.1" });
await server.start();
console.log(`DATABASE_URL=postgres://postgres:postgres@127.0.0.1:${port}/postgres`);
console.log("in-memory, development only; Ctrl-C to stop");
