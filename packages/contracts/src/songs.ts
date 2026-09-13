import { IdSchema, SongSchema } from "@worship-badi/domain";
import type { Song, SongSummary } from "@worship-badi/domain";
import * as z from "zod";

import type { Result } from "./index";

export const SongIdInputSchema = z.strictObject({ id: IdSchema });
export const SongQueryInputSchema = z.strictObject({
  query: z
    .string()
    .max(1000)
    .transform((value) => value.trim()),
});
export const SongSaveInputSchema = z
  .strictObject({ song: SongSchema, expectedRevision: z.int().nonnegative() })
  .refine((value) => value.song.revision === value.expectedRevision, {
    error: "The song revision must match the expected revision.",
    path: ["expectedRevision"],
  });
export type SongSaveInput = z.infer<typeof SongSaveInputSchema>;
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
export function parseSongId(input: unknown) {
  const parsed = SongIdInputSchema.safeParse(input);
  return parsed.success ? parsed.data : null;
}
export function parseSongQuery(input: unknown) {
  const parsed = SongQueryInputSchema.safeParse(input);
  return parsed.success ? parsed.data : null;
}
export function parseSongSave(input: unknown) {
  const parsed = SongSaveInputSchema.safeParse(input);
  return parsed.success ? parsed.data : null;
}
export function songContentKey(song: Song): string {
  return JSON.stringify({
    id: song.id,
    libraryId: song.libraryId,
    title: song.title.trim(),
    lyricsSource: song.lyricsSource,
    linesPerSlide: song.linesPerSlide,
  });
}
