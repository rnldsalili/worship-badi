import type {
  SettingsBridge,
  SongsBridge,
  AppearanceBridge,
} from "@worship-badi/contracts";

declare global {
  interface Window {
    settings: SettingsBridge;
    songs: SongsBridge;
    appearance: AppearanceBridge;
  }
}
