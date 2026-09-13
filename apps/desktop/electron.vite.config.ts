import { randomUUID } from "node:crypto";
import { resolve } from "node:path";

import react from "@vitejs/plugin-react";
import { defineConfig } from "electron-vite";

const shared = {
  "@worship-badi/contracts": resolve("../../packages/contracts/src/index.ts"),
  "@worship-badi/db-local": resolve("../../packages/db-local/src/index.ts"),
  "@worship-badi/domain": resolve("../../packages/domain/src/index.ts"),
};
const nonce = randomUUID();
export default defineConfig(({ command }) => ({
  main: {
    build: {
      externalizeDeps: false,
      rollupOptions: {
        external: ["electron", "better-sqlite3"],
        input: {
          database: resolve("src/utility/database.ts"),
          index: resolve("src/main/index.ts"),
        },
      },
    },
    resolve: { alias: shared },
  },
  preload: {
    build: {
      externalizeDeps: false,
      rollupOptions: {
        external: ["electron"],
        input: resolve("src/preload/index.ts"),
      },
    },
    resolve: { alias: shared },
  },
  renderer: {
    build: {
      minify: true,
      rollupOptions: {
        input: resolve("src/operator/index.html"),
        output: {
          manualChunks(id) {
            if (
              id.includes("/node_modules/effect/") ||
              id.includes("/node_modules/zod/")
            ) {
              return "workflow-validation";
            }
          },
        },
      },
    },
    html: command === "serve" ? { cspNonce: nonce } : {},
    plugins: [
      react(),
      {
        name: "operator-csp",
        transformIndexHtml(html) {
          if (command === "serve") {
            return html
              .replace(
                "script-src 'self'",
                `script-src 'self' 'nonce-${nonce}'`
              )
              .replace("style-src 'self'", `style-src 'self' 'nonce-${nonce}'`)
              .replace(
                "connect-src 'none'",
                "connect-src 'self' ws://localhost:* ws://127.0.0.1:*"
              );
          }
          return html;
        },
      },
    ],
    resolve: { alias: shared },
    root: "src/operator",
  },
}));
