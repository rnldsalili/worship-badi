import { Effect } from "effect";

import { WorkflowRuntime } from "../shared/workflows";

export const rendererRuntime = new WorkflowRuntime();
window.addEventListener(
  "beforeunload",
  () => {
    void rendererRuntime.dispose();
  },
  { once: true }
);
export const rendererRequest = <T>(
  request: () => Promise<T>,
  signal?: AbortSignal
): Promise<T> =>
  rendererRuntime.run(
    Effect.tryPromise({ try: request, catch: (error) => error }),
    signal
  );
