import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

import Database from "better-sqlite3";

import { openSettings } from "./index";

const migrations = resolve("packages/db-local/migrations");
test("Electron SQLite commits settings and restores the same library after reopening", async () => {
  assert.ok(process.versions.electron, "native tests must run inside Electron");
  const directory = await mkdtemp(join(tmpdir(), "badi-db-"));
  try {
    const file = join(directory, "library.sqlite");
    const repository = await openSettings(file, migrations);
    const initial = repository.read();
    assert.equal(initial.name, "My Library");
    const saved = repository.updateLibraryName({ name: "  Grace  敬拜  " });
    assert.equal(saved.name, "Grace  敬拜");
    assert.equal(saved.libraryId, initial.libraryId);
    repository.close();
    const reopened = await openSettings(file, migrations);
    assert.deepEqual(reopened.read(), saved);
    assert.throws(() => reopened.updateLibraryName({ name: "  " }));
    assert.deepEqual(reopened.read(), saved);
    reopened.close();
    const isolated = await openSettings(
      join(directory, "other.sqlite"),
      migrations
    );
    assert.equal(isolated.read().name, "My Library");
    assert.notEqual(isolated.read().libraryId, saved.libraryId);
    isolated.close();
  } finally {
    await rm(directory, { force: true, recursive: true });
  }
});

test("a failed migration rolls back and leaves a SQLite-aware backup and original data", async () => {
  const directory = await mkdtemp(join(tmpdir(), "badi-migration-"));
  try {
    const file = join(directory, "library.sqlite");
    const db = new Database(file);
    db.pragma("journal_mode = WAL");
    db.exec(
      "CREATE TABLE legacy (value TEXT); INSERT INTO legacy VALUES ('preserve me')"
    );
    await assert.rejects(
      openSettings(file, migrations, [
        { sql: "DROP TABLE legacy; INVALID SQL;", version: 1 },
      ])
    );
    assert.equal(
      db.prepare("SELECT value FROM legacy").pluck().get(),
      "preserve me"
    );
    assert.equal(db.pragma("user_version", { simple: true }), 0);
    const entries = await readdir(directory);
    const backupName = entries.find((name) => name.endsWith(".bak"));
    assert.ok(backupName);
    const backup = new Database(join(directory, backupName), {
      readonly: true,
    });
    assert.equal(
      backup.prepare("SELECT value FROM legacy").pluck().get(),
      "preserve me"
    );
    backup.close();
    db.close();
  } finally {
    await rm(directory, { force: true, recursive: true });
  }
});

test("a newer database is refused without modifying its original bytes", async () => {
  const directory = await mkdtemp(join(tmpdir(), "badi-newer-"));
  try {
    const file = join(directory, "library.sqlite");
    const db = new Database(file);
    db.pragma("user_version = 999");
    db.close();
    const original = await readFile(file);
    await assert.rejects(openSettings(file, migrations), /newer/iu);
    assert.deepEqual(await readFile(file), original);
  } finally {
    await rm(directory, { force: true, recursive: true });
  }
});

test("failed writes do not alter committed settings", async () => {
  const directory = await mkdtemp(join(tmpdir(), "badi-write-"));
  try {
    const file = join(directory, "library.sqlite");
    const repository = await openSettings(file, migrations);
    const db = new Database(file);
    db.exec(
      "CREATE TRIGGER fail_write BEFORE UPDATE ON libraries BEGIN SELECT RAISE(ABORT, 'write unavailable'); END"
    );
    assert.throws(() => repository.updateLibraryName({ name: "Unsaved" }));
    assert.equal(repository.read().name, "My Library");
    db.exec("DROP TRIGGER fail_write");
    assert.equal(
      repository.updateLibraryName({ name: "Recovered" }).name,
      "Recovered"
    );
    db.close();
    repository.close();
  } finally {
    await rm(directory, { force: true, recursive: true });
  }
});
