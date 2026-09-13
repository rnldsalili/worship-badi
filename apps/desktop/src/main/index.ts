import { randomUUID } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

import {
  channels,
  failure,
  isOperatorSender,
  parseLibraryName,
} from "@worship-badi/contracts";
import { app, BrowserWindow, dialog, ipcMain, Menu, session } from "electron";
import type { IpcMainEvent, IpcMainInvokeEvent } from "electron";

import { DatabaseClient } from "./database-client";
import { registerSongHandlers } from "./song-handlers";

app.setName("Worship Badi");
const profileIndex = process.argv.indexOf("--profile");
if (profileIndex !== -1) {
  const profile = process.argv[profileIndex + 1];
  if (!profile || profile.startsWith("--")) {
    throw new Error("--profile requires a directory.");
  }
  const directory = resolve(profile);
  mkdirSync(directory, { recursive: true });
  app.setPath("userData", directory);
}
if (app.requestSingleInstanceLock()) {
  void app.whenReady().then(() => {
    const database = new DatabaseClient(
      join(__dirname, "database.js"),
      join(app.getPath("userData"), "library.sqlite"),
      app.isPackaged
        ? join(process.resourcesPath, "migrations")
        : resolve(app.getAppPath(), "../../packages/db-local/migrations")
    );
    const operatorUrl =
      !app.isPackaged && process.env.ELECTRON_RENDERER_URL
        ? `${process.env.ELECTRON_RENDERER_URL}/`
        : pathToFileURL(join(__dirname, "../renderer/index.html")).href;
    let operator: BrowserWindow | undefined;
    let closeRequest: string | undefined;
    let closeTimer: ReturnType<typeof setTimeout> | undefined;
    let allowClose = false;
    let rendererReady = false;
    const authorized = (event: IpcMainEvent | IpcMainInvokeEvent): boolean =>
      !!operator &&
      !operator.isDestroyed() &&
      isOperatorSender(
        {
          webContentsId: event.sender.id,
          isMainFrame: event.senderFrame === event.sender.mainFrame,
          url: event.senderFrame?.url ?? "",
        },
        operator.webContents.id,
        operatorUrl
      );

    registerSongHandlers(database, authorized);

    ipcMain.handle(channels.read, (event, ...args: unknown[]) => {
      if (!authorized(event)) {
        return failure(
          "UNAUTHORIZED",
          "This window cannot access library settings."
        );
      }
      if (args.length > 0) {
        return failure("VALIDATION", "Reading settings takes no arguments.");
      }
      return database.request({ method: "read" });
    });
    ipcMain.handle(
      channels.update,
      (event, input: unknown, ...extra: unknown[]) => {
        if (!authorized(event)) {
          return failure(
            "UNAUTHORIZED",
            "This window cannot change library settings."
          );
        }
        const name = parseLibraryName(input);
        if (name === null || extra.length > 0) {
          return failure("VALIDATION", "Enter a library name.");
        }
        return database.request({ method: "update", input: { name } });
      }
    );
    ipcMain.on(channels.closeComplete, (event, input: unknown) => {
      if (!authorized(event) || typeof input !== "object" || input === null) {
        return;
      }
      const response = input as Record<string, unknown>;
      if (
        !closeRequest ||
        response.requestId !== closeRequest ||
        typeof response.saved !== "boolean"
      ) {
        return;
      }
      clearTimeout(closeTimer);
      closeRequest = undefined;
      if (response.saved) {
        allowClose = true;
        operator?.close();
      }
    });

    session.defaultSession.setPermissionRequestHandler(
      (_contents, _permission, callback) => callback(false)
    );
    session.defaultSession.setPermissionCheckHandler(() => false);
    Menu.setApplicationMenu(
      Menu.buildFromTemplate([
        ...(process.platform === "darwin"
          ? [
              {
                label: "Worship Badi",
                submenu: [
                  { role: "about" as const },
                  { type: "separator" as const },
                  { role: "quit" as const },
                ],
              },
            ]
          : []),
        {
          label: "Edit",
          submenu: [
            { role: "undo" },
            { role: "redo" },
            { type: "separator" },
            { role: "cut" },
            { role: "copy" },
            { role: "paste" },
            { role: "selectAll" },
          ],
        },
        { label: "Window", submenu: [{ role: "minimize" }, { role: "close" }] },
      ])
    );

    const createOperator = (): void => {
      allowClose = false;
      rendererReady = false;
      operator = new BrowserWindow({
        width: 960,
        height: 680,
        minWidth: 640,
        minHeight: 480,
        title: "Worship Badi",
        backgroundColor: "#181b1a",
        show: false,
        webPreferences: {
          preload: join(__dirname, "../preload/index.js"),
          sandbox: true,
          contextIsolation: true,
          nodeIntegration: false,
          webSecurity: true,
        },
      });
      operator.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
      operator.webContents.on("will-navigate", (event) =>
        event.preventDefault()
      );
      operator.webContents.on("will-attach-webview", (event) =>
        event.preventDefault()
      );
      operator.webContents.on("did-finish-load", () => {
        rendererReady = true;
      });
      operator.once("ready-to-show", () => operator?.show());
      operator.on("close", (event) => {
        if (allowClose || !rendererReady) {
          return;
        }
        event.preventDefault();
        if (closeRequest) {
          return;
        }
        closeRequest = randomUUID();
        operator?.webContents.send(channels.closeRequested, closeRequest);
        closeTimer = setTimeout(() => {
          closeRequest = undefined;
          if (operator && !operator.isDestroyed()) {
            void dialog.showMessageBox(operator, {
              type: "error",
              message: "The window could not confirm your changes were saved.",
              detail:
                "The app has stayed open to protect your draft. Try closing it again when it responds.",
              buttons: ["Keep open"],
            });
          }
        }, 20_000);
      });
      operator.on("closed", () => {
        clearTimeout(closeTimer);
        closeRequest = undefined;
        operator = undefined;
      });
      void operator.loadURL(operatorUrl);
    };
    createOperator();
    app.on("activate", () => {
      if (!operator) {
        createOperator();
      }
    });
    app.on("second-instance", () => {
      operator?.show();
      operator?.focus();
    });
    app.on("window-all-closed", () => app.quit());
    app.on("will-quit", () => database.stop());
  });
} else {
  app.quit();
}
