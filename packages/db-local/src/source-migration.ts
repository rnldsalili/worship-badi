import { SectionsSchema, serializeLyrics } from "@worship-badi/domain";
import type Database from "better-sqlite3";

export function migrateLyricsSource(db: Database.Database): void {
  const rows = db
    .prepare<[], { id: string; sections: string }>(
      "SELECT id, sections FROM songs"
    )
    .all();
  const update = db.prepare(
    "UPDATE songs SET lyrics_source = ?, lines_per_slide = NULL WHERE id = ?"
  );
  for (const row of rows) {
    const sections = SectionsSchema.parse(JSON.parse(row.sections));
    update.run(serializeLyrics(sections), row.id);
  }
}
