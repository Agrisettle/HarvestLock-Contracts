// The one interface the indexer's SQL goes through. Production uses `pg`;
// the tests use PGlite, a real Postgres compiled to WebAssembly, so the same
// statements run against an actual engine rather than a mock.

import { readFile } from "node:fs/promises";

export interface Db {
  query<T = Record<string, any>>(sql: string, params?: unknown[]): Promise<{ rows: T[] }>;
  /** Runs `fn` in one transaction: it commits if `fn` resolves and rolls back if it throws. */
  transaction<T>(fn: (db: Db) => Promise<T>): Promise<T>;
  close(): Promise<void>;
}

/** Postgres through a connection pool. */
export async function pgDb(connectionString: string): Promise<Db> {
  const { default: pg } = await import("pg");
  const pool = new pg.Pool({ connectionString });

  const wrap = (client: { query: (sql: string, params?: unknown[]) => Promise<{ rows: any[] }> }): Db => ({
    query: (sql, params) => client.query(sql, params as unknown[]) as never,
    transaction: () => {
      throw new Error("transactions do not nest");
    },
    close: async () => {},
  });

  return {
    query: (sql, params) => pool.query(sql, params as unknown[]) as never,
    async transaction(fn) {
      const client = await pool.connect();
      try {
        await client.query("BEGIN");
        const result = await fn(wrap(client));
        await client.query("COMMIT");
        return result;
      } catch (error) {
        await client.query("ROLLBACK");
        throw error;
      } finally {
        client.release();
      }
    },
    close: () => pool.end(),
  };
}

/** Applies schema.sql. Every statement is IF NOT EXISTS, so this can run on every start. */
export async function migrate(db: Db): Promise<void> {
  const sql = await readFile(new URL("../schema.sql", import.meta.url), "utf8");
  // Statements are split on `;` at the end of a line; the schema has no
  // semicolons inside strings or bodies.
  for (const statement of sql.split(/;\s*$/m).map((s) => s.trim()).filter(Boolean)) {
    await db.query(statement);
  }
}
