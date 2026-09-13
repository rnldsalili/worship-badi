import { useForm } from "@tanstack/react-form";
import {
  QueryClient,
  QueryClientProvider,
  useQuery,
} from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import type { LibrarySettings } from "@worship-badi/domain";
import { useEffect, useState, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";

import { SaveController } from "./save-controller";

import "./styles.css";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      networkMode: "always",
      refetchOnWindowFocus: false,
      retry: false,
    },
  },
});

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
  const [closing, setClosing] = useState(false);
  const form = useForm({
    defaultValues: { name: initial.name },
    onSubmit: async () => {
      await controller.flush();
    },
  });

  useEffect(() => {
    const unsubscribe = controller.subscribe(() => {
      const current = controller.getSnapshot();
      if (current.status === "saved") {
        form.setFieldValue("name", current.draft);
      }
    });
    const removeCloseListener = window.settings.onCloseRequested(
      (requestId) => {
        setClosing(true);
        void controller.flush().then((saved) => {
          window.settings.completeClose({ requestId, saved });
          if (!saved) {
            setClosing(false);
          }
        });
      }
    );
    return () => {
      unsubscribe();
      removeCloseListener();
      controller.dispose();
    };
  }, [controller, form]);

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

function SettingsScreen() {
  const query = useQuery({
    queryFn: async () => {
      const result = await window.settings.read();
      if (!result.ok) {
        throw new Error(result.error.message);
      }
      return result.value;
    },
    queryKey: ["settings"],
  });
  return (
    <div className="app-shell">
      <header className="app-header">
        <span className="wordmark">
          Worship Badi
          <span className="brand-dot" aria-hidden="true" />
        </span>
        <span className="device-label">On this computer</span>
      </header>
      <main>
        <h1>Library settings</h1>
        <p className="intro">A familiar place to begin.</p>
        <section
          className="settings-section"
          aria-label="Local library settings"
        >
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
      <footer>Made for the moments before worship.</footer>
    </div>
  );
}

const rootRoute = createRootRoute({ component: SettingsScreen });
const router = createRouter({
  history: createMemoryHistory({ initialEntries: ["/"] }),
  routeTree: rootRoute,
});
const root = document.querySelector("#root");
if (!root) {
  throw new Error("Application root is missing.");
}
createRoot(root).render(
  <QueryClientProvider client={queryClient}>
    <RouterProvider router={router} />
  </QueryClientProvider>
);
