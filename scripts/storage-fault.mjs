import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";

import electron from "electron";

const [profile, action] = process.argv.slice(2);
if (!profile || !["fail", "recover"].includes(action)) {
  throw new Error(
    "Usage: bun run scripts/storage-fault.mjs <disposable-profile> <fail|recover>"
  );
}
const file = join(resolve(profile), "library.sqlite");
if (!existsSync(file)) {
  throw new Error(
    "Open the app with this disposable profile before injecting a storage failure."
  );
}
const sql =
  action === "fail"
    ? "CREATE TRIGGER IF NOT EXISTS test_fail_write BEFORE UPDATE ON libraries BEGIN SELECT RAISE(ABORT, 'test write failure'); END"
    : "DROP TRIGGER IF EXISTS test_fail_write";
const result = spawnSync(
  electron,
  [
    "-e",
    "const Database = require('better-sqlite3'); const db = new Database(process.argv[1]); db.exec(process.argv[2]); db.close();",
    file,
    sql,
  ],
  {
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "1" },
    stdio: "inherit",
  }
);
process.exit(result.status ?? 1);
