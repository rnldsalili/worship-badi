import type { SettingsBridge } from "@worship-badi/contracts";

declare global {
  interface Window {
    settings: SettingsBridge;
  }
}
