import type { LibrarySettings, Song, SongSummary } from "@worship-badi/domain";

import type { SongSaveInput } from "./songs";

export type ErrorCode =
  | "STALE_REVISION"
  | "NOT_FOUND"
  | "VALIDATION"
  | "STORAGE"
  | "UNAUTHORIZED"
  | "UNAVAILABLE";
export type Result<T> =
  | { ok: true; value: T }
  | { ok: false; error: { code: ErrorCode; message: string } };

export function failure(code: ErrorCode, message: string): Result<never> {
  return { error: { code, message }, ok: false };
}

export function parseLibraryName(input: unknown): string | null {
  if (typeof input !== "object" || input === null || Array.isArray(input)) {
    return null;
  }
  const record = input as Record<string, unknown>;
  if (Object.keys(record).length !== 1 || typeof record.name !== "string") {
    return null;
  }
  return record.name.trim() || null;
}

export interface SenderIdentity {
  webContentsId: number;
  isMainFrame: boolean;
  url: string;
}

export function isOperatorSender(
  sender: SenderIdentity,
  operatorId: number,
  url: string
): boolean {
  return (
    sender.webContentsId === operatorId &&
    sender.isMainFrame &&
    sender.url === url
  );
}

export interface SettingsBridge {
  read: () => Promise<Result<LibrarySettings>>;
  updateLibraryName: (input: {
    name: string;
  }) => Promise<Result<LibrarySettings>>;
  onCloseRequested: (callback: (requestId: string) => void) => () => void;
  completeClose: (input: { requestId: string; saved: boolean }) => void;
}

export const channels = {
  closeComplete: "settings:close-complete",
  closeRequested: "settings:close-requested",
  read: "settings:read",
  update: "settings:update-library-name",
} as const;

export interface DatabaseOutputs {
  read: LibrarySettings;
  update: LibrarySettings;
  "songs.list": SongSummary[];
  "songs.get": Song;
  "songs.save": Song;
}
export type DatabaseValue = DatabaseOutputs[keyof DatabaseOutputs];
export type DatabaseCommand =
  | { method: "read" }
  | { method: "update"; input: { name: string } }
  | { method: "songs.list"; input: { query: string } }
  | { method: "songs.get"; input: { id: string } }
  | { method: "songs.save"; input: SongSaveInput };
export type DatabaseRequest = DatabaseCommand & { id: number };
export interface DatabaseReply {
  id: number;
  result: Result<DatabaseValue>;
}

export {
  parseSongId,
  parseSongQuery,
  parseSongSave,
  songChannels,
  songContentKey,
} from "./songs";
export type { SongsBridge, SongSaveInput } from "./songs";
