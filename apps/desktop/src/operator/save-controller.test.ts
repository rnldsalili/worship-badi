import assert from "node:assert/strict";
import { test } from "node:test";
import {
  setTimeout as delay,
  setImmediate as immediate,
} from "node:timers/promises";

import type { Result } from "@worship-badi/contracts";
import type { LibrarySettings } from "@worship-badi/domain";

import { SaveController } from "./save-controller";

const settings = (name: string) => ({ libraryId: "library-1", name });
test("serializes saves and never reports a newer draft as saved by an older response", async () => {
  const pending: ((value: Result<LibrarySettings>) => void)[] = [];
  const controller = new SaveController(
    settings("My Library"),
    () =>
      new Promise((resolve) => {
        pending.push(resolve);
      })
  );
  controller.edit("First");
  const saving = controller.flush();
  controller.edit("Latest");
  assert.equal(pending.length, 1);
  pending.shift()?.({ ok: true, value: settings("First") });
  await immediate();
  assert.equal(controller.getSnapshot().draft, "Latest");
  assert.equal(controller.getSnapshot().status, "saving");
  pending.shift()?.({ ok: true, value: settings("Latest") });
  assert.equal(await saving, true);
  assert.equal(controller.getSnapshot().status, "saved");
  assert.equal(controller.getSnapshot().draft, "Latest");
  controller.dispose();
});

test("retains a failed draft, blocks close flush, then retries the latest text", async () => {
  let fail = true;
  const controller = new SaveController(
    settings("My Library"),
    async ({ name }) =>
      fail
        ? { error: { code: "STORAGE", message: "Unavailable" }, ok: false }
        : { ok: true, value: settings(name.trim()) }
  );
  controller.edit("  Retry me  ");
  assert.equal(await controller.flush(), false);
  assert.equal(controller.getSnapshot().draft, "  Retry me  ");
  assert.equal(controller.getSnapshot().status, "error");
  fail = false;
  assert.equal(await controller.flush(), true);
  assert.equal(controller.getSnapshot().draft, "Retry me");
  assert.equal(controller.getSnapshot().status, "saved");
  controller.dispose();
});

test("blank drafts remain visible and cannot close as saved", async () => {
  const controller = new SaveController(settings("My Library"), async () => {
    throw new Error("should not save");
  });
  controller.edit("   ");
  assert.equal(await controller.flush(), false);
  assert.equal(controller.getSnapshot().draft, "   ");
  assert.equal(controller.getSnapshot().status, "error");
  controller.dispose();
});

test("autosave waits for the debounce and commits without an explicit flush", async () => {
  const controller = new SaveController(
    settings("My Library"),
    async ({ name }) => ({
      ok: true,
      value: settings(name),
    })
  );
  controller.edit("Automatic");
  assert.equal(controller.getSnapshot().status, "saving");
  await delay(150);
  assert.equal(controller.getSnapshot().status, "saving");
  await delay(220);
  assert.equal(controller.getSnapshot().status, "saved");
  controller.dispose();
});

test("an uncertain write is retried even when the draft returns to the last acknowledged name", async () => {
  let stored = "My Library";
  let loseReply = true;
  const controller = new SaveController(settings(stored), async ({ name }) => {
    stored = name;
    if (loseReply) {
      loseReply = false;
      throw new Error("Reply lost after commit");
    }
    return { ok: true, value: settings(name) };
  });
  controller.edit("Committed without reply");
  assert.equal(await controller.flush(), false);
  controller.edit("My Library");
  assert.equal(await controller.flush(), true);
  assert.equal(stored, "My Library");
  controller.dispose();
});
