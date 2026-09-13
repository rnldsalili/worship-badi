import type { SettingsBridge, SongsBridge } from "@worship-badi/contracts";

declare global {
  interface Window {
    settings: SettingsBridge;
    songs: SongsBridge;
  }
}
