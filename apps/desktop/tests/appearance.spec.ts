import { mkdtemp, rm, mkdir } from "node:fs/promises";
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
test("light default, theme persistence, exact source and split settings survive restart", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-appearance-"));
  let app = await launch(profile);
  try {
    let page = await app.firstWindow();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
    await page.getByRole("button", { name: "New song", exact: true }).click();
    await page.getByLabel("Song title", { exact: true }).fill("Textbox song");
    const source =
      "[Verse 1]\nOne\nTwo\nThree\nFour\nFive\n--\nSix\n[Chorus]\n  敬拜  ";
    await page.getByLabel("Lyrics", { exact: true }).fill(source);
    await expect(
      page.getByRole("region", { name: "Slide breakdown" })
    ).toContainText("2 sections · 4 slides");
    await page.getByLabel("Lines per slide", { exact: true }).fill("2");
    await expect(
      page.getByRole("region", { name: "Slide breakdown" })
    ).toContainText("2 sections · 5 slides");
    await page.getByRole("status", { name: "Song save status" }).waitFor();
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await expect(page.getByLabel("Lyrics", { exact: true })).toHaveValue(
      source
    );
    await page.screenshot({ path: "test-results/editor-light.png" });
    await page.getByRole("button", { name: "Switch to dark mode" }).click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await expect(page.getByLabel("Song title", { exact: true })).toHaveCSS(
      "background-color",
      "rgb(32, 37, 35)"
    );
    await page.screenshot({ path: "test-results/editor-dark.png" });
    await app.close();
    app = await launch(profile);
    page = await app.firstWindow();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await page
      .getByRole("button", { name: "Open Textbox song", exact: true })
      .click();
    await expect(page.getByLabel("Lyrics", { exact: true })).toHaveValue(
      source
    );
    await expect(
      page.getByLabel("Lines per slide", { exact: true })
    ).toHaveValue("2");
    await page
      .getByRole("checkbox", { name: "Automatically split slides" })
      .uncheck();
    await expect(
      page.getByRole("region", { name: "Slide breakdown" })
    ).toContainText("2 sections · 3 slides");
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await page.setViewportSize({ width: 640, height: 480 });
    await page.screenshot({ path: "test-results/editor-dark-small.png" });
    await page.getByRole("button", { name: "Switch to light mode" }).click();
    await expect(page.getByLabel("Song title", { exact: true })).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)"
    );
    await page.screenshot({ path: "test-results/editor-light-small.png" });
    await expect(page.getByLabel("Lyrics", { exact: true })).toHaveValue(
      source
    );
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
  }
});
test("preference errors are reported without losing the lyric draft", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-appearance-error-"));
  await mkdir(join(profile, "preferences.json"));
  const app = await launch(profile);
  try {
    const page = await app.firstWindow();
    await page.getByRole("button", { name: "New song", exact: true }).click();
    await page.getByLabel("Lyrics", { exact: true }).fill("[Verse]\nMy draft");
    await page.getByRole("button", { name: "Switch to dark mode" }).click();
    await expect(page.getByRole("alert")).toContainText(
      "appearance preference"
    );
    await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
    await expect(page.getByLabel("Lyrics", { exact: true })).toHaveValue(
      "[Verse]\nMy draft"
    );
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
  }
});
