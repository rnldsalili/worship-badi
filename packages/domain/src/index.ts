export interface LibrarySettings {
  libraryId: string;
  name: string;
}

export interface SettingsRepository {
  read: () => LibrarySettings;
  updateLibraryName: (input: { name: string }) => LibrarySettings;
}

export type { Song, SongSection, SongSlide, SongSummary } from "./song";
