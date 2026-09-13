import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { Song } from "@worship-badi/domain";
import { useState, useCallback } from "react";

import { useSaveNavigation } from "../../navigation";
import { rendererRequest } from "../../runtime";
import { SongEditor } from "./song-editor";

export function SongsScreen() {
  const [query, setQuery] = useState("");
  const [selection, setSelection] = useState<Song | string | null>(null);
  const { afterSave } = useSaveNavigation();
  const cache = useQueryClient();
  const library = useQuery({
    queryKey: ["settings"],
    queryFn: async () => {
      const result = await rendererRequest(() => window.settings.read());
      if (!result.ok) {
        throw new Error(result.error.message);
      }
      return result.value;
    },
  });
  const songs = useQuery({
    queryKey: ["songs", query],
    queryFn: async ({ signal }) => {
      signal.throwIfAborted();
      const result = await rendererRequest(
        () => window.songs.list({ query }),
        signal
      );
      signal.throwIfAborted();
      if (!result.ok) {
        throw new Error(result.error.message);
      }
      return result.value;
    },
  });
  const id = typeof selection === "string" ? selection : selection?.id;
  const selected = useQuery({
    queryKey: ["song", id],
    enabled: typeof selection === "string",
    queryFn: async ({ signal }) => {
      if (!id) {
        throw new Error("Select a song.");
      }
      signal.throwIfAborted();
      const result = await rendererRequest(
        () => window.songs.get({ id }),
        signal
      );
      signal.throwIfAborted();
      if (!result.ok) {
        throw new Error(result.error.message);
      }
      return result.value;
    },
  });
  const song = typeof selection === "object" ? selection : selected.data;
  const create = () => {
    if (!library.data) {
      return;
    }
    const draft: Song = {
      id: crypto.randomUUID(),
      libraryId: library.data.libraryId,
      title: "Untitled song",
      revision: 0,
      lyricsSource: "[Verse 1]\n",
      linesPerSlide: 4,
      sections: [
        {
          id: crypto.randomUUID(),
          name: "Verse 1",
          slides: [{ id: crypto.randomUUID(), text: "" }],
        },
      ],
    };
    setSelection(draft);
  };
  const onCommitted = useCallback(
    (committed: Song) => {
      cache.setQueryData(["song", committed.id], committed);
      setSelection((current) =>
        (typeof current === "string" ? current : current?.id) === committed.id
          ? current
          : committed
      );
      void cache.invalidateQueries({ queryKey: ["songs"] });
    },
    [cache]
  );
  return (
    <div className="songs-workspace">
      <aside className="song-library" aria-label="Song library">
        <div className="library-heading">
          <h1>Songs</h1>
          <button
            type="button"
            disabled={!library.data}
            onClick={() => {
              void afterSave(create);
            }}
          >
            New song
          </button>
        </div>
        <p className="library-description">Words for your next service.</p>
        <label htmlFor="song-search">Search songs</label>
        <input
          id="song-search"
          type="search"
          value={query}
          maxLength={1000}
          placeholder="Title or lyrics"
          onChange={(event) => setQuery(event.target.value)}
        />
        {library.isError ? (
          <p role="alert" className="error-message">
            {library.error.message}
            <button
              type="button"
              onClick={() => {
                void library.refetch();
              }}
            >
              Retry library
            </button>
          </p>
        ) : null}
        {songs.isPending ? <output>Loading songs…</output> : null}
        {songs.isError ? (
          <div>
            <p role="alert" className="error-message">
              {songs.error.message}
            </p>
            <button
              type="button"
              onClick={() => {
                void songs.refetch();
              }}
            >
              Retry search
            </button>
          </div>
        ) : null}
        <ul className="song-list">
          {songs.data?.map((item) => (
            <li key={item.id}>
              <button
                type="button"
                className="song-list-item"
                aria-label={`Open ${item.title}`}
                aria-current={id === item.id ? "true" : undefined}
                onClick={() => {
                  void afterSave(() => setSelection(item.id));
                }}
              >
                <span className="song-list-title">{item.title}</span>
                <span className="song-count">
                  {item.slideCount} {item.slideCount === 1 ? "slide" : "slides"}
                </span>
              </button>
            </li>
          ))}
        </ul>
        {songs.data?.length === 0 ? (
          <p className="library-empty">
            {query ? "No matching songs" : "Your first song starts here."}
          </p>
        ) : null}
        <p className="local-library-label">Saved on this computer</p>
      </aside>
      <section className="song-detail" aria-label="Song editor">
        {song ? (
          <SongEditor key={song.id} initial={song} onCommitted={onCommitted} />
        ) : null}
        {selection ? null : (
          <div className="editor-empty">
            <h2>A song, one slide at a time.</h2>
            <p>
              Create a song or choose one from your library.
              <br />
              Arrange its lyrics into sections and slides.
            </p>
          </div>
        )}
        {typeof selection === "string" && selected.isPending ? (
          <output>Opening song…</output>
        ) : null}
        {selected.isError ? (
          <div>
            <p role="alert" className="error-message">
              {selected.error.message}
            </p>
            <button
              type="button"
              onClick={() => {
                void selected.refetch();
              }}
            >
              Retry opening song
            </button>
          </div>
        ) : null}
      </section>
    </div>
  );
}
