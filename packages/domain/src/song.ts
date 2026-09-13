export interface SongSlide {
  id: string;
  text: string;
}
export interface SongSection {
  id: string;
  name: string;
  slides: SongSlide[];
}
export interface Song {
  id: string;
  libraryId: string;
  title: string;
  revision: number;
  sections: SongSection[];
}
export interface SongSummary {
  id: string;
  title: string;
  revision: number;
  slideCount: number;
}
