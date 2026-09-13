import {
  AppearanceSchema,
  LibrarySettingsSchema,
  SongSchema,
  SongSummarySchema,
} from "@worship-badi/domain";
import type {
  LibrarySettings,
  Song,
  SongSummary,
  Theme,
} from "@worship-badi/domain";
import * as z from "zod";

import {
  SongIdInputSchema,
  SongQueryInputSchema,
  SongSaveInputSchema,
} from "./songs";
import type { SongSaveInput } from "./songs";

export const ErrorSchema = z.strictObject({
  code: z.enum([
    "STALE_REVISION",
    "NOT_FOUND",
    "VALIDATION",
    "STORAGE",
    "UNAUTHORIZED",
    "UNAVAILABLE",
  ]),
  message: z.string(),
});
export type ErrorCode = z.infer<typeof ErrorSchema>["code"];
export type Result<T> =
  | { ok: true; value: T }
  | { ok: false; error: z.infer<typeof ErrorSchema> };
export function resultSchema<T extends z.ZodType>(value: T) {
  return z.discriminatedUnion("ok", [
    z.strictObject({ ok: z.literal(true), value }),
    z.strictObject({ ok: z.literal(false), error: ErrorSchema }),
  ]);
}
export function failure(code: ErrorCode, message: string): Result<never> {
  return { ok: false, error: { code, message } };
}
export const LibraryNameInputSchema = z.strictObject({
  name: z.string().trim().min(1, "Enter a library name."),
});
export const CloseCompleteSchema = z.strictObject({
  requestId: z.string().min(1),
  saved: z.boolean(),
});
export const DatabaseShutdownSchema = z.strictObject({
  type: z.literal("shutdown"),
});
export const ReadySchema = z.strictObject({ ready: z.literal(true) });
export const EmptyArgumentsSchema = z.tuple([]);
export function parseLibraryName(input: unknown): string | null {
  const parsed = LibraryNameInputSchema.safeParse(input);
  return parsed.success ? parsed.data.name : null;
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
  completeClose: (input: z.infer<typeof CloseCompleteSchema>) => void;
}
export interface AppearanceBridge {
  initialTheme: Theme;
  set: (input: { theme: Theme }) => Promise<Result<{ theme: Theme }>>;
  ready: () => void;
}
export const channels = {
  closeComplete: "settings:close-complete",
  closeRequested: "settings:close-requested",
  read: "settings:read",
  update: "settings:update-library-name",
  appearance: "appearance:set",
  ready: "appearance:ready",
} as const;
export interface DatabaseOutputs {
  read: LibrarySettings;
  update: LibrarySettings;
  "songs.list": SongSummary[];
  "songs.get": Song;
  "songs.save": Song;
}
const requestFields = { id: z.int().positive() };
export const DatabaseRequestSchema = z.discriminatedUnion("method", [
  z.strictObject({ ...requestFields, method: z.literal("read") }),
  z.strictObject({
    ...requestFields,
    method: z.literal("update"),
    input: LibraryNameInputSchema,
  }),
  z.strictObject({
    ...requestFields,
    method: z.literal("songs.list"),
    input: SongQueryInputSchema,
  }),
  z.strictObject({
    ...requestFields,
    method: z.literal("songs.get"),
    input: SongIdInputSchema,
  }),
  z.strictObject({
    ...requestFields,
    method: z.literal("songs.save"),
    input: SongSaveInputSchema,
  }),
]);
export type DatabaseRequest = z.infer<typeof DatabaseRequestSchema>;
export type DatabaseCommand =
  | { method: "read" }
  | { method: "update"; input: { name: string } }
  | { method: "songs.list"; input: { query: string } }
  | { method: "songs.get"; input: { id: string } }
  | { method: "songs.save"; input: SongSaveInput };
export type DatabaseValue = DatabaseOutputs[keyof DatabaseOutputs];
export const DatabaseReplySchema = z.strictObject({
  id: z.int().positive(),
  result: resultSchema(
    z.union([LibrarySettingsSchema, SongSchema, z.array(SongSummarySchema)])
  ),
});
export type DatabaseReply = z.infer<typeof DatabaseReplySchema>;
export const ResponseSchemas = {
  read: resultSchema(LibrarySettingsSchema),
  update: resultSchema(LibrarySettingsSchema),
  "songs.list": resultSchema(z.array(SongSummarySchema)),
  "songs.get": resultSchema(SongSchema),
  "songs.save": resultSchema(SongSchema),
};
export const AppearanceResultSchema = resultSchema(AppearanceSchema);
export { AppearanceSchema } from "@worship-badi/domain";
export {
  parseSongId,
  parseSongQuery,
  parseSongSave,
  songChannels,
  songContentKey,
  SongSaveInputSchema,
  SongQueryInputSchema,
  SongIdInputSchema,
} from "./songs";
export type { SongsBridge, SongSaveInput } from "./songs";
