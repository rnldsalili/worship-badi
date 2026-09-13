import { execFileSync } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { _electron as electron, expect, test } from "@playwright/test";

test("offline library edits persist across app restart and profiles stay isolated", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-ui-"));
  const other = await mkdtemp(join(tmpdir(), "badi-other-"));
  // oxlint-disable-next-line unicorn/consistent-function-scoping
  const launch = (directory: string) =>
    electron.launch({
      ...(process.env.BADI_EXECUTABLE
        ? { executablePath: process.env.BADI_EXECUTABLE }
        : {}),
      args: [
        ...(process.env.BADI_EXECUTABLE ? [] : [resolve("apps/desktop")]),
        "--profile",
        directory,
      ],
      env: { ...process.env, ELECTRON_RUN_AS_NODE: "" },
    });
  try {
    let app = await launch(profile);
    let page = await app.firstWindow();
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await page.context().setOffline(true);
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "My Library"
    );
    await page
      .getByLabel("Library name", { exact: true })
      .fill("  Grace  敬拜  ");
    await expect(page.getByRole("status")).toHaveText("Saved");
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "Grace  敬拜"
    );
    await page.screenshot({ path: "test-results/settings-desktop.png" });
    await app.close();
    app = await launch(profile);
    page = await app.firstWindow();
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await page.context().setOffline(true);
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "Grace  敬拜"
    );
    // Normal window close must flush even before the 300ms debounce.
    await page.getByLabel("Library name", { exact: true }).fill("Close flush");
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0]?.close()
    );
    await app.waitForEvent("close");
    app = await launch(profile);
    page = await app.firstWindow();
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "Close flush"
    );
    await app.close();
    app = await launch(other);
    page = await app.firstWindow();
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "My Library"
    );
    await app.close();
  } finally {
    await rm(profile, { force: true, recursive: true });
    await rm(other, { force: true, recursive: true });
  }
});

test("invalid drafts block normal close; narrow IPC rejects malformed input", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-validation-"));
  const app = await electron.launch({
    ...(process.env.BADI_EXECUTABLE
      ? { executablePath: process.env.BADI_EXECUTABLE }
      : {}),
    args: [
      ...(process.env.BADI_EXECUTABLE ? [] : [resolve("apps/desktop")]),
      "--profile",
      profile,
    ],
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "" },
  });
  try {
    const page = await app.firstWindow();
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "My Library"
    );
    const result = await page.evaluate(() =>
      window.settings.updateLibraryName({ name: "" })
    );
    expect(result).toMatchObject({ error: { code: "VALIDATION" }, ok: false });
    const security = await page.evaluate(() => ({
      keys: Object.keys(window.settings).toSorted(),
      require: typeof (window as unknown as Record<string, unknown>).require,
    }));
    expect(security.require).toBe("undefined");
    expect(security.keys).toEqual([
      "completeClose",
      "onCloseRequested",
      "read",
      "updateLibraryName",
    ]);
    await page.getByLabel("Library name", { exact: true }).fill("   ");
    await expect(page.getByRole("status")).toHaveText("Not saved");
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0]?.close()
    );
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "   "
    );
    await expect(page.getByRole("alert")).toContainText("Enter a library name");
    await page.getByLabel("Library name", { exact: true }).fill("Recovered");
    await page.getByRole("button", { name: "Save now" }).click();
    await expect(page.getByRole("status")).toHaveText("Saved");
    await page.setViewportSize({ height: 480, width: 640 });
    await page.screenshot({ path: "test-results/settings-small.png" });
  } finally {
    await app.close();
    await rm(profile, { force: true, recursive: true });
  }
});

test("a real storage failure retains the draft, blocks closing, and can be retried", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-failure-"));
  const app = await electron.launch({
    ...(process.env.BADI_EXECUTABLE
      ? { executablePath: process.env.BADI_EXECUTABLE }
      : {}),
    args: [
      ...(process.env.BADI_EXECUTABLE ? [] : [resolve("apps/desktop")]),
      "--profile",
      profile,
    ],
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "" },
  });
  try {
    const page = await app.firstWindow();
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "My Library"
    );
    execFileSync(process.execPath, [
      "scripts/storage-fault.mjs",
      profile,
      "fail",
    ]);
    await page
      .getByLabel("Library name", { exact: true })
      .fill("Unsaved draft");
    await expect(page.getByRole("status")).toHaveText("Not saved");
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0]?.close()
    );
    await expect(page.getByRole("button", { name: "Retry" })).toBeEnabled();
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "Unsaved draft"
    );
    const committed = await page.evaluate(() => window.settings.read());
    expect(committed).toMatchObject({
      ok: true,
      value: { name: "My Library" },
    });
    await page.screenshot({ path: "test-results/settings-error.png" });
    execFileSync(process.execPath, [
      "scripts/storage-fault.mjs",
      profile,
      "recover",
    ]);
    await page.getByRole("button", { name: "Retry" }).click();
    await expect(page.getByRole("status")).toHaveText("Saved");
    const recovered = await page.evaluate(() => window.settings.read());
    expect(recovered).toMatchObject({
      ok: true,
      value: { name: "Unsaved draft" },
    });
  } finally {
    await app.close();
    await rm(profile, { force: true, recursive: true });
  }
});

test("a second window using the same preload cannot read or update the operator library", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-sender-"));
  const app = await electron.launch({
    ...(process.env.BADI_EXECUTABLE
      ? { executablePath: process.env.BADI_EXECUTABLE }
      : {}),
    args: [
      ...(process.env.BADI_EXECUTABLE ? [] : [resolve("apps/desktop")]),
      "--profile",
      profile,
    ],
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "" },
  });
  try {
    const page = await app.firstWindow();
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await expect(page.getByLabel("Library name", { exact: true })).toHaveValue(
      "My Library"
    );
    const denied = await app.evaluate(
      async ({ BrowserWindow, app: electronApp }) => {
        const [operator] = BrowserWindow.getAllWindows();
        if (!operator) {
          throw new Error("Operator missing");
        }
        const intruder = new BrowserWindow({
          show: false,
          webPreferences: {
            preload: `${electronApp.getAppPath()}/out/preload/index.js`,
            sandbox: true,
            contextIsolation: true,
            nodeIntegration: false,
          },
        });
        try {
          await intruder.loadURL(operator.webContents.getURL());
          return await intruder.webContents.executeJavaScript(
            "Promise.all([window.settings.read(), window.settings.updateLibraryName({name: 'Intruder'}), window.songs.list({query: ''}), window.songs.get({id: 'song'}), window.songs.save({})])"
          );
        } finally {
          intruder.destroy();
        }
      }
    );
    expect(denied).toEqual([
      expect.objectContaining({
        ok: false,
        error: expect.objectContaining({ code: "UNAUTHORIZED" }),
      }),
      expect.objectContaining({
        ok: false,
        error: expect.objectContaining({ code: "UNAUTHORIZED" }),
      }),
      ...Array.from({ length: 3 }, () =>
        expect.objectContaining({
          ok: false,
          error: expect.objectContaining({ code: "UNAUTHORIZED" }),
        })
      ),
    ]);
    expect(await page.evaluate(() => window.settings.read())).toMatchObject({
      ok: true,
      value: { name: "My Library" },
    });
  } finally {
    await app.close();
    await rm(profile, { force: true, recursive: true });
  }
});
