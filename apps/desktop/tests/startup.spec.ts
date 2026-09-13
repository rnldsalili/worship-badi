import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { _electron as electron, expect, test } from "@playwright/test";

const launch = (profile: string) =>
  electron.launch({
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

test("the single-library app exposes no rename UI or renderer rename operation", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-single-library-"));
  const app = await launch(profile);
  try {
    const page = await app.firstWindow();
    await expect(
      page.getByRole("button", { name: "New song", exact: true })
    ).toBeEnabled();
    await expect(
      page.getByRole("button", { name: "Library settings", exact: true })
    ).toHaveCount(0);
    await expect(page.getByLabel("Library name", { exact: true })).toHaveCount(
      0
    );
    const security = await page.evaluate(() => ({
      keys: Object.keys(window.settings).toSorted(),
      require: typeof (window as unknown as Record<string, unknown>).require,
    }));
    expect(security.keys).toEqual([
      "completeClose",
      "onCloseRequested",
      "read",
    ]);
    expect(security.require).toBe("undefined");
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
  }
});

test("normal close flushes a song and keeps the internal library identity across restart", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-close-"));
  const other = await mkdtemp(join(tmpdir(), "badi-isolated-"));
  let app = await launch(profile);
  try {
    let page = await app.firstWindow();
    await expect(
      page.getByRole("button", { name: "New song", exact: true })
    ).toBeEnabled();
    const original = await page.evaluate(() => window.settings.read());
    await page.getByRole("button", { name: "New song", exact: true }).click();
    await page.getByLabel("Song title", { exact: true }).fill("Close flush");
    const closed = app.waitForEvent("close");
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0]?.close()
    );
    await closed;
    app = await launch(profile);
    page = await app.firstWindow();
    await expect(
      page.getByRole("button", { name: "Open Close flush", exact: true })
    ).toBeVisible();
    expect(await page.evaluate(() => window.settings.read())).toEqual(original);
    await app.close();
    app = await launch(other);
    page = await app.firstWindow();
    await expect(
      page.getByRole("button", { name: "New song", exact: true })
    ).toBeEnabled();
    expect(await page.evaluate(() => window.settings.read())).not.toEqual(
      original
    );
    await expect(
      page.getByRole("button", { name: "Open Close flush", exact: true })
    ).toHaveCount(0);
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
    await rm(other, { recursive: true, force: true });
  }
});

test("another window cannot read the internal library or access songs", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-sender-"));
  const app = await launch(profile);
  try {
    const page = await app.firstWindow();
    await expect(
      page.getByRole("button", { name: "New song", exact: true })
    ).toBeEnabled();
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
            "Promise.all([window.settings.read(), window.songs.list({query: ''}), window.songs.get({id: 'song'}), window.songs.save({})])"
          );
        } finally {
          intruder.destroy();
        }
      }
    );
    expect(denied).toEqual(
      Array.from({ length: 4 }, () =>
        expect.objectContaining({
          ok: false,
          error: expect.objectContaining({ code: "UNAUTHORIZED" }),
        })
      )
    );
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
  }
});
