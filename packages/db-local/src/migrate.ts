import { randomUUID } from "node:crypto";
import { readFile, readdir } from "node:fs/promises";
import { join } from "node:path";

import type Database from "better-sqlite3";

import { migrateLyricsSource } from "./source-migration";

export interface Migration {
  version: number;
  sql: string;
}

export async function readMigrations(directory: string): Promise<Migration[]> {
  const entries = await readdir(directory);
  const files = entries
    .filter((file) => /^\d{3}-.+\.sql$/u.test(file))
    .toSorted();
  const migrations = await Promise.all(
    files.map(async (file) => ({
      sql: await readFile(join(directory, file), "utf-8"),
      version: Number(file.slice(0, 3)),
    }))
  );
  if (
    migrations.length === 0 ||
    migrations.some((item, index) => item.version !== index + 1)
  ) {
    throw new Error(
      "The application migration files are missing or out of order."
    );
  }
  return migrations;
}

export async function migrate(
  db: Database.Database,
  file: string,
  migrations: Migration[],
  existed: boolean
): Promise<void> {
  const version = db.pragma("user_version", { simple: true }) as number;
  if (version > migrations.length) {
    throw new Error(
      "This library was created by a newer version of Worship Badi. Open it with that version."
    );
  }
  const pending = migrations.filter((migration) => migration.version > version);
  if (pending.length === 0) {
    return;
  }
  if (existed) {
    await db.backup(`${file}.${Date.now()}-${randomUUID()}.bak`);
  }
  db.transaction(() => {
    for (const migration of pending) {
      db.exec(migration.sql);
      if (migration.version === 3) {
        migrateLyricsSource(db);
      }
      db.pragma(`user_version = ${migration.version}`);
    }
  })();
}
