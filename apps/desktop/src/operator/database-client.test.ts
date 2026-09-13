import assert from "node:assert/strict";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";

import { DatabaseClient } from "../main/database-client";
import type { WorkerPort } from "../main/database-client";

test("timeouts wait for process exit before a replacement accepts requests", async () => {
  // oxlint-disable-next-line unicorn/consistent-function-scoping
  let exit = () => {};
  let count = 0;
  let killed = false;
  const factory = (): WorkerPort => {
    count += 1;
    return {
      send: () => {},
      onMessage: () => () => {},
      onExit: (callback) => {
        exit = callback;
        return () => {};
      },
      kill: () => {
        killed = true;
      },
    };
  };
  const client = new DatabaseClient("", "", "", factory, 20);
  const pending = client.request({ method: "read" });
  await delay(40);
  assert.equal(killed, true);
  const next = client.request({ method: "read" });
  await delay(5);
  assert.equal(count, 1);
  exit();
  const failed = await pending;
  assert.equal(failed.ok, false);
  await delay(5);
  assert.equal(count, 2);
  exit();
  const failedNext = await next;
  assert.equal(failedNext.ok, false);
  await client.stop();
});

test("normal disposal requests graceful utility shutdown before killing the process", async () => {
  // oxlint-disable-next-line unicorn/consistent-function-scoping
  let emitMessage: (value: unknown) => void = () => {};
  // oxlint-disable-next-line unicorn/consistent-function-scoping
  let emitExit = () => {};
  let graceful = false;
  let killed = false;
  const client = new DatabaseClient("", "", "", () => ({
    onMessage: (callback) => {
      emitMessage = callback;
      return () => {};
    },
    onExit: (callback) => {
      emitExit = callback;
      return () => {};
    },
    send: (input) => {
      if ((input as { type?: string }).type === "shutdown") {
        graceful = true;
        queueMicrotask(emitExit);
      } else {
        queueMicrotask(() =>
          emitMessage({
            id: (input as { id: number }).id,
            result: { ok: true, value: { libraryId: "lib", name: "Library" } },
          })
        );
      }
    },
    kill: () => {
      killed = true;
      queueMicrotask(emitExit);
    },
  }));
  await client.request({ method: "read" });
  await client.stop();
  assert.equal(graceful, true);
  assert.equal(killed, false);
});
