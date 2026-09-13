import { execFileSync } from "node:child_process";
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
test("create, reorder, search and reopen a multi-slide song offline", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-song-ui-"));
  let app = await launch(profile);
  try {
    let page = await app.firstWindow();
    await page.context().setOffline(true);
    await page.getByRole("button", { name: "New song", exact: true }).click();
    await page.getByLabel("Song title", { exact: true }).fill("Manual Song");
    await page.getByLabel("Verse 1 slide 1", { exact: true }).fill("Alpha");
    await page.getByRole("button", { name: "Add slide to Verse 1" }).click();
    await page.getByLabel("Verse 1 slide 2", { exact: true }).fill("Beta");
    await page.getByRole("button", { name: "Move Verse 1 slide 2 up" }).click();
    await expect(
      page.getByLabel("Verse 1 slide 1", { exact: true })
    ).toHaveValue("Beta");
    await page
      .getByRole("button", { name: "Add section", exact: true })
      .click();
    await page.getByLabel("Section 2 name").fill("Chorus");
    await page.getByLabel("Chorus slide 1", { exact: true }).fill("Gamma 敬拜");
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await page.getByLabel("Search songs").fill("gamma");
    await expect(
      page.getByRole("button", { name: "Open Manual Song", exact: true })
    ).toBeVisible();
    await page.getByLabel("Search songs").fill("not found");
    await expect(page.getByText("No matching songs")).toBeVisible();
    await page.getByLabel("Search songs").fill("");
    await expect(
      page.getByRole("button", { name: "Open Manual Song", exact: true })
    ).toBeVisible();
    await page
      .getByLabel("Song title", { exact: true })
      .scrollIntoViewIfNeeded();
    await page.screenshot({ path: "test-results/songs-desktop.png" });
    await app.close();
    app = await launch(profile);
    page = await app.firstWindow();
    await page.context().setOffline(true);
    await page
      .getByRole("button", { name: "Open Manual Song", exact: true })
      .click();
    await expect(
      page.getByLabel("Verse 1 slide 1", { exact: true })
    ).toHaveValue("Beta");
    await expect(
      page.getByLabel("Verse 1 slide 2", { exact: true })
    ).toHaveValue("Alpha");
    await expect(
      page.getByLabel("Chorus slide 1", { exact: true })
    ).toHaveValue("Gamma 敬拜");
    // Navigation must flush the most recent edit before the debounce expires.
    await page.getByLabel("Song title", { exact: true }).fill("Newest title");
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await expect(
      page.getByLabel("Library name", { exact: true })
    ).toBeVisible();
    await page.getByRole("button", { name: "Songs", exact: true }).click();
    await page
      .getByRole("button", { name: "Open Newest title", exact: true })
      .click();
    await expect(page.getByLabel("Song title", { exact: true })).toHaveValue(
      "Newest title"
    );
    await page.setViewportSize({ width: 640, height: 480 });
    await page.screenshot({
      path: "test-results/songs-small.png",
      fullPage: true,
    });
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
  }
});
test("a failed song write blocks switching and close, retains the draft, and retries", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-song-failure-"));
  const app = await launch(profile);
  try {
    const page = await app.firstWindow();
    await page.getByRole("button", { name: "New song", exact: true }).click();
    await page.getByLabel("Song title", { exact: true }).fill("Original song");
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    execFileSync(process.execPath, [
      "scripts/storage-fault.mjs",
      profile,
      "fail",
    ]);
    await page.getByLabel("Song title", { exact: true }).fill("Retained draft");
    await page
      .getByRole("button", { name: "Library settings", exact: true })
      .click();
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Not saved");
    await expect(page.getByLabel("Song title", { exact: true })).toHaveValue(
      "Retained draft"
    );
    await app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0]?.close()
    );
    await expect(
      page.getByRole("button", { name: "Retry song save" })
    ).toBeEnabled();
    execFileSync(process.execPath, [
      "scripts/storage-fault.mjs",
      profile,
      "recover",
    ]);
    await page.getByRole("button", { name: "Retry song save" }).click();
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await page.getByLabel("Song title", { exact: true }).fill(" ");
    await page.getByRole("button", { name: "Songs", exact: true }).click();
    await expect(page.getByLabel("Song title", { exact: true })).toHaveValue(
      " "
    );
    await page.getByLabel("Song title", { exact: true }).fill("Recovered song");
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
  }
});

test("a revision conflict preserves both versions when saving the local draft as a new song", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-song-conflict-"));
  const app = await launch(profile);
  try {
    const page = await app.firstWindow();
    await page.getByRole("button", { name: "New song", exact: true }).click();
    await page.getByLabel("Song title", { exact: true }).fill("Original");
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await page.evaluate(async () => {
      const list = await window.songs.list({ query: "" });
      if (!list.ok || !list.value[0]) {
        throw new Error("Song missing");
      }
      const record = await window.songs.get({ id: list.value[0].id });
      if (!record.ok) {
        throw new Error("Song missing");
      }
      const result = await window.songs.save({
        song: { ...record.value, title: "Changed elsewhere" },
        expectedRevision: record.value.revision,
      });
      if (!result.ok) {
        throw new Error("Concurrent save failed");
      }
    });
    await page.getByLabel("Song title", { exact: true }).fill("My local draft");
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Not saved");
    await page
      .getByRole("button", { name: "Save as new song", exact: true })
      .click();
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await expect(
      page.getByRole("button", { name: "Open Changed elsewhere", exact: true })
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Open My local draft", exact: true })
    ).toBeVisible();
    await page
      .getByRole("button", { name: "Open Changed elsewhere", exact: true })
      .click();
    await expect(page.getByLabel("Song title", { exact: true })).toHaveValue(
      "Changed elsewhere"
    );
  } finally {
    await app.close();
    await rm(profile, { force: true, recursive: true });
  }
});
