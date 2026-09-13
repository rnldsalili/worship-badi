import assert from "node:assert/strict";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";

import { Effect } from "effect";

import { WorkflowRuntime } from "../shared/workflows";

test("disposing a workflow interrupts pending timers and runs resource finalizers", async () => {
  const runtime = new WorkflowRuntime();
  let released = false;
  let fired = false;
  runtime.fork(
    Effect.scoped(
      Effect.gen(function* workflow() {
        yield* Effect.acquireRelease(Effect.void, () =>
          Effect.sync(() => {
            released = true;
          })
        );
        yield* Effect.sleep(60);
        fired = true;
      })
    )
  );
  await delay(10);
  await runtime.dispose();
  await delay(70);
  assert.equal(released, true);
  assert.equal(fired, false);
});
test("cancellation cleans up an IPC-style callback even if a reply never arrives", async () => {
  const runtime = new WorkflowRuntime();
  let cleaned = false;
  const controller = new AbortController();
  const pending = runtime.run(
    Effect.callback(() =>
      Effect.sync(() => {
        cleaned = true;
      })
    ),
    controller.signal
  );
  controller.abort();
  await assert.rejects(pending);
  assert.equal(cleaned, true);
  await runtime.dispose();
});
