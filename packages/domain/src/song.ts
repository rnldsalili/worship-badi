import * as z from "zod";

export const IdSchema = z.string().regex(/^[\w-]{1,128}$/u);
export const LinesPerSlideSchema = z.int().min(1).max(20).nullable();
export const SongSlideSchema = z.strictObject({
  id: IdSchema,
  text: z.string().max(256_000),
});
export const SongSectionSchema = z.strictObject({
  id: IdSchema,
  name: z.string().trim().min(1, "Enter a section name.").max(200),
  slides: z.array(SongSlideSchema).min(1).max(1000),
});
export const SectionsSchema = z
  .array(SongSectionSchema)
  .min(1)
  .max(200)
  .superRefine((sections, ctx) => {
    const ids = sections.flatMap((section) => [
      section.id,
      ...section.slides.map((slide) => slide.id),
    ]);
    if (new Set(ids).size !== ids.length) {
      ctx.addIssue({
        code: "custom",
        message: "Section and slide IDs must be unique.",
      });
    }
    const slides = sections.flatMap((section) => section.slides);
    if (
      slides.length > 1000 ||
      slides.reduce((sum, slide) => sum + slide.text.length, 0) > 256_000
    ) {
      ctx.addIssue({
        code: "custom",
        message:
          "Songs support up to 1,000 slides and 256,000 lyric characters.",
      });
    }
  });
export const SongSchema = z.strictObject({
  id: IdSchema,
  libraryId: IdSchema,
  title: z.string().trim().min(1, "Enter a song title.").max(500),
  revision: z.int().nonnegative(),
  lyricsSource: z.string().max(512_000, "Lyric source is too long."),
  linesPerSlide: LinesPerSlideSchema,
  sections: SectionsSchema,
});
export const SongSummarySchema = z.strictObject({
  id: IdSchema,
  title: z.string(),
  revision: z.int().positive(),
  slideCount: z.int().nonnegative(),
});
export type SongSlide = z.infer<typeof SongSlideSchema>;
export type SongSection = z.infer<typeof SongSectionSchema>;
export type Song = z.infer<typeof SongSchema>;
export type SongSummary = z.infer<typeof SongSummarySchema>;
