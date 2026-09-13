import assert from "node:assert/strict";
import { test } from "node:test";

import { isOperatorSender, parseLibraryName } from "./index";

test("normalizes surrounding whitespace and retains Unicode and internal spacing", () => {
  assert.equal(
    parseLibraryName({ name: "  Grace  •  敬拜 🙏  " }),
    "Grace  •  敬拜 🙏"
  );
});

test("rejects blank, non-string, and extra payload properties", () => {
  for (const value of [
    null,
    [],
    {},
    { name: "" },
    { name: " \n " },
    { name: 12 },
    { name: "A", sql: "DROP TABLE" },
  ]) {
    assert.equal(parseLibraryName(value), null);
  }
});

test("authorizes only the registered operator top frame at the exact application URL", () => {
  const url = "file:///app/operator/index.html";
  const sender = { isMainFrame: true, url, webContentsId: 7 };
  assert.equal(isOperatorSender(sender, 7, url), true);
  assert.equal(
    isOperatorSender({ ...sender, webContentsId: 8 }, 7, url),
    false
  );
  assert.equal(
    isOperatorSender({ ...sender, isMainFrame: false }, 7, url),
    false
  );
  assert.equal(
    isOperatorSender({ ...sender, url: "https://example.org" }, 7, url),
    false
  );
  assert.equal(
    isOperatorSender({ ...sender, url: `${url}?evil` }, 7, url),
    false
  );
});
