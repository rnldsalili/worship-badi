import type { SongSection } from "@worship-badi/domain";
import { useSyncExternalStore } from "react";

const wideQuery = window.matchMedia("(min-width: 1100px)");
const subscribe = (listener: () => void) => {
  wideQuery.addEventListener("change", listener);
  return () => wideQuery.removeEventListener("change", listener);
};
const getWide = () => wideQuery.matches;

export function SlideBreakdown({
  sections,
  error,
}: {
  sections: SongSection[];
  error: string;
}) {
  const wide = useSyncExternalStore(subscribe, getWide);
  const counts = `${sections.length} sections · ${sections.reduce((total, section) => total + section.slides.length, 0)} slides`;
  const content = (
    <>
      {error ? <p className="error-message">{error}</p> : null}
      {sections.map((section) => (
        <div className="breakdown-section" key={section.id}>
          <h4>{section.name}</h4>
          <ol>
            {section.slides.map((slide) => (
              <li key={slide.id}>
                <pre>{slide.text || "(Empty slide)"}</pre>
              </li>
            ))}
          </ol>
        </div>
      ))}
    </>
  );
  return (
    <section className="slide-breakdown" aria-label="Slide breakdown">
      {wide ? (
        <>
          <h3>Slide breakdown</h3>
          <p className="field-help">{counts}</p>
          <div className="breakdown-content">{content}</div>
        </>
      ) : (
        <details>
          <summary>
            Slide breakdown <span className="field-help">{counts}</span>
          </summary>
          <div className="breakdown-content">{content}</div>
        </details>
      )}
    </section>
  );
}
