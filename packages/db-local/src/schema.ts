import type { SongSection } from "@worship-badi/domain";
import { integer, sqliteTable, text } from "drizzle-orm/sqlite-core";

export const libraries = sqliteTable("libraries", {
  id: text("id").primaryKey(),
  name: text("name").notNull(),
});

export const songs = sqliteTable("songs", {
  id: text("id").primaryKey(),
  libraryId: text("library_id")
    .notNull()
    .references(() => libraries.id),
  title: text("title").notNull(),
  revision: integer("revision").notNull(),
  sections: text("sections", { mode: "json" }).$type<SongSection[]>().notNull(),
  lyricsSource: text("lyrics_source").notNull(),
  linesPerSlide: integer("lines_per_slide"),
  searchText: text("search_text").notNull(),
});
