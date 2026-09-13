import assert from "node:assert/strict";
import { test } from "node:test";

import { compileLyrics, serializeLyrics } from "./lyrics";
import type { SongSection } from "./song";

test("headings, manual boundaries, blank lines and automatic splits preserve order", () => {
  const result = compileLyrics(
    "Intro\n[Verse 1]\nA\n\nB\nC\nD\n--\nE\n[Chorus]\n敬拜\n[Chorus]\nAgain",
    4
  );
  assert.deepEqual(
    result.map((s) => [s.name, s.slides.map((v) => v.text)]),
    [
      ["Verse 1", ["Intro"]],
      ["Verse 1", ["A\n\nB\nC", "D", "E"]],
      ["Chorus", ["敬拜"]],
      ["Chorus", ["Again"]],
    ]
  );
});
test("empty sections/slides, escaped markers and CRLF survive compilation", () => {
  const result = compileLyrics(
    "[Verse]\r\n\\--\r\n\\[Chorus]\r\n\\\\path\r\n--\r\n--\r\n[Empty]",
    null
  );
  assert.deepEqual(
    result.map((s) => s.slides.map((v) => v.text)),
    [["--\r\n[Chorus]\r\n\\path", "", ""], [""]]
  );
});
test("legacy serialization round-trips reserved text, unusual names and trailing newlines exactly", () => {
  const old: SongSection[] = [
    {
      id: "a",
      name: "Verse\ncustom",
      slides: [
        { id: "one", text: "--\n[Chorus]\n\\path\n" },
        { id: "two", text: "" },
        { id: "three", text: "敬拜\r\n  --  \r\n" },
      ],
    },
    { id: "b", name: '"quoted"', slides: [{ id: "four", text: "" }] },
  ];
  assert.deepEqual(compileLyrics(serializeLyrics(old), null, old), old);
});
test("unchanged content retains IDs when sections are reordered", () => {
  const old = compileLyrics("[Verse]\nA\n--\nB\n[Chorus]\nC", null);
  const next = compileLyrics("[Chorus]\nC\n[Verse]\nA\n--\nB", null, old);
  assert.deepEqual(next, [old[1], old[0]]);
  assert.throws(() => compileLyrics("[]\nA", 4), /name/iu);
  assert.throws(() => compileLyrics("A", 0));
});

test("inserting a repeated section does not take IDs from unchanged later sections", () => {
  const old = compileLyrics("[Verse]\nA\n[Verse]\nB", null);
  const next = compileLyrics("[Verse]\nC\n[Verse]\nA\n[Verse]\nB", null, old);
  assert.deepEqual(next.slice(1), old);
});

test("legacy trailing carriage returns are not consumed by structural separators", () => {
  const old: SongSection[] = [
    {
      id: "verse",
      name: "Verse",
      slides: [
        { id: "first", text: "A\r" },
        { id: "second", text: "B\r" },
      ],
    },
    { id: "chorus", name: "Chorus", slides: [{ id: "third", text: "C" }] },
  ];
  assert.deepEqual(compileLyrics(serializeLyrics(old), null, old), old);
});
