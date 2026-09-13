import { defineConfig } from "oxlint";
import core from "ultracite/oxlint/core";
import react from "ultracite/oxlint/react";

export default defineConfig({
  extends: [core, react],
  ignorePatterns: [
    ".agents/**",
    ".claude/**",
    ".codex/**",
    ".impeccable/**",
    "**/out/**",
    "**/dist/**",
    "test-results/**",
    "playwright-report/**",
  ],
  overrides: [
    {
      files: [
        "apps/desktop/src/main/**",
        "apps/desktop/src/preload/**",
        "apps/desktop/src/utility/**",
      ],
      rules: {
        // Electron bundles these entrypoints as CommonJS; its ports are not DOM windows.
        "unicorn/prefer-module": "off",
        "unicorn/require-post-message-target-origin": "off",
      },
    },
    { files: ["**/*.test.ts"], rules: { "require-await": "off" } },
  ],
  rules: {
    // Named declarations make Electron lifecycle and repository boundaries easier to scan.
    "func-style": "off",
    // Keep related contract/config fields together and allow focused Node named imports.
    "sort-keys": "off",
    "unicorn/import-style": "off",
    "promise/prefer-await-to-then": "off",
    "react/function-component-definition": "off",
    // Event subscriptions and process message ports are callback APIs.
    "promise/prefer-await-to-callbacks": "off",
    "promise/no-callback-in-promise": "off",
    "promise/avoid-new": "off",
    "typescript/parameter-properties": "off",
  },
});
