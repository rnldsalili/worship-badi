import { Effect } from "effect";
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

import { rendererRuntime } from "./runtime";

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
  const afterSave = useCallback((action: () => unknown): Promise<void> => {
    if (locked.current) {
      return Promise.resolve();
    }
    locked.current = true;
    setBusy(true);
    setMessage("");
    return rendererRuntime.run(
      Effect.tryPromise(() => flusher.current()).pipe(
        Effect.flatMap((saved) =>
          saved
            ? Effect.tryPromise(() => Promise.resolve(action()))
            : Effect.void
        ),
        Effect.catchCause(() =>
          Effect.sync(() =>
            setMessage(
              "Your changes could not be confirmed as saved. Try saving again."
            )
          )
        ),
        Effect.asVoid,
        Effect.ensuring(
          Effect.sync(() => {
            locked.current = false;
            setBusy(false);
          })
        )
      )
    );
  }, []);
  useEffect(() => {
    const subscription = rendererRuntime.fork(
      Effect.scoped(
        Effect.acquireRelease(
          Effect.sync(() =>
            window.settings.onCloseRequested((requestId) => {
              if (locked.current) {
                window.settings.completeClose({ requestId, saved: false });
                return;
              }
              locked.current = true;
              setBusy(true);
              rendererRuntime.fork(
                Effect.tryPromise(() => flusher.current()).pipe(
                  Effect.catchCause(() => Effect.succeed(false)),
                  Effect.tap((saved) =>
                    Effect.sync(() => {
                      window.settings.completeClose({ requestId, saved });
                      if (!saved) {
                        locked.current = false;
                        setBusy(false);
                      }
                    })
                  )
                )
              );
            })
          ),
          (unsubscribe) => Effect.sync(unsubscribe)
        ).pipe(Effect.andThen(Effect.never))
      )
    );
    return () => rendererRuntime.cancel(subscription);
  }, []);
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
