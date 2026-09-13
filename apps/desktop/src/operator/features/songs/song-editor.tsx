import { useForm } from "@tanstack/react-form";
import type { Song } from "@worship-badi/domain";
import { useLayoutEffect, useState, useSyncExternalStore } from "react";

import { useSaveNavigation } from "../../navigation";
import { SongSaveController } from "./song-save-controller";

function move<T>(items: T[], index: number, delta: number): T[] {
  const result = [...items];
  const target = index + delta;
  if (target < 0 || target >= result.length) {
    return result;
  }
  const value = result[index];
  const other = result[target];
  if (value !== undefined && other !== undefined) {
    result[index] = other;
    result[target] = value;
  }
  return result;
}

export function SongEditor({
  initial,
  onCommitted,
}: {
  initial: Song;
  onCommitted: (song: Song) => void;
}) {
  // One controller owns the mounted draft; query refreshes never replace it.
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
  const slideCount = draft.sections.reduce(
    (count, section) => count + section.slides.length,
    0
  );
  const update = (song: Song) => controller.edit(song);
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
          <p className="field-help">Changes save automatically.</p>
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
                update({ ...draft, title: event.target.value });
              }}
              aria-invalid={!draft.title.trim()}
            />
          </div>
        )}
      </form.Field>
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
      <div className="song-sections">
        {draft.sections.map((section, sectionIndex) => (
          <section
            className="lyric-section"
            key={section.id}
            aria-label={`Section ${sectionIndex + 1}`}
          >
            <div className="lyric-section-header">
              <div className="section-name-field">
                <label htmlFor={section.id}>
                  Section {sectionIndex + 1} name
                </label>
                <input
                  id={section.id}
                  value={section.name}
                  maxLength={200}
                  onChange={(event) =>
                    update({
                      ...draft,
                      sections: draft.sections.map((item) =>
                        item.id === section.id
                          ? { ...item, name: event.target.value }
                          : item
                      ),
                    })
                  }
                />
              </div>
              <div className="order-controls">
                <button
                  type="button"
                  className="quiet-button"
                  disabled={sectionIndex === 0}
                  aria-label={`Move section ${sectionIndex + 1} up`}
                  onClick={() =>
                    update({
                      ...draft,
                      sections: move(draft.sections, sectionIndex, -1),
                    })
                  }
                >
                  Move up
                </button>
                <button
                  type="button"
                  className="quiet-button"
                  disabled={sectionIndex === draft.sections.length - 1}
                  aria-label={`Move section ${sectionIndex + 1} down`}
                  onClick={() =>
                    update({
                      ...draft,
                      sections: move(draft.sections, sectionIndex, 1),
                    })
                  }
                >
                  Move down
                </button>
              </div>
            </div>
            {section.slides.map((slide, slideIndex) => (
              <div className="lyric-slide" key={slide.id}>
                <div className="slide-heading">
                  <label htmlFor={slide.id}>
                    {section.name || "Section"} slide {slideIndex + 1}
                  </label>
                  <div className="order-controls">
                    <button
                      type="button"
                      className="quiet-button"
                      disabled={slideIndex === 0}
                      aria-label={`Move ${section.name} slide ${slideIndex + 1} up`}
                      onClick={() =>
                        update({
                          ...draft,
                          sections: draft.sections.map((item) =>
                            item.id === section.id
                              ? {
                                  ...item,
                                  slides: move(item.slides, slideIndex, -1),
                                }
                              : item
                          ),
                        })
                      }
                    >
                      Up
                    </button>
                    <button
                      type="button"
                      className="quiet-button"
                      disabled={slideIndex === section.slides.length - 1}
                      aria-label={`Move ${section.name} slide ${slideIndex + 1} down`}
                      onClick={() =>
                        update({
                          ...draft,
                          sections: draft.sections.map((item) =>
                            item.id === section.id
                              ? {
                                  ...item,
                                  slides: move(item.slides, slideIndex, 1),
                                }
                              : item
                          ),
                        })
                      }
                    >
                      Down
                    </button>
                  </div>
                </div>
                <textarea
                  id={slide.id}
                  value={slide.text}
                  rows={4}
                  maxLength={256_000}
                  placeholder="Enter lyrics for this slide"
                  onChange={(event) =>
                    update({
                      ...draft,
                      sections: draft.sections.map((item) =>
                        item.id === section.id
                          ? {
                              ...item,
                              slides: item.slides.map((value) =>
                                value.id === slide.id
                                  ? { ...value, text: event.target.value }
                                  : value
                              ),
                            }
                          : item
                      ),
                    })
                  }
                />
              </div>
            ))}
            <button
              type="button"
              className="quiet-button add-slide"
              disabled={slideCount >= 1000}
              aria-label={`Add slide to ${section.name}`}
              onClick={() =>
                update({
                  ...draft,
                  sections: draft.sections.map((item) =>
                    item.id === section.id
                      ? {
                          ...item,
                          slides: [
                            ...item.slides,
                            { id: crypto.randomUUID(), text: "" },
                          ],
                        }
                      : item
                  ),
                })
              }
            >
              Add slide
            </button>
          </section>
        ))}
      </div>
      <div className="song-editor-actions">
        <button
          type="button"
          className="quiet-button"
          disabled={draft.sections.length >= 200 || slideCount >= 1000}
          onClick={() =>
            update({
              ...draft,
              sections: [
                ...draft.sections,
                {
                  id: crypto.randomUUID(),
                  name: `Section ${draft.sections.length + 1}`,
                  slides: [{ id: crypto.randomUUID(), text: "" }],
                },
              ],
            })
          }
        >
          Add section
        </button>
        <button type="submit" disabled={state.status === "saved" || busy}>
          Save now
        </button>
      </div>
    </form>
  );
}
