import * as z from "zod";

import { LinesPerSlideSchema, SectionsSchema } from "./song";
import type { SongSection } from "./song";

const signature = (sectionLabel: string, slideTexts: string[]) =>
  JSON.stringify([sectionLabel, slideTexts]);
const headerPattern = /^\[.*\]$/u;
const isMarker = (line: string): boolean =>
  line.trim() === "--" || headerPattern.test(line.trim());
const splitLines = (text: string): string[] =>
  text.match(/[^\n]*\n|[^\n]+$/gu) ?? [];
const trimBoundary = (text: string): string => text.replace(/\r?\n$/u, "");

function sectionName(marker: string): string {
  const inner = marker.slice(1, -1);
  let name: unknown = inner;
  if (inner.startsWith('"')) {
    try {
      name = JSON.parse(inner);
    } catch {
      throw new Error("The quoted section name is invalid.");
    }
  }
  const result = z.string().trim().min(1).max(200).safeParse(name);
  if (!result.success) {
    throw new Error("Use a section name between 1 and 200 characters.");
  }
  return result.data;
}

function automaticSlides(text: string, limit: number | null): string[] {
  if (limit === null) {
    return [text];
  }
  // Keep original newline sequences. A final newline is an entered blank line.
  const lines = text.split(/(?<=\n)/u);
  if (text.endsWith("\n")) {
    lines.push("");
  }
  const slides: string[] = [];
  for (let offset = 0; offset < lines.length; offset += limit) {
    const chunk = lines.slice(offset, offset + limit).join("");
    slides.push(offset + limit < lines.length ? trimBoundary(chunk) : chunk);
  }
  return slides.length ? slides : [""];
}

export function compileLyrics(
  source: string,
  limit: number | null,
  previous: SongSection[] = []
): SongSection[] {
  if (!z.string().max(512_000).safeParse(source).success) {
    throw new Error("Keep lyric source below 512,000 characters.");
  }
  if (!LinesPerSlideSchema.safeParse(limit).success) {
    throw new Error(
      "Choose 1–20 lines per slide, or turn off automatic splitting."
    );
  }
  const sections: { name: string; texts: string[] }[] = [];
  let name = "Verse 1";
  let texts: string[] = [];
  let body = "";
  let started = false;
  const finishBlock = (boundary: boolean) => {
    texts.push(...automaticSlides(boundary ? trimBoundary(body) : body, limit));
    body = "";
  };
  const finishSection = (boundary: boolean) => {
    finishBlock(boundary);
    sections.push({ name, texts });
    texts = [];
  };
  for (const token of splitLines(source)) {
    const ending = token.match(/\r?\n$/u)?.[0] ?? "";
    const line = ending ? token.slice(0, -ending.length) : token;
    const escaped =
      line.startsWith("\\") &&
      (line.startsWith("\\\\") || isMarker(line.slice(1)));
    const marker = line.trim();
    if (!escaped && headerPattern.test(marker)) {
      if (started) {
        finishSection(true);
      }
      name = sectionName(marker);
    } else if (!escaped && marker === "--") {
      finishBlock(true);
    } else {
      body += (escaped ? line.slice(1) : line) + ending;
    }
    started = true;
  }
  finishSection(false);
  const usedSections = new Set<string>();
  const matches = sections.map((section) => {
    const old = previous.find(
      (value) =>
        !usedSections.has(value.id) &&
        signature(
          value.name,
          value.slides.map((slide) => slide.text)
        ) === signature(section.name, section.texts)
    );
    if (old) {
      usedSections.add(old.id);
    }
    return old;
  });
  for (const [index, section] of sections.entries()) {
    if (!matches[index]) {
      const old = previous.find(
        (value) => !usedSections.has(value.id) && value.name === section.name
      );
      if (old) {
        matches[index] = old;
        usedSections.add(old.id);
      }
    }
  }
  const reservedSlides = new Set(
    matches.flatMap((section) => section?.slides.map((slide) => slide.id) ?? [])
  );
  const usedSlides = new Set<string>();
  const result = sections.map((section, index) => {
    const old = matches[index];
    return {
      id: old?.id ?? crypto.randomUUID(),
      name: section.name,
      slides: section.texts.map((text) => {
        const slide =
          old?.slides.find(
            (value) => value.text === text && !usedSlides.has(value.id)
          ) ??
          previous
            .flatMap((value) => value.slides)
            .find(
              (value) =>
                value.text === text &&
                !usedSlides.has(value.id) &&
                !reservedSlides.has(value.id)
            );
        const id = slide?.id ?? crypto.randomUUID();
        usedSlides.add(id);
        return { id, text };
      }),
    };
  });
  const parsed = SectionsSchema.safeParse(result);
  if (!parsed.success) {
    throw new Error(
      parsed.error.issues.map((issue) => issue.message).join(" ")
    );
  }
  return parsed.data;
}

export function serializeLyrics(sections: SongSection[]): string {
  return sections
    .map((section) => {
      const name =
        /[\r\n]/u.test(section.name) || section.name.startsWith('"')
          ? JSON.stringify(section.name)
          : section.name;
      const slides = section.slides.map((slide) =>
        splitLines(slide.text)
          .map((token) => {
            const line = token.replace(/\r?\n$/u, "");
            return isMarker(line) || line.startsWith("\\")
              ? `\\${token}`
              : token;
          })
          .join("")
      );
      return `[${name}]\r\n${slides.join("\r\n--\r\n")}`;
    })
    .join("\r\n");
}
