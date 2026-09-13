import assert from "node:assert/strict";
import { mkdtemp, rm, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

import { compileLyrics } from "@worship-badi/domain";
import Database from "better-sqlite3";

import { openSettings } from "./index";

test("schema 2 songs migrate with source, all IDs, raw lyric text and revisions intact", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-source-"));
  try {
    const file = join(profile, "library.sqlite");
    const db = new Database(file);
    db.exec(
      await readFile(
        resolve("packages/db-local/migrations/001-library.sql"),
        "utf-8"
      )
    );
    db.exec(
      await readFile(
        resolve("packages/db-local/migrations/002-songs.sql"),
        "utf-8"
      )
    );
    db.exec(
      "INSERT INTO libraries VALUES ('lib', 'Old library'); PRAGMA user_version = 2"
    );
    const sections = [
      {
        id: "section",
        name: "Verse",
        slides: [
          { id: "s1", text: "--\n[Chorus]\n\\path\r\n" },
          { id: "s2", text: "" },
        ],
      },
    ];
    db.prepare("INSERT INTO songs VALUES (?, ?, ?, ?, ?, ?)").run(
      "old",
      "lib",
      "Legacy",
      7,
      JSON.stringify(sections),
      "legacy"
    );
    db.close();
    const repository = await openSettings(
      file,
      resolve("packages/db-local/migrations")
    );
    const saved = repository.songs.get({ id: "old" });
    assert.ok(saved.ok);
    assert.equal(saved.value.linesPerSlide, null);
    assert.equal(saved.value.revision, 7);
    assert.deepEqual(saved.value.sections, sections);
    assert.deepEqual(
      compileLyrics(saved.value.lyricsSource, null, sections),
      sections
    );
    repository.close();
  } finally {
    await rm(profile, { recursive: true, force: true });
  }
});

test("an invalid legacy payload rolls back migration 3 and preserves the version-2 data", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-source-rollback-"));
  try {
    const file = join(profile, "library.sqlite");
    const db = new Database(file);
    db.exec(
      await readFile(
        resolve("packages/db-local/migrations/001-library.sql"),
        "utf-8"
      )
    );
    db.exec(
      await readFile(
        resolve("packages/db-local/migrations/002-songs.sql"),
        "utf-8"
      )
    );
    db.exec(
      "INSERT INTO libraries VALUES ('lib', 'Old library'); PRAGMA user_version = 2"
    );
    db.prepare("INSERT INTO songs VALUES (?, ?, ?, ?, ?, ?)").run(
      "old",
      "lib",
      "Legacy",
      7,
      "[]",
      "legacy"
    );
    await assert.rejects(
      openSettings(file, resolve("packages/db-local/migrations"))
    );
    assert.equal(db.pragma("user_version", { simple: true }), 2);
    assert.equal(db.prepare("SELECT sections FROM songs").pluck().get(), "[]");
    assert.throws(() => db.prepare("SELECT lyrics_source FROM songs").get());
    db.close();
  } finally {
    await rm(profile, { recursive: true, force: true });
  }
});
