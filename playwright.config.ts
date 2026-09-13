import { defineConfig } from "@playwright/test";

export default defineConfig({
  reporter: "list",
  testDir: "./apps/desktop/tests",
  timeout: 30_000,
  use: { trace: "retain-on-failure" },
  workers: 1,
});
