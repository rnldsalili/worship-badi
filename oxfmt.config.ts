import { defineConfig } from "oxfmt";
import ultracite from "ultracite/oxfmt";

export default defineConfig({
  ...ultracite,
  ignorePatterns: [
    ...(ultracite.ignorePatterns ?? []),
    ".agents/**",
    ".claude/**",
    ".codex/**",
    ".impeccable/**",
    "**/out/**",
    "**/dist/**",
    "test-results/**",
    "playwright-report/**",
    "bun.lock",
  ],
});
