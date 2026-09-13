import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
  RouterProvider,
  useLocation,
  useNavigate,
} from "@tanstack/react-router";
import { createRoot } from "react-dom/client";

import { SongsScreen } from "./features/songs/songs-screen";
import { SaveNavigationProvider, useSaveNavigation } from "./navigation";
import { SettingsScreen } from "./settings-screen";

import "./styles.css";
import "./features/songs/songs.css";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      networkMode: "always",
      refetchOnWindowFocus: false,
      retry: false,
    },
  },
});
function ShellContent() {
  const { busy, afterSave } = useSaveNavigation();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  return (
    <div className="app-shell">
      <header className="app-header">
        <span className="wordmark">
          Worship Badi
          <span className="brand-dot" aria-hidden="true" />
        </span>
        <nav aria-label="Workspace">
          <button
            type="button"
            className="nav-button"
            aria-current={pathname === "/" ? "page" : undefined}
            disabled={busy}
            onClick={() => {
              void afterSave(() => navigate({ to: "/" }));
            }}
          >
            Songs
          </button>
          <button
            type="button"
            className="nav-button"
            aria-current={pathname === "/settings" ? "page" : undefined}
            disabled={busy}
            onClick={() => {
              void afterSave(() => navigate({ to: "/settings" }));
            }}
          >
            Library settings
          </button>
        </nav>
      </header>
      <fieldset className="workspace-content" disabled={busy}>
        <legend className="sr-only">Library workspace</legend>
        <Outlet />
      </fieldset>
    </div>
  );
}
function AppShell() {
  return (
    <SaveNavigationProvider>
      <ShellContent />
    </SaveNavigationProvider>
  );
}
const rootRoute = createRootRoute({ component: AppShell });
const songsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  component: SongsScreen,
});
const settingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/settings",
  component: SettingsScreen,
});
const router = createRouter({
  routeTree: rootRoute.addChildren([songsRoute, settingsRoute]),
  history: createMemoryHistory({ initialEntries: ["/"] }),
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
