import type { LibrarySettings } from "@worship-badi/domain";

export type ErrorCode =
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

export type DatabaseRequest =
  | { id: number; method: "read" }
  | { id: number; method: "update"; input: { name: string } };
export interface DatabaseReply {
  id: number;
  result: Result<LibrarySettings>;
}
