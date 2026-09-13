import assert from "node:assert/strict";
import { mkdtemp, rm, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

import Database from "better-sqlite3";

import { openSettings } from "./index";

test("songs persist ordered content, search literal Unicode lyrics, reject stale writes, and roll back failures", async () => {
  const directory = await mkdtemp(join(tmpdir(), "badi-songs-"));
  try {
    const file = join(directory, "library.sqlite");
    let repository = await openSettings(
      file,
      resolve("packages/db-local/migrations")
    );
    const song = {
      id: "song-1",
      libraryId: repository.read().libraryId,
      title: "Manual Song",
      revision: 0,
      lyricsSource: "[Verse 1]\nBeta\n--\nAlpha\n[Chorus]\nGamma 敬拜 100%",
      linesPerSlide: null,
      sections: [
        {
          id: "verse",
          name: "Verse 1",
          slides: [
            { id: "beta", text: "Beta" },
            { id: "alpha", text: "Alpha" },
          ],
        },
        {
          id: "chorus",
          name: "Chorus",
          slides: [{ id: "gamma", text: "Gamma 敬拜 100%" }],
        },
      ],
    };
    const saved = repository.songs.save({ song, expectedRevision: 0 });
    assert.equal(saved.ok, true);
    if (!saved.ok) {
      throw new Error("Song save failed");
    }
    assert.equal(saved.value.revision, 1);
    repository.close();
    repository = await openSettings(
      file,
      resolve("packages/db-local/migrations")
    );
    assert.deepEqual(repository.songs.get({ id: song.id }), saved);
    for (const query of ["manual", "GAMMA", "敬拜", "100%"]) {
      assert.equal(repository.songs.list({ query }).length, 1);
    }
    assert.equal(repository.songs.list({ query: "_" }).length, 0);
    assert.equal(
      repository.songs.save({ song, expectedRevision: 0 }).ok,
      false
    );
    assert.equal(
      repository.songs.save({
        song: { ...saved.value, title: " " },
        expectedRevision: 1,
      }).ok,
      false
    );
    assert.equal(
      repository.songs.save({
        song: { ...saved.value, libraryId: "other" },
        expectedRevision: 1,
      }).ok,
      false
    );
    const db = new Database(file);
    db.exec(
      "CREATE TRIGGER fail_song BEFORE UPDATE ON songs BEGIN SELECT RAISE(ABORT, 'write failure'); END"
    );
    assert.throws(() =>
      repository.songs.save({
        song: { ...saved.value, title: "Changed" },
        expectedRevision: 1,
      })
    );
    assert.deepEqual(repository.songs.get({ id: song.id }), saved);
    db.exec("DROP TRIGGER fail_song");
    const updated = repository.songs.save({
      song: { ...saved.value, title: "Changed" },
      expectedRevision: 1,
    });
    assert.equal(updated.ok && updated.value.revision, 2);
    db.close();
    repository.close();
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});

test("an L01 profile upgrades without changing its library name and creates a backup", async () => {
  const directory = await mkdtemp(join(tmpdir(), "badi-upgrade-"));
  try {
    const file = join(directory, "library.sqlite");
    const db = new Database(file);
    db.exec(
      "CREATE TABLE libraries (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL); INSERT INTO libraries VALUES ('original', 'Sunday Library'); PRAGMA user_version = 1;"
    );
    db.close();
    const repository = await openSettings(
      file,
      resolve("packages/db-local/migrations")
    );
    assert.deepEqual(repository.read(), {
      libraryId: "original",
      name: "Sunday Library",
    });
    assert.deepEqual(repository.songs.list({ query: "" }), []);
    const entries = await readdir(directory);
    assert.ok(entries.some((name) => name.endsWith(".bak")));
    repository.close();
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});
