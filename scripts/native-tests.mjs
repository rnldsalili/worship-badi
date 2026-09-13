import { spawnSync } from "node:child_process";

import electron from "electron";

const result = spawnSync(
  electron,
  [
    "--import",
    "tsx",
    "--test",
    "packages/db-local/src/settings.test.ts",
    "packages/db-local/src/songs.test.ts",
    "packages/db-local/src/source-migration.test.ts",
  ],
  {
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "1" },
    stdio: "inherit",
  }
);
process.exit(result.status ?? 1);
