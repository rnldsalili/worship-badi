import type { Song, SongSection, SongSummary } from "@worship-badi/domain";

import type { Result } from "./index";

export interface SongSaveInput {
  song: Song;
  expectedRevision: number;
}
export interface SongsBridge {
  list: (input: { query: string }) => Promise<Result<SongSummary[]>>;
  get: (input: { id: string }) => Promise<Result<Song>>;
  save: (input: SongSaveInput) => Promise<Result<Song>>;
}
export const songChannels = {
  list: "songs:list",
  get: "songs:get",
  save: "songs:save",
} as const;
const identifier = (value: unknown): value is string =>
  typeof value === "string" && /^[\w-]{1,128}$/u.test(value);
const record = (
  input: unknown,
  keys: string[]
): input is Record<string, unknown> =>
  typeof input === "object" &&
  input !== null &&
  !Array.isArray(input) &&
  Object.keys(input).length === keys.length &&
  keys.every((key) => Object.hasOwn(input, key));

export function parseSongId(input: unknown): { id: string } | null {
  return record(input, ["id"]) && identifier(input.id)
    ? { id: input.id }
    : null;
}
export function parseSongQuery(input: unknown): { query: string } | null {
  return record(input, ["query"]) &&
    typeof input.query === "string" &&
    input.query.length <= 1000
    ? { query: input.query.trim() }
    : null;
}
const named = (value: unknown, max: number): value is string =>
  typeof value === "string" && !!value.trim() && value.length <= max;
const claimId = (value: unknown, ids: Set<string>): value is string => {
  if (!identifier(value) || ids.has(value)) {
    return false;
  }
  ids.add(value);
  return true;
};

function parseSection(input: unknown, ids: Set<string>): SongSection | null {
  if (
    !record(input, ["id", "name", "slides"]) ||
    !claimId(input.id, ids) ||
    !named(input.name, 200) ||
    !Array.isArray(input.slides) ||
    !input.slides.length ||
    input.slides.length > 1000
  ) {
    return null;
  }
  const slides = [];
  for (const slide of input.slides) {
    if (
      !record(slide, ["id", "text"]) ||
      !claimId(slide.id, ids) ||
      typeof slide.text !== "string" ||
      slide.text.length > 256_000
    ) {
      return null;
    }
    slides.push({ id: slide.id, text: slide.text });
  }
  return { id: input.id, name: input.name.trim(), slides };
}

export function parseSongSave(input: unknown): SongSaveInput | null {
  if (
    !record(input, ["song", "expectedRevision"]) ||
    !Number.isSafeInteger(input.expectedRevision) ||
    (input.expectedRevision as number) < 0
  ) {
    return null;
  }
  const { song } = input;
  if (
    !record(song, ["id", "libraryId", "title", "revision", "sections"]) ||
    !identifier(song.id) ||
    !identifier(song.libraryId) ||
    !named(song.title, 500) ||
    song.revision !== input.expectedRevision ||
    !Array.isArray(song.sections) ||
    !song.sections.length ||
    song.sections.length > 200
  ) {
    return null;
  }
  const ids = new Set<string>();
  const sections: SongSection[] = [];
  for (const value of song.sections) {
    const section = parseSection(value, ids);
    if (!section) {
      return null;
    }
    sections.push(section);
  }
  const slides = sections.flatMap((section) => section.slides);
  if (
    slides.length > 1000 ||
    slides.reduce((length, slide) => length + slide.text.length, 0) > 256_000
  ) {
    return null;
  }
  return {
    song: {
      id: song.id,
      libraryId: song.libraryId,
      title: song.title.trim(),
      revision: input.expectedRevision as number,
      sections,
    },
    expectedRevision: input.expectedRevision as number,
  };
}

export function songContentKey(song: Song): string {
  return JSON.stringify({
    id: song.id,
    libraryId: song.libraryId,
    title: song.title.trim(),
    sections: song.sections.map((section) => ({
      id: section.id,
      name: section.name.trim(),
      slides: section.slides.map((slide) => ({
        id: slide.id,
        text: slide.text,
      })),
    })),
  });
}
