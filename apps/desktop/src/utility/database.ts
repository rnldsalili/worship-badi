import {
  DatabaseShutdownSchema,
  DatabaseReplySchema,
  DatabaseRequestSchema,
  failure,
} from "@worship-badi/contracts";
import type { DatabaseReply, DatabaseRequest } from "@worship-badi/contracts";
import { settingsResource } from "@worship-badi/db-local";
import type { LocalSettingsRepository } from "@worship-badi/db-local";
import { Cause, Effect, Scope, Semaphore } from "effect";

import { WorkflowRuntime } from "../shared/workflows";

const [file, migrations] = process.argv.slice(2);
if (!file || !migrations || !process.parentPort) {
  throw new Error("Database profile and migrations are required.");
}
const port = process.parentPort;
const runtime = new WorkflowRuntime();
const serial = Semaphore.makeUnsafe(1);
let repository: LocalSettingsRepository | undefined;

function execute(
  data: DatabaseRequest,
  db: LocalSettingsRepository
): DatabaseReply["result"] {
  switch (data.method) {
    case "read": {
      return { ok: true, value: db.read() };
    }
    case "update": {
      return { ok: true, value: db.updateLibraryName(data.input) };
    }
    case "songs.list": {
      return { ok: true, value: db.songs.list(data.input) };
    }
    case "songs.get": {
      return db.songs.get(data.input);
    }
    case "songs.save": {
      return db.songs.save(data.input);
    }
    default: {
      return failure("VALIDATION", "Unknown database command.");
    }
  }
}
let closing = false;
const shutdown = () => {
  if (closing) {
    return;
  }
  closing = true;
  void runtime.dispose().finally(() => process.exit(0));
};
process.on("SIGTERM", shutdown);
process.on("disconnect", shutdown);

port.on("message", ({ data }: { data: unknown }) => {
  if (DatabaseShutdownSchema.safeParse(data).success) {
    shutdown();
    return;
  }
  if (closing) {
    return;
  }
  const parsed = DatabaseRequestSchema.safeParse(data);
  if (!parsed.success) {
    return;
  }
  const task = Effect.gen(function* task() {
    const db =
      repository ??
      (yield* settingsResource(file, migrations).pipe(
        Scope.provide(runtime.managed.scope)
      ));
    repository = db;
    return yield* Effect.try({
      try: () => execute(parsed.data, db),
      catch: (error) => error,
    });
  }).pipe(
    Effect.catchCause((cause) => {
      console.error("Database operation failed:", cause);
      return Effect.succeed(
        failure(
          "STORAGE",
          Cause.pretty(cause).includes("newer version")
            ? "This library needs a newer version of Worship Badi. Your data has not been changed."
            : "Your library could not be saved or opened. Check disk space and folder access, then retry."
        )
      );
    }),
    Effect.map((result) =>
      DatabaseReplySchema.parse({ id: parsed.data.id, result })
    ),
    Effect.tap((reply) => Effect.sync(() => port.postMessage(reply)))
  );
  runtime.fork(Semaphore.withPermits(serial, 1, task));
});
