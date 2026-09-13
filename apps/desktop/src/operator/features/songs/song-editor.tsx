import { useForm } from "@tanstack/react-form";
import { compileLyrics } from "@worship-badi/domain";
import type { Song, SongSection } from "@worship-badi/domain";
import {
  useLayoutEffect,
  useState,
  useSyncExternalStore,
  useMemo,
} from "react";

import { useSaveNavigation } from "../../navigation";
import { SongSaveController } from "./song-save-controller";

export function SongEditor({
  initial,
  onCommitted,
}: {
  initial: Song;
  onCommitted: (song: Song) => void;
}) {
  // One scoped controller owns the draft, including its exact source text.
  // oxlint-disable-next-line react/hook-use-state
  const [controller] = useState(
    () => new SongSaveController(initial, window.songs, onCommitted)
  );
  const state = useSyncExternalStore(
    controller.subscribe,
    controller.getSnapshot
  );
  const { register, busy } = useSaveNavigation();
  const form = useForm({
    defaultValues: initial,
    onSubmit: async () => {
      await controller.flush();
    },
  });
  useLayoutEffect(() => {
    const unsubscribe = controller.subscribe(() => {
      const snapshot = controller.getSnapshot();
      if (snapshot.status === "saved") {
        form.setFieldValue("title", snapshot.draft.title);
      }
    });
    const unregister = register(() => controller.flush());
    if (controller.getSnapshot().draft.revision === 0) {
      void controller.flush();
    }
    return () => {
      unsubscribe();
      unregister();
      controller.dispose();
    };
  }, [controller, form, register]);
  const { draft } = state;
  const breakdown = useMemo((): { sections: SongSection[]; error: string } => {
    try {
      return {
        sections: compileLyrics(
          draft.lyricsSource,
          draft.linesPerSlide,
          draft.sections
        ),
        error: "",
      };
    } catch (error) {
      return {
        sections: [],
        error:
          error instanceof Error ? error.message : "Check the lyric syntax.",
      };
    }
  }, [draft.lyricsSource, draft.linesPerSlide, draft.sections]);
  const update = (change: Partial<Song>) =>
    controller.edit({ ...draft, ...change });
  return (
    <form
      className="song-form"
      onSubmit={(event) => {
        event.preventDefault();
        void form.handleSubmit();
      }}
    >
      <div className="editor-heading">
        <div>
          <h2>Edit song</h2>
          <p className="field-help">
            Write the lyrics. Choose where each slide begins.
          </p>
        </div>
        <output
          className={`save-status ${state.status}`}
          aria-label="Song save status"
          aria-live="polite"
        >
          <span className="status-dot" aria-hidden="true" />
          {
            { saved: "Saved", saving: "Saving…", error: "Not saved" }[
              state.status
            ]
          }
        </output>
      </div>
      <form.Field name="title">
        {(field) => (
          <div className="song-title-field">
            <label htmlFor="song-title">Song title</label>
            <input
              id="song-title"
              value={field.state.value}
              maxLength={500}
              onBlur={field.handleBlur}
              onChange={(event) => {
                field.handleChange(event.target.value);
                update({ title: event.target.value });
              }}
              aria-invalid={!draft.title.trim()}
            />
          </div>
        )}
      </form.Field>
      <div className="lyrics-tools">
        <label className="auto-split-toggle">
          <input
            type="checkbox"
            checked={draft.linesPerSlide !== null}
            onChange={(event) =>
              update({ linesPerSlide: event.target.checked ? 4 : null })
            }
          />
          Automatically split slides
        </label>
        {draft.linesPerSlide === null ? (
          <span className="field-help">Manual breaks only</span>
        ) : (
          <div className="line-limit">
            <label htmlFor="lines-per-slide">Lines per slide</label>
            <input
              id="lines-per-slide"
              type="number"
              min={1}
              max={20}
              value={
                Number.isNaN(draft.linesPerSlide) ? "" : draft.linesPerSlide
              }
              onChange={(event) =>
                update({ linesPerSlide: event.target.valueAsNumber })
              }
            />
          </div>
        )}
      </div>
      <label htmlFor="lyrics-source">Lyrics</label>
      <textarea
        id="lyrics-source"
        className="lyrics-source"
        value={draft.lyricsSource}
        rows={16}
        maxLength={512_000}
        spellCheck={false}
        aria-describedby="lyrics-help"
        onChange={(event) => update({ lyricsSource: event.target.value })}
      />
      <p id="lyrics-help" className="field-help">
        Use [Verse 1], [Chorus], or any [Section name]. Put -- on its own line
        to start a new slide. Blank lines count.
      </p>
      <details className="syntax-help">
        <summary>Lyric formatting help</summary>
        <p>
          Type lyrics before a heading to begin a Verse 1 section. Repeat a
          heading to repeat a section. Explicit -- breaks always take priority
          over the line limit.
        </p>
        <p>
          For a literal marker, start its line with a backslash:{" "}
          <code>{"\\--"}</code> or <code>{"\\[Chorus]"}</code>. Use{" "}
          <code>{"\\\\"}</code> for a leading backslash. A trailing newline adds
          a blank line.
        </p>
      </details>
      {state.status === "error" ? (
        <div className="song-error">
          <p role="alert" className="error-message">
            {state.message}
          </p>
          <button type="submit" aria-label="Retry song save">
            Retry
          </button>
          {state.conflict ? (
            <button type="button" onClick={() => controller.saveCopy()}>
              Save as new song
            </button>
          ) : null}
        </div>
      ) : null}
      <div className="song-editor-actions">
        <span className="field-help">
          Changes save automatically on this computer.
        </span>
        <button type="submit" disabled={state.status === "saved" || busy}>
          Save now
        </button>
      </div>
      <section className="slide-breakdown" aria-label="Slide breakdown">
        <h3>Slide breakdown</h3>
        {breakdown.error ? (
          <p className="error-message">{breakdown.error}</p>
        ) : (
          <p className="field-help">
            {breakdown.sections.length} sections ·{" "}
            {breakdown.sections.reduce(
              (total, section) => total + section.slides.length,
              0
            )}{" "}
            slides
          </p>
        )}
        {breakdown.sections.map((section) => (
          <div className="breakdown-section" key={section.id}>
            <h4>{section.name}</h4>
            <ol>
              {section.slides.map((slide) => (
                <li key={slide.id}>
                  <pre>{slide.text || "(Empty slide)"}</pre>
                </li>
              ))}
            </ol>
          </div>
        ))}
      </section>
    </form>
  );
}
