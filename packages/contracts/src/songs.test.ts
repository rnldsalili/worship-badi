import assert from "node:assert/strict";
import { test } from "node:test";

import { parseSongSave, songContentKey } from "./songs";

const song = {
  id: "song-1",
  libraryId: "library-1",
  title: "  Grace  敬拜  ",
  revision: 0,
  lyricsSource: "[Verse 1]\nAlpha\nβeta",
  linesPerSlide: null,
  sections: [
    {
      id: "verse",
      name: " Verse 1 ",
      slides: [{ id: "alpha", text: "Alpha\nβeta" }],
    },
  ],
};
test("song validation retains Unicode and slide text while normalizing names", () => {
  const result = parseSongSave({ song, expectedRevision: 0 });
  assert.equal(result?.song.title, "Grace  敬拜");
  assert.equal(result?.song.sections[0]?.name, "Verse 1");
  assert.equal(result?.song.sections[0]?.slides[0]?.text, "Alpha\nβeta");
});
test("song validation rejects blank titles, malformed content, duplicate IDs and revision mismatches", () => {
  for (const invalid of [
    { ...song, title: " " },
    { ...song, sections: [] },
    { ...song, sections: [{ ...song.sections[0], slides: [] }] },
    { ...song, sections: [song.sections[0], song.sections[0]] },
    { ...song, revision: 2 },
    { ...song, extra: "not allowed" },
  ]) {
    assert.equal(parseSongSave({ song: invalid, expectedRevision: 0 }), null);
  }
});

test("content identity ignores object property insertion order and revisions", () => {
  const alternate = {
    sections: [
      {
        slides: [{ text: "Alpha\nβeta", id: "alpha" }],
        name: "Verse 1",
        id: "verse",
      },
    ],
    revision: 1,
    lyricsSource: song.lyricsSource,
    linesPerSlide: null,
    title: "Grace  敬拜",
    libraryId: "library-1",
    id: "song-1",
  };
  assert.equal(songContentKey(alternate), songContentKey(song));
});
