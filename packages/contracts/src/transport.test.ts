import assert from "node:assert/strict";
import { test } from "node:test";

import {
  AppearanceSchema,
  CloseCompleteSchema,
  DatabaseRequestSchema,
  ResponseSchemas,
} from "./index";

test("Zod rejects unknown request fields and invalid close/appearance payloads", () => {
  assert.equal(
    DatabaseRequestSchema.safeParse({ id: 1, method: "read", sql: "SELECT 1" })
      .success,
    false
  );
  assert.equal(
    CloseCompleteSchema.safeParse({ requestId: "close", saved: "yes" }).success,
    false
  );
  assert.equal(AppearanceSchema.safeParse({ theme: "system" }).success, false);
  assert.equal(
    AppearanceSchema.safeParse({ theme: "light", path: "/tmp" }).success,
    false
  );
});
test("response schemas reject a valid result for the wrong operation and unexpected fields", () => {
  const settings = { ok: true, value: { libraryId: "lib", name: "Library" } };
  assert.equal(ResponseSchemas.read.safeParse(settings).success, true);
  assert.equal(ResponseSchemas["songs.get"].safeParse(settings).success, false);
  assert.equal(
    ResponseSchemas.read.safeParse({ ...settings, debug: true }).success,
    false
  );
});
