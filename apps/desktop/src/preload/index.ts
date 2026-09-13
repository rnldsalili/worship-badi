import { channels } from "@worship-badi/contracts";
import type { SettingsBridge } from "@worship-badi/contracts";
import { contextBridge, ipcRenderer } from "electron";

let closeCallback: ((requestId: string) => void) | undefined;
ipcRenderer.on(channels.closeRequested, (_event, requestId: string) => {
  if (closeCallback) {
    closeCallback(requestId);
  } else {
    // No editable form has mounted yet.
    ipcRenderer.send(channels.closeComplete, { requestId, saved: true });
  }
});
const bridge: SettingsBridge = {
  completeClose: (input) => ipcRenderer.send(channels.closeComplete, input),
  onCloseRequested: (callback) => {
    closeCallback = callback;
    return () => {
      closeCallback = undefined;
    };
  },
  read: () => ipcRenderer.invoke(channels.read),
  updateLibraryName: (input) => ipcRenderer.invoke(channels.update, input),
};
contextBridge.exposeInMainWorld("settings", bridge);
