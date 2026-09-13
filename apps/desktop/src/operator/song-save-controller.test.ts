import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate as tick } from "node:timers/promises";

import type { Result, SongsBridge } from "@worship-badi/contracts";
import type { Song } from "@worship-badi/domain";

import { SongSaveController } from "./features/songs/song-save-controller";

const song: Song = {
  id: "song",
  libraryId: "library",
  title: "Original",
  revision: 1,
  lyricsSource: "[Verse 1]\nOriginal",
  linesPerSlide: null,
  sections: [
    {
      id: "verse",
      name: "Verse 1",
      slides: [{ id: "slide", text: "Original" }],
    },
  ],
};
test("song saves use the latest committed revision without replacing newer edits", async () => {
  const pending: { song: Song; resolve: (result: Result<Song>) => void }[] = [];
  const bridge: SongsBridge = {
    list: async () => ({ ok: true, value: [] }),
    get: async () => ({ ok: true, value: song }),
    save: (input) =>
      new Promise((resolve) => {
        pending.push({ song: input.song, resolve });
      }),
  };
  const controller = new SongSaveController(song, bridge, () => {});
  controller.edit({ ...song, title: "First" });
  const flush = controller.flush();
  controller.edit({ ...song, title: "Newest" });
  pending[0]?.resolve({
    ok: true,
    value: { ...song, title: "First", revision: 2 },
  });
  await tick();
  assert.equal(controller.getSnapshot().draft.title, "Newest");
  assert.equal(pending[1]?.song.revision, 2);
  pending[1]?.resolve({
    ok: true,
    value: { ...song, title: "Newest", revision: 3 },
  });
  assert.equal(await flush, true);
  assert.equal(controller.getSnapshot().draft.revision, 3);
  controller.dispose();
});
test("failed song writes retain the complete draft and block navigation until retry", async () => {
  let fails = true;
  const bridge: SongsBridge = {
    list: async () => ({ ok: true, value: [] }),
    get: async () => ({ ok: true, value: song }),
    save: async ({ song: draft }) =>
      fails
        ? { ok: false, error: { code: "STORAGE", message: "Unavailable" } }
        : { ok: true, value: { ...draft, revision: 2 } },
  };
  const controller = new SongSaveController(song, bridge, () => {});
  controller.edit({ ...song, title: "Draft" });
  assert.equal(await controller.flush(), false);
  assert.equal(controller.getSnapshot().draft.title, "Draft");
  assert.equal(controller.getSnapshot().status, "error");
  fails = false;
  assert.equal(await controller.flush(), true);
  assert.equal(controller.getSnapshot().draft.title, "Draft");
  controller.dispose();
});
test("a lost save acknowledgement is reconciled without duplicating the committed change", async () => {
  let stored = song;
  let lose = true;
  const bridge: SongsBridge = {
    list: async () => ({ ok: true, value: [] }),
    get: async () => ({ ok: true, value: stored }),
    save: async ({ song: draft, expectedRevision }) => {
      if (expectedRevision !== stored.revision) {
        return {
          ok: false,
          error: { code: "STALE_REVISION", message: "Changed" },
        };
      }
      stored = { ...draft, revision: stored.revision + 1 };
      if (lose) {
        lose = false;
        throw new Error("Lost reply");
      }
      return { ok: true, value: stored };
    },
  };
  const controller = new SongSaveController(song, bridge, () => {});
  controller.edit({ ...song, title: "Committed" });
  assert.equal(await controller.flush(), false);
  assert.equal(await controller.flush(), true);
  assert.equal(stored.revision, 2);
  assert.equal(controller.getSnapshot().draft.revision, 2);
  controller.dispose();
});

test("a conflict cannot be marked Saved by reverting to the former acknowledged title", async () => {
  const newer = { ...song, title: "Changed elsewhere", revision: 2 };
  const bridge: SongsBridge = {
    list: async () => ({ ok: true, value: [] }),
    get: async () => ({ ok: true, value: newer }),
    save: async () => ({
      ok: false,
      error: { code: "STALE_REVISION", message: "Changed elsewhere" },
    }),
  };
  const controller = new SongSaveController(song, bridge, () => {});
  controller.edit({ ...song, title: "Local draft" });
  assert.equal(await controller.flush(), false);
  controller.edit(song);
  assert.equal(await controller.flush(), false);
  assert.equal(controller.getSnapshot().conflict, true);
  controller.dispose();
});

test("invalid lyric syntax remains an editable draft and blocks navigation", async () => {
  const bridge: SongsBridge = {
    list: async () => ({ ok: true, value: [] }),
    get: async () => ({ ok: true, value: song }),
    save: async ({ song: next }) => ({
      ok: true,
      value: { ...next, revision: 2 },
    }),
  };
  const controller = new SongSaveController(song, bridge, () => {});
  controller.edit({ ...song, lyricsSource: "[]\nUnfinished lyrics" });
  assert.equal(await controller.flush(), false);
  assert.equal(
    controller.getSnapshot().draft.lyricsSource,
    "[]\nUnfinished lyrics"
  );
  controller.edit({ ...song, lyricsSource: "[Verse]\nRecovered lyrics" });
  assert.equal(await controller.flush(), true);
  controller.dispose();
});
