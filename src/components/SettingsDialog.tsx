import { useState } from "react";
import { commands } from "../bindings";
import { errorMessage } from "../lib/format";
import type { Preferences } from "../lib/types";

const THEMES: Record<Preferences["theme"], string> = {
  system: "Same as Windows",
  light: "Light",
  dark: "Dark",
};
const ZOOMS = [80, 90, 100, 110, 125, 150];
const FETCH_MINUTES = [1, 5, 10, 30, 60];

interface Props {
  preferences: Preferences;
  onChange: (preferences: Preferences) => void;
  onShortcuts: () => void;
  onAccounts: () => void;
  onClose: () => void;
}

/** App-wide settings. Changes apply and are saved at once. */
export function SettingsDialog({ preferences, onChange, onShortcuts, onAccounts, onClose }: Props) {
  const [error, setError] = useState<string | null>(null);

  const change = (part: Partial<Preferences>) => {
    const next = { ...preferences, ...part };
    onChange(next);
    commands.savePreferences(next).then(
      () => setError(null),
      (err) => setError(`Could not save the settings: ${errorMessage(err)}`),
    );
  };

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="modal"
        role="dialog"
        aria-label="Settings"
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <h3>Settings</h3>
        <div className="field-row">
          <label className="field">
            Theme
            <select
              autoFocus
              value={preferences.theme}
              onChange={(e) => change({ theme: e.currentTarget.value as Preferences["theme"] })}
            >
              {Object.entries(THEMES).map(([id, name]) => (
                <option key={id} value={id}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            Size
            <NumberSelect
              value={preferences.zoom}
              options={ZOOMS}
              text={(n) => `${n}%`}
              onChange={(zoom) => change({ zoom })}
            />
          </label>
        </div>
        <label className="field">
          Fetch from remotes in the background
          <NumberSelect
            value={preferences.autoFetchMinutes}
            options={[0, ...FETCH_MINUTES]}
            text={(n) => (n === 0 ? "Never" : n === 1 ? "Every minute" : `Every ${n} minutes`)}
            onChange={(autoFetchMinutes) => change({ autoFetchMinutes })}
          />
        </label>
        <p>
          <button className="link" onClick={onShortcuts}>
            Keyboard shortcuts…
          </button>{" "}
          <button className="link" onClick={onAccounts}>
            Hosting accounts…
          </button>
        </p>
        {error && <p className="error">{error}</p>}
        <div className="modal-actions">
          <button className="primary" onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </div>
  );
}

interface NumberSelectProps {
  value: number;
  options: number[];
  text: (n: number) => string;
  onChange: (n: number) => void;
}

/** Also lists `value` if it is not an option, as after editing the settings file. */
function NumberSelect({ value, options, text, onChange }: NumberSelectProps) {
  const all = options.includes(value) ? options : [...options, value].sort((a, b) => a - b);
  return (
    <select value={value} onChange={(e) => onChange(Number(e.currentTarget.value))}>
      {all.map((n) => (
        <option key={n} value={n}>
          {text(n)}
        </option>
      ))}
    </select>
  );
}
