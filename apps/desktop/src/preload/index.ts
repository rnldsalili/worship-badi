import {
  channels,
  songChannels,
  ResponseSchemas,
  AppearanceResultSchema,
  CloseCompleteSchema,
} from "@worship-badi/contracts";
import type {
  SettingsBridge,
  SongsBridge,
  AppearanceBridge,
} from "@worship-badi/contracts";
import { ThemeSchema } from "@worship-badi/domain";
import { contextBridge, ipcRenderer } from "electron";

let closeCallback: ((requestId: string) => void) | undefined;
ipcRenderer.on(channels.closeRequested, (_event, requestId: unknown) => {
  const parsed = CloseCompleteSchema.shape.requestId.safeParse(requestId);
  if (!parsed.success) {
    return;
  }
  if (closeCallback) {
    closeCallback(parsed.data);
  } else {
    ipcRenderer.send(channels.closeComplete, {
      requestId: parsed.data,
      saved: true,
    });
  }
});
const bridge: SettingsBridge = {
  read: async () =>
    ResponseSchemas.read.parse(await ipcRenderer.invoke(channels.read)),
  updateLibraryName: async (input) =>
    ResponseSchemas.update.parse(
      await ipcRenderer.invoke(channels.update, input)
    ),
  onCloseRequested: (callback) => {
    closeCallback = callback;
    return () => {
      closeCallback = undefined;
    };
  },
  completeClose: (input) =>
    ipcRenderer.send(channels.closeComplete, CloseCompleteSchema.parse(input)),
};
const songs: SongsBridge = {
  list: async (input) =>
    ResponseSchemas["songs.list"].parse(
      await ipcRenderer.invoke(songChannels.list, input)
    ),
  get: async (input) =>
    ResponseSchemas["songs.get"].parse(
      await ipcRenderer.invoke(songChannels.get, input)
    ),
  save: async (input) =>
    ResponseSchemas["songs.save"].parse(
      await ipcRenderer.invoke(songChannels.save, input)
    ),
};
const argument = process.argv
  .find((value) => value.startsWith("--badi-theme="))
  ?.slice("--badi-theme=".length);
const parsedTheme = ThemeSchema.safeParse(argument);
const appearance: AppearanceBridge = {
  initialTheme: parsedTheme.success ? parsedTheme.data : "light",
  set: async (input) =>
    AppearanceResultSchema.parse(
      await ipcRenderer.invoke(channels.appearance, input)
    ),
  ready: () => ipcRenderer.send(channels.ready, { ready: true }),
};
contextBridge.exposeInMainWorld("settings", bridge);
contextBridge.exposeInMainWorld("songs", songs);
contextBridge.exposeInMainWorld("appearance", appearance);
