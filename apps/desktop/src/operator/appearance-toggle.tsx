import { useState } from "react";

import { rendererRequest } from "./runtime";

export function AppearanceToggle() {
  const [theme, setTheme] = useState(window.appearance.initialTheme);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState("");
  const toggle = async () => {
    setSaving(true);
    setMessage("");
    try {
      const result = await rendererRequest(() =>
        window.appearance.set({ theme: theme === "light" ? "dark" : "light" })
      );
      if (result.ok) {
        document.documentElement.dataset.theme = result.value.theme;
        setTheme(result.value.theme);
      } else {
        setMessage(result.error.message);
      }
    } catch {
      setMessage("Your appearance preference could not be saved. Try again.");
    }
    setSaving(false);
  };
  const label =
    theme === "light" ? "Switch to dark mode" : "Switch to light mode";
  return (
    <div className="appearance-control">
      <button
        type="button"
        className="quiet-button theme-toggle"
        aria-label={label}
        title={label}
        disabled={saving}
        onClick={() => {
          void toggle();
        }}
      >
        <svg
          width="18"
          height="18"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
          focusable="false"
        >
          {theme === "light" ? (
            <path d="M20.5 13a8.5 8.5 0 0 1-9.5-9.5A8.5 8.5 0 1 0 20.5 13Z" />
          ) : (
            <>
              <circle cx="12" cy="12" r="4" />
              <path d="M12 2v2m0 16v2M2 12h2m16 0h2M4.93 4.93l1.42 1.42m11.3 11.3 1.42 1.42M4.93 19.07l1.42-1.42m11.3-11.3 1.42-1.42" />
            </>
          )}
        </svg>
      </button>
      {message ? (
        <p className="appearance-error error-message" role="alert">
          {message}
        </p>
      ) : null}
    </div>
  );
}
