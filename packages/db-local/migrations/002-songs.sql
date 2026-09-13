CREATE TABLE songs (
  id TEXT PRIMARY KEY NOT NULL,
  library_id TEXT NOT NULL REFERENCES libraries(id),
  title TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK (revision >= 1),
  sections TEXT NOT NULL CHECK (json_valid(sections)),
  search_text TEXT NOT NULL
);
CREATE INDEX songs_library_title ON songs(library_id, title);
