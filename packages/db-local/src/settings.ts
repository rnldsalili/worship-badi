import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import { dirname } from "node:path";

import { parseLibraryName } from "@worship-badi/contracts";
import type { LibrarySettings, SettingsRepository } from "@worship-badi/domain";
import Database from "better-sqlite3";
import { eq } from "drizzle-orm";
import { drizzle } from "drizzle-orm/better-sqlite3";

import { migrate, readMigrations } from "./migrate";
import type { Migration } from "./migrate";
import { libraries } from "./schema";
import { createSongsRepository } from "./songs";

export interface LocalSettingsRepository extends SettingsRepository {
  close: () => void;
  songs: ReturnType<typeof createSongsRepository>;
}

export async function openSettings(
  file: string,
  directory: string,
  suppliedMigrations?: Migration[]
): Promise<LocalSettingsRepository> {
  const migrations = suppliedMigrations ?? (await readMigrations(directory));
  const existed = existsSync(file);
  await mkdir(dirname(file), { recursive: true });
  const sqlite = new Database(file);
  try {
    // Check schema and back up before changing journal mode or application data.
    await migrate(sqlite, file, migrations, existed);
    sqlite.pragma("journal_mode = WAL");
    sqlite.pragma("foreign_keys = ON");
    sqlite.pragma("busy_timeout = 3000");
    const db = drizzle(sqlite);
    if (!db.select().from(libraries).get()) {
      db.insert(libraries)
        .values({ id: randomUUID(), name: "My Library" })
        .run();
    }
    const read = (): LibrarySettings => {
      const row = db.select().from(libraries).get();
      if (!row) {
        throw new Error("The local library is missing.");
      }
      return { libraryId: row.id, name: row.name };
    };
    return {
      close: () => sqlite.close(),
      songs: createSongsRepository(sqlite, read().libraryId),
      read,
      updateLibraryName(input) {
        const name = parseLibraryName(input);
        if (name === null) {
          throw new Error("Enter a library name.");
        }
        return sqlite.transaction(() => {
          const { libraryId } = read();
          db.update(libraries)
            .set({ name })
            .where(eq(libraries.id, libraryId))
            .run();
          return read();
        })();
      },
    };
  } catch (error) {
    sqlite.close();
    throw error;
  }
}
