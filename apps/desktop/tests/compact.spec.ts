/* oxlint-disable no-await-in-loop -- Resize and inspect the same live window sequentially. */
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { _electron as electron, expect, test } from "@playwright/test";

test("compact workspace adapts breakdown and preserves editing in both themes", async () => {
  const profile = await mkdtemp(join(tmpdir(), "badi-compact-"));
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
    await expect(
      page.getByRole("button", { name: "New song", exact: true })
    ).toBeEnabled();
    await expect(
      page.getByRole("button", { name: "Songs", exact: true })
    ).toHaveCount(0);
    await expect(
      page.getByText("No songs yet.", { exact: true })
    ).toBeVisible();
    await expect(
      page.getByRole("heading", { name: "Select a song", exact: true })
    ).toBeVisible();
    await page.screenshot({ path: "test-results/compact-empty.png" });
    await page.getByRole("button", { name: "New song", exact: true }).click();
    const title =
      "A long song title that should remain available in full without widening the library";
    const source = `[Verse 1]\nOne\nTwo\nThree\nFour\nFive\n[Chorus]\n${"Repeated lyric line\n".repeat(
      30
    )}`;
    await page.getByLabel("Song title", { exact: true }).fill(title);
    await page.getByLabel("Lyrics", { exact: true }).fill(source);
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await expect(
      page.getByRole("button", { name: `Open ${title}`, exact: true })
    ).toHaveAttribute("title", title);
    await page.getByLabel("Song title", { exact: true }).focus();
    await page.keyboard.press("Tab");
    await expect(
      page.getByRole("checkbox", { name: "Automatically split slides" })
    ).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(
      page.getByLabel("Lines per slide", { exact: true })
    ).toBeFocused();
    for (const theme of ["light", "dark"]) {
      if (theme === "dark") {
        await page.getByRole("button", { name: "Switch to dark mode" }).click();
      }
      for (const { width, height } of [
        { width: 640, height: 480 },
        { width: 960, height: 680 },
        { width: 1280, height: 800 },
      ]) {
        await page.setViewportSize({ width, height });
        const breakdown = page.getByRole("region", { name: "Slide breakdown" });
        if (width < 1100) {
          await expect(breakdown.locator("details")).not.toHaveAttribute(
            "open",
            ""
          );
          await breakdown.locator("summary").click();
          await expect(breakdown.locator("details")).toHaveAttribute(
            "open",
            ""
          );
          await breakdown.locator("summary").click();
        } else {
          await expect(breakdown.locator("details")).toHaveCount(0);
          await expect(
            breakdown.getByText("Verse 1", { exact: true })
          ).toBeVisible();
          const boxes = await page
            .locator(".lyrics-panel, .slide-breakdown")
            .evaluateAll((elements) =>
              elements.map((element) => {
                const rect = element.getBoundingClientRect();
                return { left: rect.left, right: rect.right };
              })
            );
          const [lyrics, slides] = boxes;
          if (!lyrics || !slides) {
            throw new Error("Editor panes missing");
          }
          expect(slides.left).toBeGreaterThanOrEqual(lyrics.right);
        }
        const geometry = await page.evaluate(() => ({
          documentOverflow:
            document.documentElement.scrollWidth > window.innerWidth,
          panelOverflow: [
            ...document.querySelectorAll(".song-library, .song-detail"),
          ].some((element) => element.scrollWidth > element.clientWidth),
          editorOverflow: (() => {
            const editor = document.querySelector(".song-detail");
            return editor ? editor.scrollHeight > editor.clientHeight : true;
          })(),
          headerHeight: document
            .querySelector(".app-header")
            ?.getBoundingClientRect().height,
          lyricHeight:
            document.querySelector("#lyrics-source")?.getBoundingClientRect()
              .height ?? 0,
        }));
        expect(geometry.documentOverflow).toBe(false);
        expect(geometry.panelOverflow).toBe(false);
        expect(geometry.editorOverflow).toBe(false);
        expect(geometry.headerHeight).toBe(44);
        expect(geometry.lyricHeight).toBeGreaterThanOrEqual(220);
        await page.getByLabel("Lyrics", { exact: true }).evaluate((element) => {
          element.scrollTop = 0;
        });
        await page.screenshot({
          path: `test-results/compact-${theme}-${width}.png`,
        });
      }
    }
    await page.getByLabel("Song title", { exact: true }).fill(" ");
    await page.getByRole("button", { name: "New song", exact: true }).click();
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Not saved");
    await expect(
      page.getByRole("button", { name: "Retry song save" })
    ).toBeVisible();
    await page.getByLabel("Song title", { exact: true }).fill("Recovered");
    await expect(
      page.getByRole("status", { name: "Song save status" })
    ).toHaveText("Saved");
    await expect(page.getByLabel("Lyrics", { exact: true })).toHaveValue(
      source
    );
  } finally {
    await app.close();
    await rm(profile, { recursive: true, force: true });
  }
});
