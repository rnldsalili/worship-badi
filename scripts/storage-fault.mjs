import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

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
const result = spawnSync(
  electron,
  [
    fileURLToPath(new URL("storage-fault-worker.mjs", import.meta.url)),
    file,
    action,
  ],
  {
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "1" },
    stdio: "inherit",
  }
);
process.exit(result.status ?? 1);
