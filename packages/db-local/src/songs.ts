import { failure, parseSongSave } from "@worship-badi/contracts";
import type { Result, SongSaveInput } from "@worship-badi/contracts";
import { compileLyrics, SongSchema } from "@worship-badi/domain";
import type { Song, SongSummary } from "@worship-badi/domain";
import type Database from "better-sqlite3";
import { and, asc, eq, sql } from "drizzle-orm";
import { drizzle } from "drizzle-orm/better-sqlite3";

import { songs } from "./schema";

const searchable = (value: string): string =>
  value.normalize("NFKC").toLowerCase();

export function createSongsRepository(
  sqlite: Database.Database,
  libraryId: string
) {
  const db = drizzle(sqlite);
  const get = ({ id }: { id: string }): Result<Song> => {
    const row = db
      .select()
      .from(songs)
      .where(and(eq(songs.id, id), eq(songs.libraryId, libraryId)))
      .get();
    if (!row) {
      return failure("NOT_FOUND", "This song is no longer in your library.");
    }
    return {
      ok: true,
      value: SongSchema.parse({
        id: row.id,
        libraryId: row.libraryId,
        title: row.title,
        revision: row.revision,
        sections: row.sections,
        lyricsSource: row.lyricsSource,
        linesPerSlide: row.linesPerSlide,
      }),
    };
  };
  return {
    get,
    list({ query }: { query: string }): SongSummary[] {
      return db
        .select()
        .from(songs)
        .where(
          and(
            eq(songs.libraryId, libraryId),
            sql`instr(${songs.searchText}, ${searchable(query.trim())}) > 0`
          )
        )
        .orderBy(asc(songs.title), asc(songs.id))
        .all()
        .map((row) => ({
          id: row.id,
          title: row.title,
          revision: row.revision,
          slideCount: row.sections.reduce(
            (count, section) => count + section.slides.length,
            0
          ),
        }));
    },
    save(input: SongSaveInput): Result<Song> {
      const parsed = parseSongSave(input);
      if (!parsed || parsed.song.libraryId !== libraryId) {
        return failure(
          "VALIDATION",
          "Enter a song title and section names, and keep at least one slide in each section."
        );
      }
      return sqlite.transaction((): Result<Song> => {
        const current = get({ id: parsed.song.id });
        if (
          (!current.ok && parsed.expectedRevision !== 0) ||
          (current.ok && current.value.revision !== parsed.expectedRevision)
        ) {
          return failure(
            "STALE_REVISION",
            "This song changed since you opened it. Your draft is still here. Save a copy to keep your changes."
          );
        }
        let sections;
        try {
          sections = compileLyrics(
            parsed.song.lyricsSource,
            parsed.song.linesPerSlide,
            current.ok ? current.value.sections : []
          );
        } catch (error) {
          return failure(
            "VALIDATION",
            error instanceof Error ? error.message : "Check the lyric syntax."
          );
        }
        const committed = {
          ...parsed.song,
          sections,
          revision: parsed.expectedRevision + 1,
        };
        const row = {
          ...committed,
          searchText: searchable(
            [
              committed.title,
              ...committed.sections.flatMap((section) =>
                section.slides.map((slide) => slide.text)
              ),
            ].join("\n")
          ),
        };
        if (current.ok) {
          db.update(songs)
            .set(row)
            .where(and(eq(songs.id, row.id), eq(songs.libraryId, libraryId)))
            .run();
        } else {
          db.insert(songs).values(row).run();
        }
        return { ok: true, value: committed };
      })();
    },
  };
}
