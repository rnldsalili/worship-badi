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
  return (
    <div className="appearance-control">
      <button
        type="button"
        className="quiet-button theme-toggle"
        aria-label={
          theme === "light" ? "Switch to dark mode" : "Switch to light mode"
        }
        disabled={saving}
        onClick={() => {
          void toggle();
        }}
      >
        {theme === "light" ? "Dark mode" : "Light mode"}
      </button>
      {message ? (
        <p className="appearance-error error-message" role="alert">
          {message}
        </p>
      ) : null}
    </div>
  );
}
