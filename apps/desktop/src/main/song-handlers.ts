import {
  EmptyArgumentsSchema,
  failure,
  parseSongId,
  parseSongQuery,
  parseSongSave,
  songChannels,
} from "@worship-badi/contracts";
import type { DatabaseValue, Result } from "@worship-badi/contracts";
import { ipcMain } from "electron";
import type { IpcMainInvokeEvent } from "electron";

import type { DatabaseClient } from "./database-client";

export function registerSongHandlers(
  database: DatabaseClient,
  authorized: (event: IpcMainInvokeEvent) => boolean
): void {
  const register = <T>(
    channel: string,
    parse: (input: unknown) => T | null,
    run: (input: T) => Promise<Result<DatabaseValue>>
  ): void => {
    ipcMain.handle(channel, (event, input: unknown, ...extra: unknown[]) => {
      if (!authorized(event)) {
        return failure("UNAUTHORIZED", "This window cannot access songs.");
      }
      const parsed = parse(input);
      if (!parsed || !EmptyArgumentsSchema.safeParse(extra).success) {
        return failure(
          "VALIDATION",
          "Check the song title, section names and slide content."
        );
      }
      return run(parsed);
    });
  };
  register(songChannels.list, parseSongQuery, (input) =>
    database.request({ method: "songs.list", input })
  );
  register(songChannels.get, parseSongId, (input) =>
    database.request({ method: "songs.get", input })
  );
  register(songChannels.save, parseSongSave, (input) =>
    database.request({ method: "songs.save", input })
  );
}
