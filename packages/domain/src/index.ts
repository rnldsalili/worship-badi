import * as z from "zod";

import { IdSchema } from "./song";

export const LibrarySettingsSchema = z.strictObject({
  libraryId: IdSchema,
  name: z.string().trim().min(1),
});
export const ThemeSchema = z.enum(["light", "dark"]);
export const AppearanceSchema = z.strictObject({ theme: ThemeSchema });
export type Theme = z.infer<typeof ThemeSchema>;
export type LibrarySettings = z.infer<typeof LibrarySettingsSchema>;
export interface SettingsRepository {
  read: () => LibrarySettings;
  updateLibraryName: (input: { name: string }) => LibrarySettings;
}
export * from "./song";
export { compileLyrics, serializeLyrics } from "./lyrics";
