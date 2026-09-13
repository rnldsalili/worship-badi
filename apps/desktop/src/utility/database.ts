import { failure } from "@worship-badi/contracts";
import type { DatabaseReply, DatabaseRequest } from "@worship-badi/contracts";
import { openSettings } from "@worship-badi/db-local";
import type { LocalSettingsRepository } from "@worship-badi/db-local";

const [file, migrations] = process.argv.slice(2);
if (!file || !migrations || !process.parentPort) {
  throw new Error(
    "The database service requires a profile and migration directory."
  );
}
const port = process.parentPort;
let repository: LocalSettingsRepository | undefined;
let queue = Promise.resolve();

port.on("message", ({ data }: { data: DatabaseRequest }) => {
  queue = queue.then(async () => {
    let result: DatabaseReply["result"];
    try {
      repository ??= await openSettings(file, migrations);
      switch (data.method) {
        case "read": {
          result = { ok: true, value: repository.read() };
          break;
        }
        case "update": {
          result = {
            ok: true,
            value: repository.updateLibraryName(data.input),
          };
          break;
        }
        case "songs.list": {
          result = { ok: true, value: repository.songs.list(data.input) };
          break;
        }
        case "songs.get": {
          result = repository.songs.get(data.input);
          break;
        }
        case "songs.save": {
          result = repository.songs.save(data.input);
          break;
        }
        default: {
          result = failure("VALIDATION", "Unknown database command.");
          break;
        }
      }
    } catch (error) {
      console.error("Database operation failed:", error);
      const newer =
        error instanceof Error && error.message.includes("newer version");
      result = failure(
        "STORAGE",
        newer
          ? "This library needs a newer version of Worship Badi. Your data has not been changed."
          : "Your library could not be saved or opened. Check available disk space and folder access, then retry."
      );
    }
    port.postMessage({ id: data.id, result } satisfies DatabaseReply);
  });
});
process.on("exit", () => repository?.close());
