import { randomUUID } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

import {
  CloseCompleteSchema,
  ReadySchema,
  EmptyArgumentsSchema,
  channels,
  failure,
  isOperatorSender,
  parseLibraryName,
} from "@worship-badi/contracts";
import { Effect } from "effect";
import type { Fiber } from "effect";
import {
  app,
  BrowserWindow,
  dialog,
  ipcMain,
  Menu,
  nativeTheme,
  session,
} from "electron";
import type { IpcMainEvent, IpcMainInvokeEvent } from "electron";

import { WorkflowRuntime } from "../shared/workflows";
import { DatabaseClient } from "./database-client";
import { PreferencesService } from "./preferences";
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
  void app.whenReady().then(async () => {
    const runtime = new WorkflowRuntime();
    const preferences = new PreferencesService(app.getPath("userData"));
    let theme = await runtime.run(preferences.read());
    nativeTheme.themeSource = theme;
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
    let closeTimer: Fiber.Fiber<void> | undefined;
    let allowClose = false;
    let rendererReady = false;
    let themedReady = false;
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
    ipcMain.handle(channels.appearance, async (event, input: unknown) => {
      if (!authorized(event)) {
        return failure("UNAUTHORIZED", "This window cannot change appearance.");
      }
      const result = await runtime.run(preferences.set(input));
      if (result.ok) {
        ({ theme } = result.value);
        nativeTheme.themeSource = theme;
        operator?.setBackgroundColor(theme === "light" ? "#f7f8f5" : "#181b1a");
      }
      return result;
    });
    ipcMain.on(channels.ready, (event, input: unknown) => {
      if (authorized(event) && ReadySchema.safeParse(input).success) {
        themedReady = true;
        operator?.show();
      }
    });

    ipcMain.handle(channels.read, (event, ...args: unknown[]) => {
      if (!authorized(event)) {
        return failure(
          "UNAUTHORIZED",
          "This window cannot access library settings."
        );
      }
      if (!EmptyArgumentsSchema.safeParse(args).success) {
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
        if (name === null || !EmptyArgumentsSchema.safeParse(extra).success) {
          return failure("VALIDATION", "Enter a library name.");
        }
        return database.request({ method: "update", input: { name } });
      }
    );
    ipcMain.on(channels.closeComplete, (event, input: unknown) => {
      if (!authorized(event)) {
        return;
      }
      const parsed = CloseCompleteSchema.safeParse(input);
      if (
        !parsed.success ||
        !closeRequest ||
        parsed.data.requestId !== closeRequest
      ) {
        return;
      }
      const response = parsed.data;
      runtime.cancel(closeTimer);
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
      themedReady = false;
      operator = new BrowserWindow({
        width: 960,
        height: 680,
        minWidth: 640,
        minHeight: 480,
        title: "Worship Badi",
        backgroundColor: theme === "light" ? "#f7f8f5" : "#181b1a",
        show: false,
        webPreferences: {
          preload: join(__dirname, "../preload/index.js"),
          additionalArguments: [`--badi-theme=${theme}`],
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
        closeTimer = runtime.fork(
          Effect.sleep(20_000).pipe(
            Effect.tap(() =>
              Effect.sync(() => {
                closeRequest = undefined;
                if (operator && !operator.isDestroyed()) {
                  void dialog.showMessageBox(operator, {
                    type: "error",
                    message:
                      "The window could not confirm your changes were saved.",
                    detail:
                      "The app has stayed open to protect your draft. Try closing it again when it responds.",
                    buttons: ["Keep open"],
                  });
                }
              })
            )
          )
        );
      });
      operator.on("closed", () => {
        runtime.cancel(closeTimer);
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
      if (themedReady) {
        operator?.show();
        operator?.focus();
      }
    });
    app.on("window-all-closed", () => app.quit());
    let disposed = false;
    app.on("will-quit", (event) => {
      if (disposed) {
        return;
      }
      event.preventDefault();
      disposed = true;
      void Promise.all([database.stop(), runtime.dispose()]).finally(() =>
        app.quit()
      );
    });
  });
} else {
  app.quit();
}
