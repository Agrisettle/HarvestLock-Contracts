// Writes the golden fixtures to contracts/escrow/tests/fixtures/allocation-merkle.
// Regenerate only when the tree encoding changes, and bump LEAF_TAG with it.

import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { SIZES, fixture, fileName } from "./fixtures.ts";

const out = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../../contracts/escrow/tests/fixtures/allocation-merkle",
);
for (const n of SIZES) {
  writeFileSync(join(out, fileName(n)), JSON.stringify(fixture(n), null, 2) + "\n");
}
console.log(`wrote ${SIZES.length} fixtures to ${out}`);
