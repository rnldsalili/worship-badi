import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { Effect } from "effect";

import { PreferencesService } from "../main/preferences";

test("theme defaults to light and a committed preference survives reopening", async () => {
  const dir = await mkdtemp(join(tmpdir(), "badi-theme-"));
  try {
    const service = new PreferencesService(dir);
    assert.equal(await Effect.runPromise(service.read()), "light");
    assert.deepEqual(await Effect.runPromise(service.set({ theme: "dark" })), {
      ok: true,
      value: { theme: "dark" },
    });
    assert.equal(
      await Effect.runPromise(new PreferencesService(dir).read()),
      "dark"
    );
  } finally {
    await rm(dir, { force: true, recursive: true });
  }
});
test("a preference write failure is visible and does not become a successful toggle", async () => {
  const dir = await mkdtemp(join(tmpdir(), "badi-theme-fail-"));
  try {
    await mkdir(join(dir, "preferences.json"));
    const result = await Effect.runPromise(
      new PreferencesService(dir).set({ theme: "dark" })
    );
    assert.equal(result.ok, false);
  } finally {
    await rm(dir, { force: true, recursive: true });
  }
});
