import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  useMemo,
} from "react";
import type { ReactNode } from "react";

interface NavigationGuard {
  busy: boolean;
  register: (flush: () => Promise<boolean>) => () => void;
  afterSave: (action: () => unknown) => Promise<void>;
}
const context = createContext<NavigationGuard | null>(null);
const noDraft = () => Promise.resolve(true);

export function SaveNavigationProvider({ children }: { children: ReactNode }) {
  const flusher = useRef(noDraft);
  const locked = useRef(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const register = useCallback((flush: () => Promise<boolean>) => {
    flusher.current = flush;
    return () => {
      if (flusher.current === flush) {
        flusher.current = noDraft;
      }
    };
  }, []);
  const afterSave = useCallback(async (action: () => unknown) => {
    if (locked.current) {
      return;
    }
    locked.current = true;
    setBusy(true);
    setMessage("");
    try {
      if (await flusher.current()) {
        await action();
      }
    } catch {
      setMessage(
        "Your changes could not be confirmed as saved. Try saving again."
      );
    }
    locked.current = false;
    setBusy(false);
  }, []);
  useEffect(
    () =>
      window.settings.onCloseRequested((requestId) => {
        if (locked.current) {
          window.settings.completeClose({ requestId, saved: false });
          return;
        }
        locked.current = true;
        setBusy(true);
        void flusher
          .current()
          .catch(() => false)
          .then((saved) => {
            window.settings.completeClose({ requestId, saved });
            if (!saved) {
              locked.current = false;
              setBusy(false);
            }
          });
      }),
    []
  );
  const value = useMemo(
    () => ({ busy, register, afterSave }),
    [busy, register, afterSave]
  );
  return (
    <context.Provider value={value}>
      {message ? (
        <p role="alert" className="error-message">
          {message}
        </p>
      ) : null}
      {children}
    </context.Provider>
  );
}
export function useSaveNavigation(): NavigationGuard {
  const guard = useContext(context);
  if (!guard) {
    throw new Error("Save navigation provider is missing.");
  }
  return guard;
}
