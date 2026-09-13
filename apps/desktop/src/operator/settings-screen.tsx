import { useForm } from "@tanstack/react-form";
import { useQuery } from "@tanstack/react-query";
import type { LibrarySettings } from "@worship-badi/domain";
import { useLayoutEffect, useState, useSyncExternalStore } from "react";

import { useSaveNavigation } from "./navigation";
import { rendererRequest } from "./runtime";
import { SaveController } from "./save-controller";

function LibraryForm({ initial }: { initial: LibrarySettings }) {
  // This controller owns the form lifetime; it is never replaced.
  // oxlint-disable-next-line react/hook-use-state
  const [controller] = useState(
    () => new SaveController(initial, window.settings.updateLibraryName)
  );
  const state = useSyncExternalStore(
    controller.subscribe,
    controller.getSnapshot
  );
  const { busy: closing, register } = useSaveNavigation();
  const form = useForm({
    defaultValues: { name: initial.name },
    onSubmit: async () => {
      await controller.flush();
    },
  });

  useLayoutEffect(() => {
    const unsubscribe = controller.subscribe(() => {
      const current = controller.getSnapshot();
      if (current.status === "saved") {
        form.setFieldValue("name", current.draft);
      }
    });
    const removeCloseListener = register(() => controller.flush());
    return () => {
      unsubscribe();
      removeCloseListener();
      controller.dispose();
    };
  }, [controller, form, register]);

  const statusText = { error: "Not saved", saved: "Saved", saving: "Saving…" }[
    state.status
  ];
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <div className="section-heading">
        <h2>Your library</h2>
        <output className={`save-status ${state.status}`} aria-live="polite">
          <span className="status-dot" aria-hidden="true" />
          {statusText}
        </output>
      </div>
      <p className="section-description">
        Give this library a name you’ll recognize.
      </p>
      <form.Field name="name">
        {(field) => (
          <div className="field">
            <label htmlFor={field.name}>Library name</label>
            <input
              id={field.name}
              name={field.name}
              value={field.state.value}
              onBlur={field.handleBlur}
              onChange={(event) => {
                field.handleChange(event.target.value);
                controller.edit(event.target.value);
              }}
              disabled={closing}
              aria-invalid={state.status === "error"}
              aria-describedby={
                state.status === "error" ? "name-help name-error" : "name-help"
              }
              autoComplete="off"
              spellCheck={false}
            />
            <p id="name-help" className="field-help">
              Changes save automatically on this computer.
            </p>
          </div>
        )}
      </form.Field>
      {state.status === "error" ? (
        <p className="error-message" id="name-error" role="alert">
          {state.message}
        </p>
      ) : null}
      <div className="form-actions">
        <button type="submit" disabled={state.status === "saved" || closing}>
          {state.status === "error" ? "Retry" : "Save now"}
        </button>
        {closing ? (
          <span className="field-help">Saving before closing…</span>
        ) : null}
      </div>
    </form>
  );
}

export function SettingsScreen() {
  const query = useQuery({
    queryFn: async () => {
      const result = await rendererRequest(() => window.settings.read());
      if (!result.ok) {
        throw new Error(result.error.message);
      }
      return result.value;
    },
    queryKey: ["settings"],
  });
  return (
    <main>
      <h1>Library settings</h1>
      <p className="intro">A familiar place to begin.</p>
      <section className="settings-section" aria-label="Local library settings">
        {query.data ? <LibraryForm initial={query.data} /> : null}
        {query.isPending ? <output>Opening your library…</output> : null}
        {query.isError ? (
          <div>
            <h2>We couldn’t open your library</h2>
            <p className="error-message" role="alert">
              {query.error.message}
            </p>
            <button
              type="button"
              onClick={() => {
                void query.refetch();
              }}
              disabled={query.isFetching}
            >
              {query.isFetching ? "Opening…" : "Retry"}
            </button>
          </div>
        ) : null}
      </section>
      <aside className="local-note">
        <svg
          width="20"
          height="20"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          aria-hidden="true"
        >
          <rect x="3" y="4" width="18" height="13" rx="2" />
          <path d="M8 21h8M12 17v4" />
        </svg>
        <p>
          Your library stays with you.
          <br />
          <span>No account or internet connection needed.</span>
        </p>
      </aside>
    </main>
  );
}
