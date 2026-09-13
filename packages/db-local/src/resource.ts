import { Effect } from "effect";

import { openSettings } from "./settings";

export const settingsResource = (file: string, migrations: string) =>
  Effect.acquireRelease(
    Effect.tryPromise({
      try: () => openSettings(file, migrations),
      catch: (error) => error,
    }),
    (repository) => Effect.sync(() => repository.close())
  );
